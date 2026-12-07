//! B6: вложения от бота — сборка и проверка (правила ядра).
//!
//! Человек отправляет файл через UI: JS собирает meta и шифрует. Бот живёт в
//! `vault --listen`, интерфейса у него нет, поэтому meta должен собирать Rust —
//! в одном месте с проверками. Иначе каждый мост придумает свои правила имени,
//! типа и размера, и один пропустит `../../.ssh/id_rsa` как «просто файл».
//!
//! Формат (совпадает с тем, что уже понимает приложение):
//! ```json
//! {"vault_attachment": true, "name": "report.pdf", "type": "application/pdf",
//!  "size": 204800, "data": "<base64>"}
//! ```
//! Приложение видит `vault_attachment` и рисует карточку файла — отдельной
//! ветки для ботов в UI нет и не нужно.
//!
//! Безопасность:
//! * имя файла санитизируется (никаких `/`, `\`, `..`, управляющих символов);
//! * исполняемые типы не отправляются: бот не должен уметь прислать `.exe`;
//! * размер ограничен — это сообщение, а не файлохранилище.

use base64::Engine as _;
use serde::{Deserialize, Serialize};

/// Предел вложения, байт. Совпадает с лимитом UI на один файл (3 МиБ): больше
/// почта и релей не тянут, а конверт раздувается в base64 на треть.
pub const MAX_BOT_ATTACHMENT_BYTES: usize = 3 * 1024 * 1024;
/// Имя файла: имя, а не путь.
pub const MAX_NAME_CHARS: usize = 120;
/// Предельный размер meta в тексте конверта (base64 от 3 МиБ ≈ 4 МиБ).
pub const MAX_META_BYTES: usize = 5 * 1024 * 1024;

/// Расширения, которые бот отправлять не может: исполняемое и скрипты.
/// Список намеренно короткий и явный — «всё, что не в белом списке» опаснее
/// проверять на глаз.
const DENIED_EXT: &[&str] = &[
    "exe", "msi", "bat", "cmd", "com", "scr", "ps1", "sh", "bash", "zsh", "fish",
    "js", "mjs", "vbs", "jar", "apk", "dll", "so", "dylib", "pkg", "deb", "rpm",
    "app", "command", "workflow", "lnk", "reg", "hta",
];

/// Мета вложения в конверте.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotAttachment {
    /// Маркер формата: приложение по нему отличает файл от текста.
    pub vault_attachment: bool,
    pub name: String,
    #[serde(rename = "type", default)]
    pub mime_type: String,
    pub size: u64,
    /// Данные файла (base64). Пусто, если используется `dod` (отдельное письмо).
    #[serde(default)]
    pub data: String,
    /// Ссылка на письмо с данными (download-on-demand), если бот так отправляет.
    #[serde(default)]
    pub dod: String,
}

fn bad(reason: &str) -> String {
    format!("bot.invalid_attachment|{reason}")
}

/// Санитайзер имени: только базовое имя, без путей и управляющих символов.
pub fn sanitize_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(bad("name_empty"));
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..") {
        return Err(bad("name_path"));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(bad("name_control"));
    }
    if trimmed.chars().count() > MAX_NAME_CHARS {
        return Err(bad("name_too_long"));
    }
    Ok(trimmed.to_string())
}

