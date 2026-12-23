//! Vault: экспорт подписанного bundle для связывания Sfera (ADR-009 §4).
//!
//! Мессенджер — владелец ключа подписи аккаунта. Он создаёт bundle,
//! подписанный этим ключом, и отдаёт его в QR/файле. Sfera получает только
//! публичный bundle и свой ключ устройства: приватный ключ аккаунта не
//! копируется (ADR-006 §8, ADR-009 §2).
//!
//! Каталог ключей — тот же, что у мессенджера (`VAULT_KEYS_DIR` или
//! `~/.vault/keys`), чтобы `account_signing.json` был одним источником.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use social_link::LinkBundle;
use social_model::Author;

/// Откуда брать ключ подписи. Передаётся явно: тесты используют tempdir.
pub fn keys_dir_from_env() -> PathBuf {
    if let Ok(p) = std::env::var("VAULT_KEYS_DIR") {
        return PathBuf::from(p);
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".vault")
        .join("keys")
}

/// Собрать bundle для Sfera.
///
/// `device_pub_key` — публичный Ed25519-ключ устройства Sfera (hex, 32 байта),
/// `seq` — монотонный номер (новый bundle отзывает предыдущий). Контакты и
/// сферы пока пустые: перенос графа — этап 3 ADR-009, до него Sfera честно
/// работает как самостоятельный продукт.
pub fn export_bundle(
    keys_dir: &Path,
    device_pub_key: &str,
    seq: u64,
) -> Result<LinkBundle> {
    let seed = vault_core::account_signing::load_or_create_at(keys_dir)
        .context("account signing key")?;
    let public = vault_core::account_signing::public_key_hex(&seed)
        .context("account public key")?;
    let account = Author::from_public_key_hex(&public)
        .map_err(|e| anyhow::anyhow!("account author: {e}"))?;

    let cert = social_device::DeviceCert::issue(&seed, account.fp.clone(), device_pub_key, seq)
        .map_err(|e| anyhow::anyhow!("device cert: {e}"))?;

    LinkBundle::create(&seed, account, cert, Vec::new(), Vec::new(), seq)
        .map_err(|e| anyhow::anyhow!("link bundle: {e}"))
}

/// Собрать bundle с графом контактов (ADR-009 §4, шаг 3).
///
/// В bundle попадают только контакты, у которых известен Ed25519-ключ
/// подписи (`contact_signing.json`). Остальные честно не переносятся:
/// Sfera не будет показывать «подписанный» контакт без ключа подписи.
pub fn export_bundle_with_contacts(
    keys_dir: &Path,
    device_pub_key: &str,
    seq: u64,
) -> Result<LinkBundle> {
    let seed = vault_core::account_signing::load_or_create_at(keys_dir)
        .context("account signing key")?;
    let public = vault_core::account_signing::public_key_hex(&seed)
        .context("account public key")?;
    let account = Author::from_public_key_hex(&public)
        .map_err(|e| anyhow::anyhow!("account author: {e}"))?;

    let cert = social_device::DeviceCert::issue(&seed, account.fp.clone(), device_pub_key, seq)
        .map_err(|e| anyhow::anyhow!("device cert: {e}"))?;

    let signing = vault_core::contact_signing::load_at(keys_dir)
        .context("contact signing keys")?;
    let peers = vault_core::key_store::load_peer_keys_at(keys_dir)
        .context("peer keys")?;

    let mut contacts = Vec::new();
    for peer in &peers {
        let Some(sign_key) = signing.get(&peer.email) else { continue };
        let Ok(fp) = social_model::Fingerprint::from_public_key_hex(sign_key) else { continue };
        contacts.push(social_link::LinkedContact {
            fp,
            pub_key: sign_key.clone(),
            label: peer.label.clone().unwrap_or_else(|| peer.email.clone()),
            // Ключи шифрования контакта: X25519 — та самая peer-книга, которой
            // шифруются письма; PQ-ek — ML-KEM-768, если контакт уже с PQ.
            // Без них Sfera не соберёт получателям конверты (LinkedContact
            // требует ключи шифрования, а не только подписи).
            x25519_pub: peer.public_key.clone(),
            pq_ek: peer.pq_public_key.clone().unwrap_or_default(),
            // Адрес в книге мессенджера: по нему Sfera находит получателя,
            // когда отпечаток не совпал (алиас/смена адреса).
            address: peer.email.clone(),
        });
    }

    LinkBundle::create(&seed, account, cert, contacts, Vec::new(), seq)
        .map_err(|e| anyhow::anyhow!("link bundle: {e}"))
}

