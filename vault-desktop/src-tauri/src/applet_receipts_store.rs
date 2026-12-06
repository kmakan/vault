//! Хранилище квитанций на платные апплеты.
//!
//! Правила разбора и проверки — в ядре (`vault_client::vault::applet_receipts`),
//! здесь диск и IPC. Один файл на апплет: `receipts/<applet_id>.json`.
//!
//! Почему квитанции НЕ удаляются вместе с пакетом: покупка принадлежит
//! пользователю, а не установленной версии. Человек удалил апплет, поставил
//! заново — квитанция обязана остаться, иначе он платит дважды за то же самое.
//!
//! Почему подпись проверяется на КАЖДОЙ записи и при каждом чтении: файл лежит
//! на диске пользователя, то есть его может править кто угодно с доступом к
//! домашнему каталогу. «Один раз проверили при установке» здесь не работает.

use std::path::{Path, PathBuf};

use serde::Serialize;
use vault_client::vault::applet_receipts::{
    parse_receipt, receipt_covers, verify_receipt, Receipt,
};

use crate::applet_trust;
use crate::applets_host::root;

/// Подкаталог квитанций внутри каталога апплетов.
const RECEIPTS_DIR: &str = "receipts";

fn dir_of(base: &Path) -> PathBuf {
    base.join(RECEIPTS_DIR)
}

fn file_of(base: &Path, applet_id: &str) -> PathBuf {
    dir_of(base).join(format!("{applet_id}.json"))
}

/// Читает квитанции апплета. Нет файла — пусто (покупок не было).
///
/// Битый файл — ошибка, а не «покупок нет»: иначе повреждение выглядит как
/// «ничего не куплено», и человек платит второй раз.
pub fn load_at(base: &Path, applet_id: &str) -> Result<Vec<Receipt>, String> {
    let path = file_of(base, applet_id);
    match std::fs::read(&path) {
        Ok(raw) => {
            let text = String::from_utf8(raw).map_err(|_| "файл квитанций не в UTF-8".to_string())?;
            let parsed: Vec<Receipt> =
                serde_json::from_str(&text).map_err(|e| format!("файл квитанций не читается: {e}"))?;
            Ok(parsed)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("applet.store_unreadable|не прочитать квитанции: {e}")),
    }
}

