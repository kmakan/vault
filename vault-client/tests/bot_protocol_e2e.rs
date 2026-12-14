//! Сквозной контракт ботов: опубликованный каталог, вложение, кнопки, команды.
//!
//! Отличие от юнит-тестов модулей: здесь проверяется **цепочка целиком**, и
//! прежде всего то, что лежит на сайте. Каталог берётся из репозитория
//! (`bots/catalog/index.json` — тот самый файл, что выложен на
//! https://vault-msg.ru/bots/index.json), поэтому тест ловит случай «локально
//! подписали одним, а на устройстве подпись не сходится».
//!
//! Сеть тест не трогает: он читает файл из дерева. Проверка «файл на сервере
//! тот же» — отдельный шаг приёмки (sha256), он в docs/testing/bots-acceptance.md.

use vault_client::vault::bot_catalog::{parse_catalog, BotCatalogTrust};
use vault_client::vault::bot_commands::{
    hints_for, matches_prefix, parse_commands, BOT_COMMANDS_TYPE,
};
use vault_client::vault::bot_files::{build_meta, parse_meta};
use vault_client::vault::bot_ui::{
    is_bot_message, parse_callback, parse_ui, ui_to_json, BotUi, BOT_CALLBACK_TYPE, BOT_UI_TYPE,
};

fn repo_catalog_text() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bots/catalog/index.json");
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("каталог {} недоступен: {e}", path.display()))
}

/// Опубликованный каталог обязан разбираться и считаться доверенным самому себе.
#[test]
fn published_catalog_is_parseable_and_self_trusted() {
    let text = repo_catalog_text();
    // Ключ издателя берём из самого файла: проверяем, что подпись сходится с
    // содержимым, а не «файл похож на каталог».
    let unsigned: serde_json::Value = serde_json::from_str(&text).expect("каталог — JSON");
    let pub_key = unsigned["pub"].as_str().expect("в каталоге есть pub").to_string();

    let (catalog, trust) = parse_catalog(&text, &[pub_key]).expect("опубликованный каталог принят");
    assert_eq!(trust, BotCatalogTrust::Trusted);
    assert_eq!(catalog.version, 1);
    // Пустой каталог — легальное состояние до появления первых ботов.
    assert!(catalog.entries.len() <= 500);

    // Тот же файл без доверия издателю — UnknownPublisher, а не отказ разбора.
    let (_, untrusted) = parse_catalog(&text, &[]).expect("разбор не зависит от доверия");
    assert_eq!(untrusted, BotCatalogTrust::UnknownPublisher);
}

/// Подмена содержимого каталога обязана ломать подпись.
#[test]
fn tampered_published_catalog_is_rejected() {
    let text = repo_catalog_text();
    let mut value: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    // Подменяем подпись, содержимое оставляем: именно так выглядит попытка
    // выдать чужой каталог за наш.
    value["sig"] = serde_json::Value::String("A".repeat(88));
    let tampered = serde_json::to_string(&value).expect("сериализация");
    let err = parse_catalog(&tampered, &[]).expect_err("подмена должна быть отклонена");
    assert!(err.starts_with("bot.catalog_invalid|"), "код ошибки: {err}");
}

/// Цепочка «кнопки → нажатие» в том виде, в каком её проходит живой бот.
#[test]
fn ui_to_callback_chain() {
    let ui = BotUi {
        text: "Выберите действие".into(),
        buttons: vec![
            vault_client::vault::bot_ui::BotButton {
                id: "yes".into(),
                label: "Да".into(),
                data: "d1".into(),
                kind: Default::default(),
            },
        ],
    };
    let json = ui_to_json(&ui).expect("сообщение с кнопками собирается");
    assert!(is_bot_message(BOT_UI_TYPE), "тип bot_ui относится к ботам");
    assert!(is_bot_message(BOT_CALLBACK_TYPE));

    let parsed = parse_ui(&json).expect("сообщение с кнопками разбирается");
    assert_eq!(parsed.buttons.len(), 1);

    // Пользователь нажимает кнопку — мост получает ровно эти данные.
    let cb = serde_json::json!({
        "id": parsed.buttons[0].id,
        "data": parsed.buttons[0].data,
        "msg_id": "m-1",
    });
    let parsed_cb = parse_callback(&cb.to_string()).expect("нажатие разбирается");
    assert_eq!(parsed_cb.id, "yes");
    assert_eq!(parsed_cb.data, "d1");
    assert_eq!(parsed_cb.msg_id, "m-1");
}

/// Команды: разбор, подсказки по языкам и фильтрация по префиксу.
#[test]
fn commands_chain() {
    let text = r#"{"commands":[
        // hygiene:cjk-begin — фикстура протокола: китайское описание — ДАННЫЕ теста
        {"cmd":"start","desc":"Начать","descriptions":{"ru":"Начать","en":"Start","zh":"开始"}},
        // hygiene:cjk-end
        {"cmd":"report","desc":"Отчёт","descriptions":{"ru":"Отчёт","en":"Report"}}
    ]}"#;
    let list = parse_commands(text).expect("список команд разбирается");
    assert_eq!(list.commands.len(), 2);

    let ru = hints_for(&list, "ru");
    assert_eq!(ru[0], ("start".to_string(), "Начать".to_string()));
    assert_eq!(ru[1].1, "Отчёт");

    // Нет китайского у `report` — откат на английский, а не пустая строка.
    let zh = hints_for(&list, "zh");
    assert_eq!(zh[1].1, "Report");

    assert!(matches_prefix("report", "rep"));
    assert!(!matches_prefix("report", "x"));
    assert!(is_bot_message(BOT_COMMANDS_TYPE));
}

/// Вложение: сборка из байтов → разбор → размер и данные на месте.
#[test]
fn attachment_chain() {
    let bytes = b"%PDF-1.4 test report";
    let meta_json = build_meta("report.pdf", "application/pdf", bytes).expect("meta собирается");
    assert!(meta_json.contains("\"vault_attachment\":true"));
    let meta = parse_meta(&meta_json).expect("meta разбирается");
    assert_eq!(meta.name, "report.pdf");
    assert_eq!(meta.size, bytes.len() as u64);
    assert_eq!(meta.mime_type, "application/pdf");

    // Исполняемый файл бот отправить не может — даже если мост попросит.
    let denied = build_meta("payload.sh", "text/x-shellscript", b"rm -rf /");
    assert_eq!(
        denied.expect_err("скрипт запрещён"),
        "bot.invalid_attachment|denied_ext=sh"
    );
}