/// QR-ссылка для экрана «Связать Sfera».
pub fn export_uri(keys_dir: &Path, device_pub_key: &str, seq: u64) -> Result<String> {
    let bundle = export_bundle(keys_dir, device_pub_key, seq)?;
    social_link::to_uri(&bundle).map_err(|e| anyhow::anyhow!("link uri: {e:?}"))
}

/// QR-ссылка с графом контактов для экрана «Связать Sfera».
///
/// Форму URI (`vault://link-sfera?payload=…`) знает `social_link`; эта
/// функция — единственная точка, откуда её берёт мессенджер, чтобы
/// `vault-desktop` не зависел от крейтов Sfera напрямую.
pub fn export_uri_with_contacts(
    keys_dir: &Path,
    device_pub_key: &str,
    seq: u64,
) -> Result<String> {
    let bundle = export_bundle_with_contacts(keys_dir, device_pub_key, seq)?;
    social_link::to_uri(&bundle).map_err(|e| anyhow::anyhow!("link uri: {e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICE: &str = "0200000000000000000000000000000000000000000000000000000000000000";

    #[test]
    fn bundle_is_signed_by_account_key_and_verifies() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = export_bundle(dir.path(), DEVICE, 1).unwrap();
        assert!(bundle.verify(0).is_ok());
        assert_eq!(bundle.payload.device_cert.device_pub_key(), DEVICE);
        assert!(bundle.payload.contacts.is_empty(), "граф переносится на этапе 3");
    }

    #[test]
    fn uri_roundtrip_from_messenger() {
        let dir = tempfile::tempdir().unwrap();
        let uri = export_uri(dir.path(), DEVICE, 1).unwrap();
        let back = social_link::from_uri(&uri).unwrap();
        assert!(back.verify(0).is_ok());
    }

    #[test]
    fn uri_with_contacts_roundtrips_from_messenger() {
        let dir = tempfile::tempdir().unwrap();
        let uri = export_uri_with_contacts(dir.path(), DEVICE, 2).unwrap();
        assert!(uri.starts_with("vault://link-sfera?payload="), "uri: {uri}");
        let back = social_link::from_uri(&uri).unwrap();
        assert!(back.verify(0).is_ok());
        assert_eq!(back.payload.seq, 2);
    }

    #[test]
    fn graph_exports_only_signed_contacts() {
        let dir = tempfile::tempdir().unwrap();
        // Один контакт с ключом подписи, второй без него.
        vault_core::contact_signing::remember_at(
            dir.path(), "signed@example",
            "0200000000000000000000000000000000000000000000000000000000000000",
        ).unwrap();
        let peers = vec![
            vault_core::StoredPeerKey {
                email: "signed@example".into(),
                public_key: "0300000000000000000000000000000000000000000000000000000000000000".into(),
                label: None, added_at: "now".into(), pq_public_key: None,
            },
            vault_core::StoredPeerKey {
                email: "legacy@example".into(),
                public_key: "0400000000000000000000000000000000000000000000000000000000000000".into(),
                label: None, added_at: "now".into(), pq_public_key: None,
            },
        ];
        std::fs::write(
            dir.path().join("peer_keys.json"),
            serde_json::to_vec(&peers).unwrap(),
        ).unwrap();
        let bundle = export_bundle_with_contacts(dir.path(), DEVICE, 1).unwrap();
        assert_eq!(bundle.payload.contacts.len(), 1);
        assert_eq!(bundle.payload.contacts[0].label, "signed@example");
        // Ключи ШИФРОВАНИЯ и адрес переносятся вместе с подписью: без них
        // получатель в Sfera не соберёт конверт (LinkedContact с пустыми
        // ключами = «контакт есть, а написать ему нельзя»).
        assert_eq!(
            bundle.payload.contacts[0].x25519_pub,
            "0300000000000000000000000000000000000000000000000000000000000000"
        );
        assert_eq!(bundle.payload.contacts[0].address, "signed@example");
        assert!(bundle.payload.contacts[0].pq_ek.is_empty(), "PQ-ключа у контакта нет");
        assert!(bundle.verify(0).is_ok());
    }

    #[test]
    fn account_seed_is_not_in_uri() {
        let dir = tempfile::tempdir().unwrap();
        let seed = vault_core::account_signing::load_or_create_at(dir.path()).unwrap();
        let uri = export_uri(dir.path(), DEVICE, 1).unwrap();
        assert!(!uri.contains(&seed));
    }
}
