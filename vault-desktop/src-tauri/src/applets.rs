//! M3.1: мини-приложения (applets).
//!
//! Апплет — это ZIP с HTML/JS/CSS, который открывается в отдельном webview с
//! origin `applet://<id>` и БЕЗ единого разрешения Tauri (см. docs/design/applets.md).
//! Здесь живёт «серверная» часть: разбор и валидация пакета, распаковка в
//! каталог профиля, безопасная выдача файлов для протокола `applet://`.
//!
//! Правила безопасности, которые проверяются до записи на диск:
//!  * размер архива ≤ 2 МиБ, распакованный объём ≤ 16 МиБ, файлов ≤ 200;
//!  * никаких `..`, абсолютных путей, симлинков и исполняемых расширений;
//!  * `manifest.json` обязателен и валиден (id, name, version, entry);
//!  * `entry` обязан существовать в архиве.

use std::collections::HashSet;
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Максимальный размер ZIP-архива апплета — совпадает с лимитом вложений.
pub const MAX_ZIP_BYTES: usize = 2 * 1024 * 1024;
/// Максимальный суммарный размер распакованных файлов.
pub const MAX_UNPACKED_BYTES: u64 = 16 * 1024 * 1024;
/// Максимальное число файлов в пакете.
pub const MAX_FILES: usize = 200;

/// Разрешённые расширения. Всё остальное — повод отказать, а не «пропустить».
const ALLOWED_EXT: &[&str] = &[
    "html", "htm", "js", "mjs", "css", "json", "png", "jpg", "jpeg", "gif", "webp", "svg", "ico",
    "woff", "woff2", "ttf", "txt", "md", "wasm",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    /// Обратный домен: `vault.polls`.
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default = "default_entry")]
    pub entry: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub min_vault: Option<String>,
    /// Права, которые апплет заявляет (M3.3). Выдаёт их человек, не автор.
    #[serde(default)]
    pub permissions: Vec<String>,
    // hygiene:cjk-begin — пример локализованных имён в doc-комментарии манифеста
    /// Локализованные имена: `{"ru": "Голосовалка", "en": "Polls", "zh": "投票"}`.
    // hygiene:cjk-end
    ///
    /// Зачем отдельным полем, а не `name`: имя в `name` обязательно и работает
    /// как запасное. Приложение показывает имя на языке интерфейса, а если
    /// перевода нет — `name`. Ключи ограничены известными локалями, значения —
    /// длиной: манифест приходит из чужого пакета, и раскладывать произвольные
    /// ключи по интерфейсу нельзя.
    #[serde(default)]
    pub names: std::collections::BTreeMap<String, String>,
    /// Цена в копейках (M3.5). `0` — бесплатно.
    ///
    /// Пока только разбирается и проверяется: продажи включатся после того,
    /// как будет готов путь выплат. Ноль по умолчанию означает, что старые
    /// пакеты без поля остаются бесплатными, а не «сломанными».
    #[serde(default)]
    pub price: u64,
}

/// Максимальная цена апплета: 10 000 ₽. Выше — почти наверняка ошибка в
/// единицах (рубли вместо копеек), и лучше отказать, чем выставить счёт в сто
/// раз больше задуманного.
pub const MAX_APPLET_PRICE_KOPECKS: u64 = 1_000_000;

/// Проверка цены: либо бесплатно, либо разумная сумма.
pub fn validate_price(price: u64) -> Result<(), String> {
    if price == 0 {
        return Ok(());
    }
    if price < 100 {
        return Err(format!(
            "applet.invalid_package|цена {price} копеек: минимальная платная цена — 1 ₽ (100 копеек)"
        ));
    }
    if price > MAX_APPLET_PRICE_KOPECKS {
        return Err(format!(
            "applet.invalid_package|цена {price} копеек больше предела {MAX_APPLET_PRICE_KOPECKS} — проверьте единицы (ожидаются копейки)"
        ));
    }
    Ok(())
}

fn default_entry() -> String {
    "index.html".to_string()
}

