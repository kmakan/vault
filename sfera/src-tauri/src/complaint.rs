//! Жалоба на контент: текст письма оператору и отправка через SMTP Sfera.
//!
//! Зачем в Rust, а не в интерфейсе. Текст жалобы покидает устройство и уходит
//! человеку, который принимает по нему решение: его форма — такой же контракт,
//! как формат поста. Если собирать его в JS, любая правка вёрстки незаметно
//! поменяет то, что увидит оператор.
//!
//! Правила, которые легко потерять при переносе:
//!
//! 1. **Отсутствующее поле — прочерк**, а не пустая строка: строка «Автор: —»
//!    честнее строки «Автор: » и не выглядит обрезанной.
//! 2. **Тело поста режется по символам, а не по байтам**: иначе кириллица
//!    рвётся посередине символа и жалоба приходит с мусором.
//! 3. **Порядок полей фиксирован**: оператор разбирает жалобы глазами, ему
//!    нужен предсказуемый вид, а не «как получилось в шаблоне».
//! 4. **Адрес оператора — один на проект**: почта домена не поднята, поэтому
//!    жалобы идут на ящик оператора, а не на адрес вида support@домен.

use serde::Serialize;

/// Куда уходят жалобы. Тот же ящик, что у мессенджера: почтовый сервер домена
/// не поднят, и «support@домен» письма не примет.
pub const OPERATOR_EMAIL: &str = "support@vault-msg.tech";

/// Сколько символов тела поста попадает в письмо.
pub const MAX_BODY_CHARS: usize = 500;

/// Поля жалобы. `Option` — потому что в реальном посте чего-то может не быть,
/// и это нормально: жалоба не должна падать из-за отсутствующего автора.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ComplaintFields {
    pub post_id: Option<String>,
    pub author_fp: Option<String>,
    pub post_ts: Option<i64>,
    /// Тело поста: обрезается и нормализуется.
    pub body: Option<String>,
    /// Что именно не так («спам», «оскорбления», …). Свободный текст.
    pub reason: Option<String>,
    /// Отпечаток того, кто жалуется.
    pub reporter_fp: Option<String>,
}

fn field(value: Option<&String>) -> String {
    match value {
        Some(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => "—".to_string(),
    }
}

/// Обрезает тело поста по символам, схлопывая переводы строк в пробелы:
/// многострочный пост не должен превращать письмо в «лестницу».
pub fn short_body(body: Option<&String>) -> String {
    let Some(raw) = body else {
        return "—".to_string();
    };
    let normalized = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return "—".to_string();
    }
    if normalized.chars().count() <= MAX_BODY_CHARS {
        return normalized;
    }
    let cut: String = normalized.chars().take(MAX_BODY_CHARS).collect();
    format!("{cut}…")
}

/// Тема письма: без тела и без отпечатков — только чтобы оператор мог сортировать.
pub fn complaint_subject() -> String {
    "Sfera: жалоба на контент".to_string()
}

/// Текст письма. Форма фиксирована, проверяется тестом.
pub fn complaint_text(fields: &ComplaintFields) -> String {
    let ts = match fields.post_ts {
        Some(v) if v > 0 => v.to_string(),
        _ => "—".to_string(),
    };
    format!(
        "Жалоба на контент\n\
         \n\
         Отправитель: {reporter}\n\
         Идентификатор поста: {post_id}\n\
         Автор: {author}\n\
         Время поста (unix): {ts}\n\
         Категория: {reason}\n\
         \n\
         Текст поста:\n\
         {body}\n",
        reporter = field(fields.reporter_fp.as_ref()),
        post_id = field(fields.post_id.as_ref()),
        author = field(fields.author_fp.as_ref()),
        ts = ts,
        reason = field(fields.reason.as_ref()),
        body = short_body(fields.body.as_ref()),
    )
}

/// Проверка перед отправкой: жалоба без сути бессмысленна.
///
/// Требуем либо причину, либо тело поста — иначе оператор получает письмо
/// «на что-то пожалуйста», на которое невозможно ответить.
pub fn validate(fields: &ComplaintFields) -> Result<(), String> {
    let has_reason = fields
        .reason
        .as_ref()
        .map(|r| !r.trim().is_empty())
        .unwrap_or(false);
    let has_body = fields
        .body
        .as_ref()
        .map(|b| !b.trim().is_empty())
        .unwrap_or(false);
    if !has_reason && !has_body {
        return Err("жалоба без причины и без текста поста: нечего проверять".to_string());
    }
    Ok(())
}

