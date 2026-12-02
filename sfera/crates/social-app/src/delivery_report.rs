//! Отчёт о доставке поста: что автор реально смог отправить.
//!
//! Зачем. До этого число «получателей без материала доставки» уходило
//! в `eprintln!`: автор публиковал пост и не знал, что половина книги
//! контактов его не получит. Молчаливый отказ — худший вид отказа.
//!
//! Что здесь есть и чего нет. Отчёт — знание ОТПРАВИТЕЛЯ о собственной
//! отправке: сколько конвертов легло в очередь и для скольких адресатов
//! материала не нашлось. Это НЕ подтверждение прочтения: получатель здесь
//! ничего не сообщает, и статус `Sealed` значит «конверт поставлен в
//! очередь», а не «человек прочитал».
//!
//! Приватность. Имена получателей хранятся только при явном согласии
//! (`detailed`). Без согласия остаются лишь счётчики, а уже собранные
//! имена стираются при отзыве согласия — не в UI, а здесь, где данные
//! и живут.

/// Исход доставки одному получателю.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipientOutcome {
    /// Конверт собран и поставлен в очередь.
    Sealed,
    /// Не с чем шифровать: у контакта нет адресного материала.
    SkippedNoMaterial,
    /// Конверт собрать не удалось (ошибка формата/ключа).
    Failed,
}

impl RecipientOutcome {
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Sealed => "sealed",
            Self::SkippedNoMaterial => "skipped_no_material",
            Self::Failed => "failed",
        }
    }
}

/// Статус одного получателя. Заполняется только при согласии на аналитику.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RecipientStatus {
    /// Отпечаток получателя. Ни адреса, ни ключа здесь нет.
    pub fp: String,
    pub outcome: RecipientOutcome,
}

/// Что именно доставлялось. Отчёт про пост и отчёт про комментарий — разные
/// события: у них разные ключи и разная аудитория.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryKind {
    Post,
    Comment,
    Reaction,
    /// Событие заказа (заявка, счёт, выполнение): уходит адресату отдельным
    /// конвертом, и молча теряться не должно так же, как пост.
    Order,
    /// Подписанная карточка организации: каталог продавца уходит покупателю
    /// тем же адресным конвертом.
    BusinessCard,
}

impl DeliveryKind {
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Post => "post",
            Self::Comment => "comment",
            Self::Reaction => "reaction",
            Self::Order => "order",
            Self::BusinessCard => "business_card",
        }
    }
}

/// Отчёт по одной отправке: пост, комментарий или реакция.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DeliveryReport {
    /// ID отправленного элемента; ключ отчёта. Для реакции — ID поста:
    /// несколько реакций на один пост не должны вытеснять отчёты о постах.
    #[serde(alias = "post_id")]
    pub id: String,
    /// Тип элемента. `serde(default)` — снимок прежней версии был только о постах.
    #[serde(default = "default_kind")]
    pub kind: DeliveryKind,
    /// Когда отправлено (unix-сек).
    pub ts: u64,
    pub sealed: usize,
    pub skipped: usize,
    pub failed: usize,
    /// Поимённый разбор; пуст, если аналитика выключена.
    pub recipients: Vec<RecipientStatus>,
}

fn default_kind() -> DeliveryKind {
    DeliveryKind::Post
}

impl DeliveryReport {
    #[must_use]
    pub fn delivered(&self) -> usize {
        self.sealed
    }

    /// Доля доставленных, в процентах. `None`, если получателей не было.
    #[must_use]
    pub fn delivered_percent(&self) -> Option<u32> {
        let total = self.sealed + self.skipped + self.failed;
        if total == 0 {
            return None;
        }
        Some(((self.sealed as u64 * 100) / total as u64) as u32)
    }

    /// Есть ли у кого-то из получателей проблема, о которой надо сказать.
    #[must_use]
    pub fn has_problems(&self) -> bool {
        self.skipped > 0 || self.failed > 0
    }
}

/// Сколько отчётов держим. Аналитика — не архив: старые вытесняются, чтобы
/// книга не росла бесконечно на активном канале.
pub const REPORT_LIMIT: usize = 200;