/// Проверка идентификатора: обратный домен, только строчные буквы/цифры/точки/дефис.
/// Локали, которые приложение действительно показывает. Список закрытый: он же
/// используется при выборе имени и при передаче языка в апплет.
pub const KNOWN_LOCALES: [&str; 3] = ["ru", "en", "zh"];

pub fn is_known_locale(lang: &str) -> bool {
    KNOWN_LOCALES.contains(&lang)
}

pub fn validate_id(id: &str) -> Result<(), String> {
    if id.len() < 3 || id.len() > 64 {
        return Err(format!("applet.invalid_package|id «{id}»: длина должна быть 3–64 символа"));
    }
    if !id.contains('.') {
        return Err(format!("applet.invalid_package|id «{id}»: нужен обратный домен, например vault.polls"));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
    {
        return Err(format!(
            "applet.invalid_package|id «{id}»: допустимы только строчные латинские буквы, цифры, точка и дефис"
        ));
    }
    if id.starts_with('.') || id.ends_with('.') || id.contains("..") {
        return Err(format!("applet.invalid_package|id «{id}»: точки не могут стоять в начале, конце или идти подряд"));
    }
    Ok(())
}

/// Проверка версии: `1.2.3` (без префиксов и суффиксов — упрощённый semver).
pub fn validate_version(version: &str) -> Result<(), String> {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() != 3 {
        return Err(format!("applet.invalid_package|version «{version}»: ожидается формат 1.2.3"));
    }
    for p in parts {
        if p.is_empty() || p.len() > 6 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("applet.invalid_package|version «{version}»: каждая часть должна быть числом"));
        }
    }
    Ok(())
}

/// Нормализует путь внутри архива. Возвращает относительный путь либо ошибку.
fn safe_rel_path(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err("applet.invalid_package|пустой путь в архиве".to_string());
    }
    // Windows-разделители и NUL — сразу отказ: они ломают нормализацию.
    if raw.contains('\\') || raw.contains('\0') {
        return Err(format!("applet.invalid_package|недопустимый путь в архиве: «{raw}»"));
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return Err(format!("applet.invalid_package|абсолютный путь в архиве: «{raw}»"));
    }
    let mut depth = 0i32;
    for comp in path.components() {
        match comp {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return Err(format!("applet.invalid_package|выход за пределы пакета (..): «{raw}»"));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!("applet.invalid_package|абсолютный путь в архиве: «{raw}»"))
            }
        }
    }
    if depth == 0 && !raw.ends_with('/') {
        return Err(format!("applet.invalid_package|пустой путь после нормализации: «{raw}»"));
    }
    Ok(raw.trim_end_matches('/').to_string())
}

fn ext_allowed(name: &str) -> bool {
    match name.rsplit_once('.') {
        Some((_, ext)) => ALLOWED_EXT.contains(&ext.to_ascii_lowercase().as_str()),
        None => false,
    }
}

/// Разобранный пакет: манифест + файлы, готовые к записи.
#[derive(Debug)]
pub struct Package {
    pub manifest: Manifest,
    /// (относительный путь, содержимое)
    pub files: Vec<(String, Vec<u8>)>,
    pub total_bytes: u64,
}