/// Собирает и отправляет жалобу синхронно, в своём tokio-runtime.
///
/// Так же, как обычная доставка Sfera: SMTP-клиент не `Send` между потоками,
/// поэтому «async-команда напрямую» не собирается. Свой runtime на один вызов
/// держит это внутри одной нити и не тащит `!Send` через границу команды.
pub fn send_complaint_blocking(fields: &ComplaintFields) -> Result<(), String> {
    validate(fields)?;
    let config = crate::smtp::SmtpConfig::from_env()?
        .ok_or_else(|| "почта Sfera не настроена: жалоба не отправлена".to_string())?;
    let text = complaint_text(fields);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("SMTP runtime: {e}"))?;
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runtime.block_on(config.send(OPERATOR_EMAIL, &complaint_subject(), &text))
    })) {
        Ok(inner) => inner.map_err(|e| format!("жалоба не отправлена: {e}")),
        Err(_) => Err("SMTP-клиент упал: жалоба не отправлена".to_string()),
    }
}

/// Отправляет жалобу оператору через почту Sfera.
///
/// Ошибка вместо тихого успеха: если почта не настроена, человек должен узнать,
/// что жалоба не ушла, — иначе он уверен, что сообщил, а сообщение потерялось.
#[tauri::command]
pub async fn sfera_report_content(
    post_id: Option<String>,
    author_fp: Option<String>,
    post_ts: Option<i64>,
    body: Option<String>,
    reason: Option<String>,
    reporter_fp: Option<String>,
) -> Result<(), String> {
    let fields = ComplaintFields {
        post_id,
        author_fp,
        post_ts,
        body,
        reason,
        reporter_fp,
    };
    // Сеть не должна занимать поток интерфейса: уводим отправку в пул.
    tauri::async_runtime::spawn_blocking(move || send_complaint_blocking(&fields))
        .await
        .map_err(|e| format!("отправка жалобы прервана: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ComplaintFields {
        ComplaintFields {
            post_id: Some("p-1".into()),
            author_fp: Some("ab:cd".into()),
            post_ts: Some(1_760_000_000),
            body: Some("Текст поста".into()),
            reason: Some("спам".into()),
            reporter_fp: Some("ef:01".into()),
        }
    }

    #[test]
    fn complaint_has_fixed_field_order() {
        let text = complaint_text(&sample());
        let order: Vec<&str> = text
            .lines()
            .filter(|l| l.contains(": "))
            .map(|l| l.split(':').next().unwrap_or(""))
            .collect();
        assert_eq!(
            order,
            vec!["Отправитель", "Идентификатор поста", "Автор", "Время поста (unix)", "Категория"],
            "порядок полей не должен меняться: {text}"
        );
    }

    #[test]
    fn missing_fields_become_dash_not_empty() {
        let text = complaint_text(&ComplaintFields {
            post_id: None,
            author_fp: Some("   ".into()),
            post_ts: None,
            body: None,
            reason: None,
            reporter_fp: None,
        });
        assert!(text.contains("Отправитель: —"), "{text}");
        assert!(text.contains("Автор: —"), "{text}");
        assert!(text.contains("Время поста (unix): —"), "{text}");
        assert!(!text.contains("Отправитель: \n"), "пустых значений быть не должно");
    }

    #[test]
    fn body_is_cut_by_chars_not_bytes() {
        let long = "я".repeat(MAX_BODY_CHARS + 50);
        let cut = short_body(Some(&long));
        assert_eq!(cut.chars().count(), MAX_BODY_CHARS + 1, "обрезка плюс многоточие");
        assert!(cut.ends_with('…'));
        // Валидный UTF-8: если резали по байтам, кириллица развалилась бы.
        assert!(std::str::from_utf8(cut.as_bytes()).is_ok());
    }

    #[test]
    fn multiline_body_is_collapsed() {
        let body = "первая строка\n\nвторая   строка".to_string();
        assert_eq!(short_body(Some(&body)), "первая строка вторая строка");
    }

    #[test]
    fn validation_requires_reason_or_body() {
        let mut f = sample();
        f.reason = Some("  ".into());
        f.body = Some("".into());
        assert!(validate(&f).is_err(), "пустая жалоба должна отклоняться");
        f.body = Some("текст".into());
        assert!(validate(&f).is_ok(), "тела поста достаточно");
        f.body = None;
        f.reason = Some("спам".into());
        assert!(validate(&f).is_ok(), "причины достаточно");
    }

    #[test]
    fn operator_address_is_project_mailbox() {
        // Почта домена поднята и проверена 11.12.2026: входящие на support@ доходят
        // (Gmail → support@ = INBOX). Адрес обязан быть на нашем домене, чтобы жалоба
        // не уходила в личный ящик и совпадала с адресом поддержки в карточке магазина.
        assert_eq!(OPERATOR_EMAIL, "support@vault-msg.tech");
        assert!(OPERATOR_EMAIL.ends_with("@vault-msg.tech"));
    }
}