/// Книга отчётов доставки.
#[derive(Clone, Debug, Default)]
pub struct DeliveryBook {
    reports: Vec<DeliveryReport>,
    detailed: bool,
}

impl DeliveryBook {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Согласие на поимённую аналитику.
    ///
    /// Отзыв согласия стирает уже собранные имена: согласие, которое
    /// действует только на будущее, оставляет у продавца всё, что собрано
    /// раньше, — это не отзыв.
    pub fn set_detailed(&mut self, detailed: bool) {
        self.detailed = detailed;
        if !detailed {
            for report in &mut self.reports {
                report.recipients.clear();
            }
        }
    }

    #[must_use]
    pub fn detailed(&self) -> bool {
        self.detailed
    }

    /// Записать отчёт. Поимённый разбор сохраняется только при согласии.
    pub fn record(&mut self, mut report: DeliveryReport) {
        if !self.detailed {
            report.recipients.clear();
        }
        if let Some(existing) = self
            .reports
            .iter_mut()
            .find(|known| known.id == report.id)
        {
            // Повторная публикация того же ID заменяет отчёт, а не дублирует.
            *existing = report;
            return;
        }
        self.reports.push(report);
        if self.reports.len() > REPORT_LIMIT {
            let excess = self.reports.len() - REPORT_LIMIT;
            self.reports.drain(0..excess);
        }
    }

    /// Отчёты, свежие первыми.
    #[must_use]
    pub fn reports(&self) -> Vec<DeliveryReport> {
        let mut out = self.reports.clone();
        out.reverse();
        out
    }

    #[must_use]
    pub fn report(&self, id: &str) -> Option<DeliveryReport> {
        self.reports
            .iter()
            .find(|report| report.id == id)
            .cloned()
    }

    /// Итог по всем отчётам: сколько конвертов ушло и сколько не собралось.
    #[must_use]
    pub fn totals(&self) -> (usize, usize, usize) {
        self.reports.iter().fold((0, 0, 0), |(sealed, skipped, failed), r| {
            (sealed + r.sealed, skipped + r.skipped, failed + r.failed)
        })
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.reports.len()
    }

    /// Снимок для персиста: только счётчики и (при согласии) отпечатки.
    #[must_use]
    pub fn snapshot(&self) -> Vec<DeliveryReport> {
        self.reports.clone()
    }