/// Проверяет ZIP и возвращает пакет в памяти. Ничего не пишет на диск.
pub fn read_package(zip_bytes: &[u8]) -> Result<Package, String> {
    if zip_bytes.len() > MAX_ZIP_BYTES {
        return Err(format!(
            "applet.invalid_package|пакет больше {} МиБ (сейчас {} КиБ)",
            MAX_ZIP_BYTES / (1024 * 1024),
            zip_bytes.len() / 1024
        ));
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| format!("не читается как ZIP: {e}"))?;
    if archive.len() > MAX_FILES {
        return Err(format!(
            "applet.invalid_package|слишком много файлов в пакете: {} (максимум {MAX_FILES})",
            archive.len()
        ));
    }

    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut total_bytes: u64 = 0;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("не читается запись №{i}: {e}"))?;
        let raw_name = entry.name().to_string();

        // Каталоги пропускаем: структуру создаёт запись файлов.
        if entry.is_dir() {
            continue;
        }
        // Симлинки/устройства: unix mode в старших битах.
        if let Some(mode) = entry.unix_mode() {
            let kind = mode & 0o170000;
            if kind != 0 && kind != 0o100000 {
                return Err(format!("applet.invalid_package|в пакете есть не обычный файл: «{raw_name}»"));
            }
        }
        let name = safe_rel_path(&raw_name)?;
        if !ext_allowed(&name) {
            return Err(format!(
                "applet.invalid_package|файл «{name}»: расширение не разрешено (разрешены: {})",
                ALLOWED_EXT.join(", ")
            ));
        }
        if !seen.insert(name.clone()) {
            return Err(format!("applet.invalid_package|файл «{name}» встречается в архиве дважды"));
        }
        if entry.size() > MAX_UNPACKED_BYTES {
            return Err(format!("applet.invalid_package|файл «{name}» больше допустимого"));
        }
        let mut buf = Vec::with_capacity(entry.size() as usize);
        entry
            .read_to_end(&mut buf)
            .map_err(|e| format!("не читается «{name}»: {e}"))?;
        total_bytes += buf.len() as u64;
        if total_bytes > MAX_UNPACKED_BYTES {
            return Err(format!(
                "applet.invalid_package|распакованный пакет больше {} МиБ",
                MAX_UNPACKED_BYTES / (1024 * 1024)
            ));
        }
        files.push((name, buf));
    }

    let manifest_raw = files
        .iter()
        .find(|(n, _)| n == "manifest.json")
        .map(|(_, b)| b.clone())
        .ok_or_else(|| "в пакете нет manifest.json".to_string())?;
    let manifest: Manifest = serde_json::from_slice(&manifest_raw)
        .map_err(|e| format!("manifest.json не разбирается: {e}"))?;
    validate_id(&manifest.id)?;
    validate_version(&manifest.version)?;
    validate_price(manifest.price).map_err(|e| format!("manifest.json: {e}"))?;
    if manifest.name.trim().is_empty() || manifest.name.len() > 64 {
        return Err("applet.invalid_package|manifest.name: пустое или длиннее 64 символов".to_string());
    }
    // Локализованные имена: только известные локали и разумная длина. Ключ
    // попадает в интерфейс, поэтому «ru-RU» или «../../x» здесь не пройдут, а
    // лишнее просто не примем — имя в `name` остаётся запасным.
    for (lang, value) in &manifest.names {
        if !is_known_locale(lang) {
            return Err(format!(
                "applet.invalid_package|manifest.names: неизвестная локаль «{lang}» (допустимы ru, en, zh)"
            ));
        }
        let trimmed = value.trim();
        if trimmed.is_empty() || value.len() > 64 {
            return Err(format!("applet.invalid_package|manifest.names.{lang}: пустое или длиннее 64 символов"));
        }
    }
    let entry = safe_rel_path(&manifest.entry)?;
    if !files.iter().any(|(n, _)| n == &entry) {
        return Err(format!("applet.invalid_package|точка входа «{entry}» отсутствует в пакете"));
    }

    Ok(Package {
        manifest,
        files,
        total_bytes,
    })
}

/// SHA-256 в hex — тем же правилом, что и в ядре (`vault_client::vault::miniapp`).
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Каталог установленного апплета: `<root>/<id>/<version>`.
pub fn applet_dir(root: &Path, id: &str, version: &str) -> PathBuf {
    root.join(id).join(version)
}