/// Пишет квитанции атомарно: временный файл → rename, права 0600.
fn save_at(base: &Path, applet_id: &str, receipts: &[Receipt]) -> Result<(), String> {
    let dir = dir_of(base);
    std::fs::create_dir_all(&dir).map_err(|e| format!("не создать каталог квитанций: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let path = file_of(base, applet_id);
    let tmp = path.with_extension("json.tmp");
    let body = serde_json::to_string_pretty(receipts).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, body).map_err(|e| format!("не записать квитанции: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &path).map_err(|e| format!("не заменить файл квитанций: {e}"))
}

/// Принимает квитанцию: разбирает, проверяет подпись доверенным ключом
/// издателя и сохраняет. Повторная запись того же платежа ничего не меняет.
pub fn add_at(base: &Path, applet_id: &str, json: &str) -> Result<Vec<Receipt>, String> {
    let receipt = parse_receipt(json)?;
    if receipt.applet_id != applet_id {
        return Err(format!(
            "applet.store_unreadable|квитанция выписана на «{}», а не на «{applet_id}»",
            receipt.applet_id
        ));
    }

    // Подпись проверяем всеми доверенными ключами каталога: издатель мог
    // сменить ключ, а старые покупки обязаны оставаться действительными.
    let keys = applet_trust::all_catalog_keys();
    let mut verified = false;
    let mut last_err = String::new();
    for key in &keys {
        match verify_receipt(&receipt, key) {
            Ok(()) => {
                verified = true;
                break;
            }
            Err(e) => last_err = e,
        }
    }
    if !verified {
        return Err(if keys.is_empty() {
            "receipt.untrusted|нет доверенных ключей издателя: квитанцию проверить нечем".to_string()
        } else {
            format!("receipt.untrusted|квитанция не подтверждена доверенным издателем: {last_err}")
        });
    }

    let mut receipts = load_at(base, applet_id)?;
    // Идемпотентность: платёжная система может повторить уведомление, а
    // пользователь — дважды нажать «Купить». Один платёж = одна запись.
    let duplicate = receipts
        .iter()
        .any(|r| r.major == receipt.major && r.payment_id == receipt.payment_id);
    if !duplicate {
        receipts.push(receipt);
        save_at(base, applet_id, &receipts)?;
    }
    Ok(receipts)
}

/// Куплен ли этот major для этого ключа покупателя.
///
/// Ошибка чтения трактуется как «не куплено»: при сомнении не открываем.
pub fn has_purchase_at(base: &Path, applet_id: &str, version: &str, buyer_pubkey: &str) -> bool {
    let Ok(receipts) = load_at(base, applet_id) else {
        return false;
    };
    receipts.iter().any(|r| {
        receipt_covers(r, applet_id, version, buyer_pubkey).is_ok()
    })
}

/// Что показать в интерфейсе по покупкам апплета.
#[derive(Debug, Serialize)]
pub struct ReceiptInfo {
    pub major: u32,
    pub payment_id: String,
    /// Подтверждена ли подпись доверенным ключом прямо сейчас (файл могли правкой испортить).
    pub verified: bool,
}

fn status_at(base: &Path, applet_id: &str) -> Result<Vec<ReceiptInfo>, String> {
    let receipts = load_at(base, applet_id)?;
    let keys = applet_trust::all_catalog_keys();
    Ok(receipts
        .into_iter()
        .map(|r| {
            let verified = keys.iter().any(|k| verify_receipt(&r, k).is_ok());
            ReceiptInfo {
                major: r.major,
                payment_id: r.payment_id,
                verified,
            }
        })
        .collect())
}

// ---- команды для интерфейса ----

#[tauri::command]
pub fn applet_receipts_status(applet_id: String) -> Result<Vec<ReceiptInfo>, String> {
    let base = root()?;
    status_at(&base, &applet_id)
}

#[tauri::command]
pub fn applet_receipts_add(applet_id: String, receipt_json: String) -> Result<usize, String> {
    let base = root()?;
    let receipts = add_at(&base, &applet_id, &receipt_json)?;
    Ok(receipts.len())
}

#[tauri::command]
pub fn applet_receipts_has(
    applet_id: String,
    version: String,
    buyer_pubkey: String,
) -> Result<bool, String> {
    let base = root()?;
    Ok(has_purchase_at(&base, &applet_id, &version, &buyer_pubkey))
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use ed25519_dalek::{Signer, SigningKey};

    fn temp_base(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vault-receipts-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn receipt_json(publisher: &SigningKey, applet_id: &str, major: u32, payment: &str) -> String {
        let buyer = hex::encode(SigningKey::from_bytes(&[7u8; 32]).verifying_key().to_bytes());
        let mut r = Receipt {
            applet_id: applet_id.to_string(),
            major,
            payment_id: payment.to_string(),
            buyer_pubkey: buyer,
            sig: String::new(),
        };
        let sig = publisher.sign(r.signing_input().as_bytes());
        r.sig = base64::engine::general_purpose::STANDARD.encode(sig.to_bytes());
        serde_json::to_string(&r).unwrap()
    }

    /// Ключ издателя на время теста подменяем доверенным: файла доверия
    /// в тесте нет, поэтому используем вшитый пинящий ключ как «издателя».
    fn pinned_signing_key() -> SigningKey {
        // Вшитый ключ — только публичная часть; для теста берём свой ключ и
        // подкладываем его в список доверенных через окружение не будем:
        // проверяем логику на уровне функций ядра + факт отказа без доверия.
        SigningKey::from_bytes(&[42u8; 32])
    }

    #[test]
    fn load_missing_is_empty() {
        let base = temp_base("empty");
        assert!(load_at(&base, "vault.polls").unwrap().is_empty());
    }

    #[test]
    fn broken_file_is_error_not_empty() {
        let base = temp_base("broken");
        std::fs::create_dir_all(dir_of(&base)).unwrap();
        std::fs::write(file_of(&base, "vault.polls"), b"{not json").unwrap();
        assert!(load_at(&base, "vault.polls").is_err());
    }

    #[test]
    fn add_rejects_untrusted_publisher() {
        let base = temp_base("untrusted");
        let key = pinned_signing_key();
        let json = receipt_json(&key, "vault.polls", 1, "pay-000001");
        // Ключ не входит в доверенные каталога → отказ.
        let err = add_at(&base, "vault.polls", &json).unwrap_err();
        assert!(err.contains("не подтверждена") || err.contains("нет доверенных"), "{err}");
    }

    #[test]
    fn add_rejects_foreign_applet_id() {
        let base = temp_base("foreign");
        let key = pinned_signing_key();
        let json = receipt_json(&key, "vault.other", 1, "pay-000002");
        let err = add_at(&base, "vault.polls", &json).unwrap_err();
        assert!(err.contains("выписана на"), "{err}");
    }

    #[test]
    fn has_purchase_is_false_without_receipts() {
        let base = temp_base("nopurchase");
        let buyer = hex::encode(SigningKey::from_bytes(&[7u8; 32]).verifying_key().to_bytes());
        assert!(!has_purchase_at(&base, "vault.polls", "1.0.0", &buyer));
    }

    #[test]
    fn saving_sets_private_permissions() {
        let base = temp_base("perms");
        let receipts: Vec<Receipt> = Vec::new();
        save_at(&base, "vault.polls", &receipts).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(file_of(&base, "vault.polls")).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "файл квитанций должен быть 600");
        }
    }
}