    /// Восстановить книгу из снимка.
    ///
    /// Согласие могло быть отозвано между запусками: имена, попавшие в снимок
    /// при включённой аналитике, обязаны исчезнуть при восстановлении без неё.
    /// Размер книги ограничивается здесь же — снимок старой версии или
    /// подправленный файл не должен раздувать память.
    pub fn restore(&mut self, mut reports: Vec<DeliveryReport>) {
        if reports.len() > REPORT_LIMIT {
            let excess = reports.len() - REPORT_LIMIT;
            reports.drain(0..excess);
        }
        if !self.detailed {
            for report in &mut reports {
                report.recipients.clear();
            }
        }
        // Дубликаты по id схлопываем: последний в снимке считается свежим.
        let mut restored: Vec<DeliveryReport> = Vec::with_capacity(reports.len());
        for report in reports {
            if let Some(index) = restored
                .iter()
                .position(|known| known.id == report.id)
            {
                restored[index] = report;
            } else {
                restored.push(report);
            }
        }
        self.reports = restored;
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.reports.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(post_id: &str, sealed: usize, skipped: usize) -> DeliveryReport {
        let mut recipients = Vec::new();
        for i in 0..sealed {
            recipients.push(RecipientStatus {
                fp: format!("sealed-{i}"),
                outcome: RecipientOutcome::Sealed,
            });
        }
        for i in 0..skipped {
            recipients.push(RecipientStatus {
                fp: format!("skipped-{i}"),
                outcome: RecipientOutcome::SkippedNoMaterial,
            });
        }
        DeliveryReport {
            id: post_id.to_string(),
            kind: DeliveryKind::Post,
            ts: 1,
            sealed,
            skipped,
            failed: 0,
            recipients,
        }
    }

    #[test]
    fn without_consent_only_counters_are_kept() {
        let mut book = DeliveryBook::new();
        book.record(report("p1", 2, 3));
        let saved = book.report("p1").unwrap();
        assert_eq!((saved.sealed, saved.skipped), (2, 3));
        assert!(saved.recipients.is_empty(), "имена без согласия не хранятся");
    }

    #[test]
    fn consent_keeps_recipients() {
        let mut book = DeliveryBook::new();
        book.set_detailed(true);
        book.record(report("p1", 1, 1));
        assert_eq!(book.report("p1").unwrap().recipients.len(), 2);
    }

    #[test]
    fn revoking_consent_wipes_collected_names() {
        let mut book = DeliveryBook::new();
        book.set_detailed(true);
        book.record(report("p1", 1, 1));
        book.set_detailed(false);
        assert!(
            book.report("p1").unwrap().recipients.is_empty(),
            "отзыв согласия обязан стереть уже собранное"
        );
        assert_eq!(book.report("p1").unwrap().sealed, 1, "счётчики остаются");
    }

    #[test]
    fn same_post_replaces_report() {
        let mut book = DeliveryBook::new();
        book.record(report("p1", 1, 0));
        book.record(report("p1", 0, 1));
        assert_eq!(book.len(), 1);
        assert_eq!(book.report("p1").unwrap().skipped, 1);
    }

    #[test]
    fn book_is_bounded() {
        let mut book = DeliveryBook::new();
        for i in 0..REPORT_LIMIT + 5 {
            book.record(report(&format!("p{i}"), 1, 0));
        }
        assert_eq!(book.len(), REPORT_LIMIT);
        assert!(book.report("p0").is_none(), "старые отчёты вытесняются");
    }

    #[test]
    fn percent_and_problems() {
        let healthy = report("p1", 9, 1);
        assert_eq!(healthy.delivered_percent(), Some(90));
        assert!(healthy.has_problems());
        let empty = DeliveryReport {
            id: "p2".into(),
            kind: DeliveryKind::Post,
            ts: 1,
            sealed: 0,
            skipped: 0,
            failed: 0,
            recipients: vec![],
        };
        assert_eq!(empty.delivered_percent(), None);
        assert!(!empty.has_problems());
    }

    #[test]
    fn restore_keeps_counters_and_names_with_consent() {
        let mut book = DeliveryBook::new();
        book.restore(vec![report("p1", 2, 1)]);
        assert_eq!(book.report("p1").unwrap().sealed, 2);
        assert!(
            book.report("p1").unwrap().recipients.is_empty(),
            "без согласия имена из снимка не принимаются"
        );

        let mut consented = DeliveryBook::new();
        consented.set_detailed(true);
        consented.restore(vec![report("p1", 2, 1)]);
        assert_eq!(consented.report("p1").unwrap().recipients.len(), 3);
    }

    #[test]
    fn restore_strips_names_when_consent_was_revoked() {
        // Снимок сделан при включённой аналитике, но запуск — уже без согласия.
        let mut book = DeliveryBook::new();
        book.set_detailed(false);
        book.restore(vec![report("p1", 1, 1)]);
        assert!(book.report("p1").unwrap().recipients.is_empty());
        assert_eq!(book.report("p1").unwrap().skipped, 1);
    }

    #[test]
    fn restore_is_bounded_and_deduped() {
        let mut book = DeliveryBook::new();
        let mut reports: Vec<DeliveryReport> = (0..REPORT_LIMIT + 5)
            .map(|i| report(&format!("p{i}"), 1, 0))
            .collect();
        reports.push(report("p1", 5, 0)); // повтор того же поста — свежий побеждает
        book.restore(reports);
        assert_eq!(book.len(), REPORT_LIMIT);
        assert!(book.report("p4").is_none(), "самые старые вытеснены");
        assert_eq!(
            book.report("p1").unwrap().sealed,
            5,
            "дубликат по id схлопнут в свежий отчёт"
        );
    }
}