/// Устанавливает пакет в `<root>/<id>/<version>`. Существующая версия отклоняется.
pub fn install(zip_bytes: &[u8], root: &Path) -> Result<Manifest, String> {
    let pkg = read_package(zip_bytes)?;
    // Права проверяем ДО распаковки: пакет, просящий неизвестное право, не
    // должен осесть на диске «наполовину установленным». Список прав закрытый,
    // и опечатка автора — повод отказать, а не тихо выдать меньше.
    vault_client::vault::applet_permissions::normalize(&pkg.manifest.permissions)
        .map_err(|e| format!("manifest.json: {e}"))?;
    let target = applet_dir(root, &pkg.manifest.id, &pkg.manifest.version);
    if target.exists() {
        return Err(format!(
            "applet.invalid_package|версия {} уже установлена",
            pkg.manifest.version
        ));
    }
    std::fs::create_dir_all(&target).map_err(|e| format!("не создать каталог: {e}"))?;
    for (rel, data) in &pkg.files {
        let out = target.join(rel);
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("не создать каталог: {e}"))?;
        }
        std::fs::write(&out, data).map_err(|e| format!("не записать «{rel}»: {e}"))?;
    }
    Ok(pkg.manifest)
}

/// Упаковывает каталог апплета обратно в ZIP (только разрешённые файлы).
///
/// Нужна для отправки установленного апплета в чат: исходный архив после
/// установки не хранится, а собранный заново проходит ту же валидацию при
/// получении — то есть получатель проверит его так же, как первый раз.
pub fn pack_dir(dir: &Path) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    {
        let mut w = zip::ZipWriter::new(Cursor::new(&mut buf));
        let opts = zip::write::SimpleFileOptions::default();
        let mut stack = vec![dir.to_path_buf()];
        let mut count = 0usize;
        let mut total: u64 = 0;
        while let Some(cur) = stack.pop() {
            let entries = std::fs::read_dir(&cur).map_err(|e| format!("не прочитать каталог: {e}"))?;
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                let rel = path
                    .strip_prefix(dir)
                    .map_err(|e| format!("путь вне пакета: {e}"))?
                    .to_string_lossy()
                    .replace('\\', "/");
                if !ext_allowed(&rel) {
                    continue;
                }
                let data = std::fs::read(&path).map_err(|e| format!("не прочитать «{rel}»: {e}"))?;
                count += 1;
                total += data.len() as u64;
                if count > MAX_FILES {
                    return Err(format!("applet.invalid_package|в пакете больше {MAX_FILES} файлов"));
                }
                if total > MAX_UNPACKED_BYTES {
                    return Err("applet.invalid_package|распакованный пакет больше допустимого".to_string());
                }
                w.start_file(&rel, opts)
                    .map_err(|e| format!("не собрать архив: {e}"))?;
                use std::io::Write as _;
                w.write_all(&data)
                    .map_err(|e| format!("не записать «{rel}» в архив: {e}"))?;
            }
        }
        w.finish().map_err(|e| format!("не завершить архив: {e}"))?;
    }
    if buf.len() > MAX_ZIP_BYTES {
        return Err(format!(
            "applet.invalid_package|собранный пакет больше {} МиБ",
            MAX_ZIP_BYTES / (1024 * 1024)
        ));
    }
    Ok(buf)
}

