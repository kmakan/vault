//! M3.2: ключ подписи апплетов и подпись пакетов.
//!
//! Зачем отдельный ключ. Каналы подписываются ключом `channel_signing`, аккаунт
//! имеет свои ключи шифрования. Подпись апплета — третья роль: она удостоверяет
//! «этот архив собран этим устройством», и смешивать её с подписью постов нельзя
//! (одна утечка ключа не должна ронять обе функции).
//!
//! Где живёт. `~/.vault/keys/applet_signing.json`, права 0600. Приватный ключ
//! никогда не покидает файл: наружу уходит только hex открытого ключа и подпись.

use std::path::PathBuf;

use anyhow::{Context, Result};
use ed25519_dalek::{Signer, SigningKey};

/// Домен подписи совпадает с ядром (`vault_client::vault::miniapp::SIG_DOMAIN`),
/// иначе подпись, собранная здесь, не сойдётся при проверке в ядре.
fn signing_input(id: &str, version: &str, sha256: &str) -> String {
    vault_client::vault::miniapp::signing_input(id, version, sha256)
}

fn key_path() -> Result<PathBuf> {
    // Тестовый шов: тесты направляют ключ во временный каталог.
    if let Ok(p) = std::env::var("VAULT_APPLET_SIGNING_FILE") {
        return Ok(PathBuf::from(p));
    }
    let home = dirs::home_dir().context("не определить домашний каталог")?;
    Ok(home
        .join(".vault")
        .join("keys")
        .join("applet_signing.json"))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct KeyFile {
    private_hex: String,
    public_hex: String,
}

/// Загружает ключ или создаёт новый. Возвращает (приватный hex, открытый hex).
pub fn load_or_create() -> Result<(String, String)> {
    let path = key_path()?;
    if let Ok(raw) = std::fs::read(&path) {
        if let Ok(kf) = serde_json::from_slice::<KeyFile>(&raw) {
            if kf.private_hex.len() == 64 && kf.public_hex.len() == 64 {
                return Ok((kf.private_hex, kf.public_hex));
            }
        }
        // Битый файл: не перезаписываем молча — иначе подпись прошлых пакетов
        // перестанет сходиться без объяснения причины.
        anyhow::bail!("файл ключа подписи повреждён: {}", path.display());
    }
    let mut seed = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut seed);
    let sk = SigningKey::from_bytes(&seed);
    let kf = KeyFile {
        private_hex: hex::encode(seed),
        public_hex: hex::encode(sk.verifying_key().to_bytes()),
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context("не создать каталог ключей")?;
    }
    let json = serde_json::to_vec_pretty(&kf)?;
    std::fs::write(&path, &json).context("не записать ключ подписи")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok((kf.private_hex, kf.public_hex))
}

/// Открытый ключ этого устройства (hex) — для показа отпечатка и для сверки «своя подпись».
pub fn public_hex() -> Result<String> {
    Ok(load_or_create()?.1)
}

/// Подписывает (id, version, sha256). Возвращает (public_hex, sig_base64).
pub fn sign_package(id: &str, version: &str, sha256: &str) -> Result<(String, String)> {
    let (private_hex, public_hex) = load_or_create()?;
    let bytes = hex::decode(&private_hex).context("приватный ключ не декодируется")?;
    let seed: [u8; 32] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| anyhow::anyhow!("приватный ключ неверной длины"))?;
    let sk = SigningKey::from_bytes(&seed);
    let sig = sk.sign(signing_input(id, version, sha256).as_bytes());
    use base64::Engine as _;
    Ok((
        public_hex,
        base64::engine::general_purpose::STANDARD.encode(sig.to_bytes()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ключ создаётся один раз, права 0600, подпись проверяется ядром.
    #[test]
    fn sign_and_verify_roundtrip() {
        let dir = std::env::temp_dir().join(format!("applet-sign-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let _guard = crate::env_test_guard();
            crate::set_env_safe("VAULT_APPLET_SIGNING_FILE", dir.join("k.json"));
        }

        let sha = "a".repeat(64);
        let (pub_hex, sig) = sign_package("vault.polls", "1.0.0", &sha).expect("подпись должна собираться");
        assert_eq!(pub_hex.len(), 64);
        // Проверка тем же правилом, которым пользуется приём.
        vault_client::vault::miniapp::verify_signature(&pub_hex, &sig, "vault.polls", "1.0.0", &sha)
            .expect("ядро должно принять подпись");

        // Ключ переиспользуется: второй вызов даёт тот же открытый ключ.
        let (pub2, _) = sign_package("vault.polls", "1.0.0", &sha).unwrap();
        assert_eq!(pub_hex, pub2);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("k.json")).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "ключ должен быть доступен только владельцу");
        }

        {
            let _guard = crate::env_test_guard();
            std::env::remove_var("VAULT_APPLET_SIGNING_FILE");
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