/// Расширение файла в нижнем регистре ('' — расширения нет).
pub fn ext_of(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() && ext.len() <= 12 => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// Разрешено ли отправлять файл с таким именем.
pub fn is_sendable(name: &str) -> bool {
    let ext = ext_of(name);
    ext.is_empty() || !DENIED_EXT.contains(&ext.as_str())
}

/// Собрать meta вложения из байтов: проверки + base64.
///
/// Именно здесь, а не в мосте: имя, тип и размер проверяются один раз и
/// одинаково для всех мостов — Python, shell, чужого бота.
pub fn build_meta(name: &str, mime_type: &str, bytes: &[u8]) -> Result<String, String> {
    let name = sanitize_name(name)?;
    if !is_sendable(&name) {
        return Err(bad(&format!("denied_ext={}", ext_of(&name))));
    }
    if bytes.is_empty() {
        return Err(bad("empty_file"));
    }
    if bytes.len() > MAX_BOT_ATTACHMENT_BYTES {
        return Err(bad(&format!(
            "too_big={}>{}",
            bytes.len(),
            MAX_BOT_ATTACHMENT_BYTES
        )));
    }
    let mime = mime_type.trim();
    if mime.len() > 100 || mime.chars().any(|c| c.is_control()) {
        return Err(bad("mime"));
    }
    let meta = BotAttachment {
        vault_attachment: true,
        name,
        mime_type: mime.to_string(),
        size: bytes.len() as u64,
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
        dod: String::new(),
    };
    let json = serde_json::to_string(&meta).map_err(|e| bad(&format!("serialize: {e}")))?;
    if json.len() > MAX_META_BYTES {
        return Err(bad("meta_too_big"));
    }
    Ok(json)
}

/// Проверить meta, пришедшую «снаружи» (бот получил файл от человека).
/// Возвращает объект или код ошибки; на диск ничего не пишет.
pub fn parse_meta(json: &str) -> Result<BotAttachment, String> {
    if json.len() > MAX_META_BYTES {
        return Err(bad("meta_too_big"));
    }
    let meta: BotAttachment =
        serde_json::from_str(json).map_err(|e| bad(&format!("parse: {e}")))?;
    if !meta.vault_attachment {
        return Err(bad("not_attachment"));
    }
    sanitize_name(&meta.name)?;
    if meta.size == 0 {
        return Err(bad("empty_file"));
    }
    if meta.size as usize > MAX_BOT_ATTACHMENT_BYTES {
        return Err(bad("too_big"));
    }
    if meta.data.is_empty() && meta.dod.is_empty() {
        return Err(bad("no_payload"));
    }
    if !meta.data.is_empty() {
        let approx = meta.data.len() * 3 / 4;
        if approx > MAX_BOT_ATTACHMENT_BYTES + 4 {
            return Err(bad("data_too_big"));
        }
    }
    Ok(meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_parses_meta() {
        let json = build_meta("report.pdf", "application/pdf", b"hello").unwrap();
        let meta = parse_meta(&json).unwrap();
        assert_eq!(meta.name, "report.pdf");
        assert_eq!(meta.size, 5);
        assert!(meta.data.starts_with("aGVsbG8"));
        assert!(meta.vault_attachment);
    }

    #[test]
    fn rejects_paths_and_control_chars_in_name() {
        assert_eq!(sanitize_name("../etc/passwd").unwrap_err(), "bot.invalid_attachment|name_path");
        assert_eq!(sanitize_name("a/b.txt").unwrap_err(), "bot.invalid_attachment|name_path");
        assert_eq!(sanitize_name("a\u{0007}.txt").unwrap_err(), "bot.invalid_attachment|name_control");
        assert_eq!(sanitize_name("   ").unwrap_err(), "bot.invalid_attachment|name_empty");
    }

    #[test]
    fn rejects_executables_and_scripts() {
        for name in ["virus.exe", "run.sh", "x.PS1", "app.apk", "lib.so", "installer.msi"] {
            assert!(!is_sendable(name), "{name} должен быть запрещён");
            assert!(build_meta(name, "application/octet-stream", b"x").is_err());
        }
        // Обычные вложения проходят.
        for name in ["report.pdf", "photo.jpg", "voice.ogg", "data.zip", "notes"] {
            assert!(is_sendable(name), "{name} должен быть разрешён");
        }
    }

    #[test]
    fn honours_size_limit() {
        let big = vec![0u8; MAX_BOT_ATTACHMENT_BYTES + 1];
        assert!(build_meta("big.bin", "application/octet-stream", &big).is_err());
        let edge = vec![7u8; MAX_BOT_ATTACHMENT_BYTES];
        assert!(build_meta("edge.bin", "application/octet-stream", &edge).is_ok());
        assert!(build_meta("empty.txt", "text/plain", b"").is_err());
    }

    #[test]
    fn parse_meta_rejects_broken_and_foreign() {
        assert!(parse_meta("{не json").is_err());
        assert_eq!(
            parse_meta(r#"{"vault_attachment":false,"name":"a.txt","size":1,"data":"AA=="}"#).unwrap_err(),
            "bot.invalid_attachment|not_attachment"
        );
        let no_payload = r#"{"vault_attachment":true,"name":"a.txt","size":3}"#;
        assert_eq!(parse_meta(no_payload).unwrap_err(), "bot.invalid_attachment|no_payload");
        let cero = r#"{"vault_attachment":true,"name":"a.txt","size":0,"data":"AA=="}"#;
        assert_eq!(parse_meta(cero).unwrap_err(), "bot.invalid_attachment|empty_file");
    }

    #[test]
    fn mime_is_sanitized() {
        assert!(build_meta("a.txt", "text/plain\ninjection: 1", b"x").is_err());
        assert!(build_meta("a.txt", &"t".repeat(101), b"x").is_err());
        assert!(build_meta("a.txt", "", b"x").is_ok(), "пустой MIME допустим");
    }
}