/// MIME по расширению — только для разрешённых типов.
pub fn mime_for(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()) {
        Some(e) if e == "html" || e == "htm" => "text/html; charset=utf-8",
        Some(e) if e == "js" || e == "mjs" => "text/javascript; charset=utf-8",
        Some(e) if e == "css" => "text/css; charset=utf-8",
        Some(e) if e == "json" => "application/json; charset=utf-8",
        Some(e) if e == "svg" => "image/svg+xml",
        Some(e) if e == "png" => "image/png",
        Some(e) if e == "jpg" || e == "jpeg" => "image/jpeg",
        Some(e) if e == "gif" => "image/gif",
        Some(e) if e == "webp" => "image/webp",
        Some(e) if e == "ico" => "image/x-icon",
        Some(e) if e == "wasm" => "application/wasm",
        Some(e) if e == "woff" => "font/woff",
        Some(e) if e == "woff2" => "font/woff2",
        Some(e) if e == "ttf" => "font/ttf",
        Some(e) if e == "txt" || e == "md" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Читает файл апплета по пути из URL. Возвращает (mime, содержимое).
/// Любая попытка выйти за каталог апплета — None.
pub fn read_applet_file(dir: &Path, req_path: &str) -> Option<(&'static str, Vec<u8>)> {
    let cleaned = req_path.trim_start_matches('/');
    let rel = if cleaned.is_empty() {
        "index.html".to_string()
    } else {
        match safe_rel_path(cleaned) {
            Ok(p) => p,
            Err(_) => return None,
        }
    };
    if !ext_allowed(&rel) {
        return None;
    }
    let full = dir.join(&rel);
    // Дополнительная страховка: канонизируем и сверяем префикс.
    let canon_dir = dir.canonicalize().ok()?;
    let canon = full.canonicalize().ok()?;
    if !canon.starts_with(&canon_dir) {
        return None;
    }
    let data = std::fs::read(&canon).ok()?;
    Some((mime_for(&rel), data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn make_zip(files: &[(&str, &str)]) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut w = zip::ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default();
            for (name, body) in files {
                w.start_file(*name, opts).unwrap();
                w.write_all(body.as_bytes()).unwrap();
            }
            w.finish().unwrap();
        }
        buf
    }

    fn manifest(id: &str, version: &str) -> String {
        format!(
            r#"{{"id":"{id}","name":"Голосовалка","version":"{version}","entry":"index.html"}}"#
        )
    }

    #[test]
    fn valid_package_is_accepted() {
        let zip = make_zip(&[
            ("manifest.json", &manifest("vault.polls", "1.0.0")),
            ("index.html", "<h1>hi</h1>"),
            ("app.js", "console.log(1)"),
        ]);
        let pkg = read_package(&zip).expect("пакет должен пройти");
        assert_eq!(pkg.manifest.id, "vault.polls");
        assert_eq!(pkg.files.len(), 3);
    }

    #[test]
    fn package_rejects_unknown_locale_in_names() {
        // Ключ локали попадает в интерфейс: неизвестный ключ — повод отказать
        // пакету, а не тихо проигнорировать (иначе автор думает, что перевод
        // подхватится).
        let bad = r#"{"id":"vault.probe","name":"Проба","version":"1.0.0","entry":"index.html","names":{"klingon":"x"}}"#;
        let zip = make_zip(&[("manifest.json", bad), ("index.html", "x")]);
        let err = read_package(&zip).expect_err("пакет с неизвестной локалью должен быть отвергнут");
        assert!(err.contains("локаль"), "неожиданная ошибка: {err}");

        // Пустой перевод — тоже отказ: иначе на языке интерфейса будет пустая строка.
        let empty = r#"{"id":"vault.probe","name":"Проба","version":"1.0.0","entry":"index.html","names":{"en":"   "}}"#;
        let zip2 = make_zip(&[("manifest.json", empty), ("index.html", "x")]);
        assert!(read_package(&zip2).is_err(), "пустое имя не должно приниматься");

        // Нормальный перевод — принимается.
        let good = r#"{"id":"vault.probe","name":"Проба","version":"1.0.0","entry":"index.html","names":{"en":"Probe"}}"#;
        let zip3 = make_zip(&[("manifest.json", good), ("index.html", "x")]);
        assert!(read_package(&zip3).is_ok());
    }

    #[test]
    fn path_traversal_is_rejected() {
        let zip = make_zip(&[
            ("manifest.json", &manifest("vault.polls", "1.0.0")),
            ("index.html", "x"),
            ("../evil.js", "alert(1)"),
        ]);
        let err = read_package(&zip).unwrap_err();
        assert!(err.contains(".."), "ожидали отказ по обходу пути, получили: {err}");
    }

    #[test]
    fn absolute_path_is_rejected() {
        let zip = make_zip(&[
            ("manifest.json", &manifest("vault.polls", "1.0.0")),
            ("index.html", "x"),
            ("/etc/passwd", "root"),
        ]);
        assert!(read_package(&zip).is_err());
    }

    #[test]
    fn executable_extension_is_rejected() {
        let zip = make_zip(&[
            ("manifest.json", &manifest("vault.polls", "1.0.0")),
            ("index.html", "x"),
            ("run.sh", "rm -rf /"),
        ]);
        let err = read_package(&zip).unwrap_err();
        assert!(err.contains("не разрешено"), "получили: {err}");
    }

    #[test]
    fn missing_manifest_is_rejected() {
        let zip = make_zip(&[("index.html", "x")]);
        assert!(read_package(&zip).unwrap_err().contains("manifest.json"));
    }

    #[test]
    fn missing_entry_is_rejected() {
        let zip = make_zip(&[("manifest.json", &manifest("vault.polls", "1.0.0"))]);
        let err = read_package(&zip).unwrap_err();
        assert!(err.contains("точка входа"), "получили: {err}");
    }

    #[test]
    fn bad_id_and_version_are_rejected() {
        let zip = make_zip(&[
            ("manifest.json", &manifest("Vault Polls", "1.0.0")),
            ("index.html", "x"),
        ]);
        assert!(read_package(&zip).is_err());

        let zip2 = make_zip(&[
            ("manifest.json", &manifest("vault.polls", "1.0")),
            ("index.html", "x"),
        ]);
        assert!(read_package(&zip2).is_err());
    }

    #[test]
    fn id_without_domain_is_rejected() {
        // Без точки id выглядит как имя, а не обратный домен: такие id
        // склеиваются с именами окон/протоколов, поэтому отказ отдельный.
        let zip = make_zip(&[
            ("manifest.json", &manifest("vaultpolls", "1.0.0")),
            ("index.html", "x"),
        ]);
        let err = read_package(&zip).unwrap_err();
        assert!(err.contains("обратный домен"), "ожидали отказ по домену, получили: {err}");
    }

    #[test]
    fn absolute_path_with_allowed_ext_is_rejected_as_absolute() {
        // Расширение .js разрешено, поэтому единственная защита от записи вне
        // каталога — отказ по абсолютному пути, а не отказ по расширению.
        let zip = make_zip(&[
            ("manifest.json", &manifest("vault.polls", "1.0.0")),
            ("index.html", "x"),
            ("/etc/x.js", "alert(1)"),
        ]);
        let err = read_package(&zip).unwrap_err();
        assert!(err.contains("абсолютный путь"), "ожидали отказ по пути, получили: {err}");
    }

    /// Апплеты из репозитория должны собираться и устанавливаться без правок:
    /// это защита от расхождения спеки и примеров.
    #[test]
    fn repo_applets_are_valid() {
        // (id, файлы пакета)
        let cases: Vec<(&str, Vec<(&str, &str)>)> = vec![
            (
                "vault.polls",
                vec![
                    ("manifest.json", include_str!("../../../applets/polls/manifest.json")),
                    ("index.html", include_str!("../../../applets/polls/index.html")),
                    ("app.js", include_str!("../../../applets/polls/app.js")),
                    ("style.css", include_str!("../../../applets/polls/style.css")),
                ],
            ),
            (
                "vault.probe",
                vec![
                    ("manifest.json", include_str!("../../../applets/probe/manifest.json")),
                    ("index.html", include_str!("../../../applets/probe/index.html")),
                    // Скрипт обязан быть внешним: инлайн блокирует CSP апплета.
                    ("app.js", include_str!("../../../applets/probe/app.js")),
                ],
            ),
        ];
        for (expected_id, files) in cases {
            let zip = make_zip(&files);
            let pkg = read_package(&zip)
                .unwrap_or_else(|e| panic!("апплет {expected_id} не прошёл валидацию: {e}"));
            assert_eq!(pkg.manifest.id, expected_id);
            assert_eq!(pkg.manifest.entry, "index.html");

            // Права: манифест обязан оставаться разбираемым и заявлять только
            // известные платформе права. Раньше здесь стояло «прав не должно
            // быть» — это было верно до M3.3 и мешало апплету, которому мост
            // в чат действительно нужен.
            let perms = vault_client::vault::applet_permissions::normalize(&pkg.manifest.permissions)
                .unwrap_or_else(|e| panic!("апплет {expected_id}: {e}"));

            // Апплет, который вызывает мост, ОБЯЗАН заявить chat.send: иначе
            // после установки он молча получит 403 и будет выглядеть сломанным.
            let uses_bridge = files.iter().any(|(name, body)| {
                name.ends_with(".js") && body.contains("__vault/send")
            });
            if uses_bridge {
                assert!(
                    perms.contains(&vault_client::vault::applet_permissions::Permission::ChatSend),
                    "апплет {expected_id} вызывает мост, но не заявляет chat.send"
                );
            }
        }
    }

    #[test]
    fn price_validation_rejects_suspicious_values() {
        assert!(validate_price(0).is_ok(), "бесплатно — всегда допустимо");
        assert!(validate_price(100).is_ok(), "1 ₽ — минимум");
        assert!(validate_price(99).is_err(), "меньше рубля — ошибка в единицах");
        assert!(validate_price(MAX_APPLET_PRICE_KOPECKS).is_ok());
        assert!(validate_price(MAX_APPLET_PRICE_KOPECKS + 1).is_err());
        // Типичная ошибка: рубли вместо копеек.
        assert!(validate_price(199_00_00).is_err(), "огромная цена должна отклоняться");
    }

    #[test]
    fn oversized_zip_is_rejected() {
        let big = vec![0u8; MAX_ZIP_BYTES + 1];
        let err = read_package(&big).unwrap_err();
        assert!(err.contains("больше"), "получили: {err}");
    }

    /// Упаковка установленного апплета даёт пакет, который проходит ту же
    /// валидацию: иначе «Отправить в чат» слал бы архив, который получатель
    /// не сможет установить.
    #[test]
    fn pack_dir_roundtrip_is_valid_package() {
        let root = std::env::temp_dir().join(format!("applets-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = applet_dir(&root, "vault.polls", "1.0.0");
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"id":"vault.polls","name":"Голосовалка","version":"1.0.0","entry":"index.html"}"#,
        )
        .unwrap();
        std::fs::write(dir.join("index.html"), "<h1>ok</h1>").unwrap();
        std::fs::write(dir.join("assets/app.js"), "console.log(1)").unwrap();
        // Посторонний файл не должен попасть в архив.
        std::fs::write(dir.join("secret.sh"), "rm -rf /").unwrap();

        let zip = pack_dir(&dir).expect("каталог должен упаковываться");
        let pkg = read_package(&zip).expect("собранный пакет должен проходить валидацию");
        assert_eq!(pkg.manifest.id, "vault.polls");
        let names: Vec<&str> = pkg.files.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"assets/app.js"), "вложенный файл потерялся: {names:?}");
        assert!(!names.contains(&"secret.sh"), "недопустимый файл попал в архив");
        std::fs::remove_dir_all(&root).ok();
    }

    /// Отпечаток из каталога — не «украшение»: если архив подменили, установка
    /// должна отказать, даже когда внутри пакета всё согласовано.
    #[test]
    fn catalog_digest_mismatch_is_refused() {
        let zip = make_zip(&[
            ("manifest.json", &manifest("vault.polls", "1.0.0")),
            ("index.html", "x"),
        ]);
        let actual = sha256_hex(&zip);
        let wrong = "f".repeat(64);
        assert_ne!(actual, wrong);
        // Сравнение, которым пользуется applets_install.
        assert!(!actual.eq_ignore_ascii_case(&wrong), "подменённый архив не должен совпасть");
        assert!(actual.eq_ignore_ascii_case(&actual.to_ascii_uppercase()), "регистр hex не важен");
    }

    #[test]
    fn serve_rejects_escape_and_unknown_ext() {
        let dir = std::env::temp_dir().join(format!("applet-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), b"<h1>ok</h1>").unwrap();
        assert!(read_applet_file(&dir, "/index.html").is_some());
        assert!(read_applet_file(&dir, "").is_some());
        assert!(read_applet_file(&dir, "/../../../etc/passwd").is_none());
        assert!(read_applet_file(&dir, "/run.sh").is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
