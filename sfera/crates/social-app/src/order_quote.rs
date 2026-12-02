//! Сверка счёта с каталогом продавца.
//!
//! Заявка несёт только SKU и количество: цену покупатель видел в присланной
//! карточке, а сумму продавец пишет в счёте сам. До этого модуля никто не
//! сверял одно с другим — за капучино за 299 ₽ можно было заплатить 5 000 ₽ и
//! узнать об этом из списания, а не из заказа. Здесь счёт проверяется тем же
//! каталогом, по которому собиралась заявка, и расхождение становится фактом:
//! записью в аудите и полями в DTO, а не тишиной.
//!
//! Пределы и честность:
//! - SKU, которого в каталоге нет, попадает в `unknown`, а не в сумму: ноль
//!   выглядел бы как «бесплатно» и занижал счёт;
//! - количество умножается с насыщением (каталог — чужие данные);
//! - «нет в наличии» не обнуляет цену: позиция видна и помечена, решает
//!   человек;
//! - нет карточки продавца — `None`, а не «всё совпало»: сверять нечем;
//! - счёт, совпавший с каталогом, аудит не пишет — молчание здесь норма.

use social_orders::OrderItem;

/// Сколько позиций участвует в сверке — столько же, сколько допускает заказ.
pub const MAX_QUOTE_LINES: usize = social_orders::MAX_ITEMS;

/// Строка сверки: что заказано и по какой цене это лежит в каталоге.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuoteLine {
    pub sku: String,
    pub title: String,
    pub quantity: u32,
    pub price_kopecks: u64,
    pub sum_kopecks: u64,
    pub in_stock: bool,
}

/// Счёт по каталогу продавца.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderQuote {
    /// Отпечаток продавца, чей каталог считал сумму.
    pub seller: String,
    /// Позиции, которые нашлись в каталоге.
    pub lines: Vec<QuoteLine>,
    /// SKU, которых в каталоге нет: посчитать их нечем.
    pub unknown: Vec<String>,
    /// SKU есть, но продавец пометил «нет в наличии».
    pub out_of_stock: Vec<String>,
    pub total_kopecks: u64,
    /// Все позиции нашлись в каталоге — сумме можно верить целиком.
    pub complete: bool,
}

/// Состав заказа разошёлся между заявкой и счётом.
///
/// Счёт несёт свои позиции, и продавец может выставить другой состав: заменил
/// товар, убрал позицию, добавил услугу. Сумма при этом может совпасть с
/// каталогом — и сверка по деньгам промолчит, хотя человек заказывал не это.
/// Поэтому состав сравнивается отдельно: факт замены виден, даже когда цифры
/// сходятся.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemsChange {
    /// Позиции, которые просил покупатель.
    pub requested: Vec<OrderItem>,
    /// Позиции, которые продавец выставил в счёте.
    pub invoiced: Vec<OrderItem>,
}

/// Расхождение выставленного счёта с каталогом.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvoiceCheck {
    pub quote: OrderQuote,
    /// Сумма счёта, если он уже выставлен.
    pub invoiced_kopecks: Option<u64>,
    /// Счёт совпал с каталогом и каталог покрыл все позиции.
    pub matches: bool,
    /// Счёт минус каталог: плюс — дороже каталога, минус — скидка.
    pub difference_kopecks: i64,
}

fn saturating_difference(invoiced: u64, catalog: u64) -> i64 {
    let diff = invoiced as i128 - catalog as i128;
    if diff > i64::MAX as i128 {
        i64::MAX
    } else if diff < i64::MIN as i128 {
        i64::MIN
    } else {
        diff as i64
    }
}

impl super::SferaApp {
    /// Сумма заказа по каталогу продавца.
    ///
    /// Каталог берётся у продавца (принятая карточка второй стороны) или у
    /// себя, если продажа личная и адресата в заявке нет.
    #[must_use]
    pub fn quote_order(&self, order_id: &str) -> Option<OrderQuote> {
        let (_, seller) = self.order_roles(order_id)?;
        let items: Vec<OrderItem> = self
            .orders
            .history(order_id)
            .first()
            .map(|event| event.event.items.clone())?;
        let own_fp = self.identity.author().fp.clone();
        let card = match seller.as_ref() {
            None => self.business_card.clone(),
            Some(fp) if fp.same(&own_fp) => self.business_card.clone(),
            Some(fp) => self.peer_cards.get(fp.as_str()).cloned(),
        }?;
        let seller_fp = card.card.author.fp.clone();

        let mut lines = Vec::new();
        let mut unknown = Vec::new();
        let mut out_of_stock = Vec::new();
        let mut total: u64 = 0;
        for item in items.iter().take(MAX_QUOTE_LINES) {
            let Some(entry) = card
                .card
                .catalog
                .iter()
                .find(|entry| entry.sku == item.sku)
            else {
                unknown.push(item.sku.clone());
                continue;
            };
            let sum = entry
                .price_kopecks
                .saturating_mul(u64::from(item.quantity));
            total = total.saturating_add(sum);
            if !entry.in_stock {
                out_of_stock.push(item.sku.clone());
            }
            lines.push(QuoteLine {
                sku: entry.sku.clone(),
                title: entry.title.clone(),
                quantity: item.quantity,
                price_kopecks: entry.price_kopecks,
                sum_kopecks: sum,
                in_stock: entry.in_stock,
            });
        }
        let seller = match seller {
            Some(fp) => fp.as_str().to_string(),
            None => seller_fp.as_str().to_string(),
        };
        Some(OrderQuote {
            seller,
            lines,
            complete: unknown.is_empty(),
            unknown,
            out_of_stock,
            total_kopecks: total,
        })
    }

    /// Что показывает счёт против каталога.
    ///
    /// `None` — сверять нечем (нет заявки или нет карточки продавца). Это не
    /// то же самое, что «совпало»: пустой ответ нельзя показывать зелёным.
    #[must_use]
    pub fn invoice_check(&self, order_id: &str) -> Option<InvoiceCheck> {
        let quote = self.quote_order(order_id)?;
        let invoiced = self
            .orders
            .history(order_id)
            .iter()
            .rev()
            .find_map(|event| event.event.amount_kopecks);
        let matches = invoiced.is_some_and(|amount| quote.complete && amount == quote.total_kopecks);
        let difference_kopecks = invoiced
            .map_or(0, |amount| saturating_difference(amount, quote.total_kopecks));
        Some(InvoiceCheck {
            quote,
            invoiced_kopecks: invoiced,
            matches,
            difference_kopecks,
        })
    }

    /// Разошёлся ли состав: заявка против счёта.
    ///
    /// `None` — сравнивать нечего: счёта ещё нет или он без позиций (тогда
    /// продавец состав не подтверждал, и «изменил» было бы выдумкой).
    #[must_use]
    pub fn invoice_items_change(&self, order_id: &str) -> Option<ItemsChange> {
        let history = self.orders.history(order_id);
        let requested = history
            .iter()
            .find(|event| event.event.status == social_orders::OrderStatus::Requested)
            .map(|event| event.event.items.clone())
            .unwrap_or_default();
        let invoiced = history
            .iter()
            .rev()
            .find(|event| event.event.status == social_orders::OrderStatus::Invoiced)
            .map(|event| event.event.items.clone())?;
        if invoiced.is_empty() {
            return None;
        }
        let normalize = |items: &[OrderItem]| {
            let mut sorted: Vec<(String, u32)> = items
                .iter()
                .map(|item| (item.sku.clone(), item.quantity))
                .collect();
            sorted.sort();
            sorted
        };
        if normalize(&requested) == normalize(&invoiced) {
            return None;
        }
        Some(ItemsChange {
            requested,
            invoiced,
        })
    }

    /// Записать в аудит замену состава заказа счётом.
    pub(crate) fn note_invoice_items_changed(&mut self, order_id: &str, ts: u64) {
        let Some(change) = self.invoice_items_change(order_id) else {
            return;
        };
        let describe = |items: &[OrderItem]| {
            items
                .iter()
                .map(|item| format!("{}x{}", item.sku, item.quantity))
                .collect::<Vec<_>>()
                .join(",")
        };
        let subject = order_id.to_string();
        let detail = format!(
            "requested={} invoiced={}",
            describe(&change.requested),
            describe(&change.invoiced)
        );
        if self.audit.iter().any(|entry| {
            entry.entry.action == "order.invoice.items_changed"
                && entry.entry.subject == subject
                && entry.entry.note.as_deref() == Some(detail.as_str())
        }) {
            return;
        }
        self.log_action("order.invoice.items_changed", subject, ts, Some(detail));
    }

    /// Записать расхождение счёта с каталогом в аудит.
    ///
    /// Совпавший счёт и отсутствие каталога молчат: первое — норма, второе —
    /// «сверять нечем», а не «продавец честный». Повтор одного и того же
    /// расхождения не плодит записей: аудит читает человек, а не счётчик.
    pub(crate) fn note_invoice_against_catalog(&mut self, order_id: &str, ts: u64) {
        let Some(check) = self.invoice_check(order_id) else {
            return;
        };
        if check.matches {
            return;
        }
        let Some(invoiced) = check.invoiced_kopecks else {
            return;
        };
        let subject = order_id.to_string();
        let detail = format!(
            "invoiced={invoiced} catalog={} unknown={} out_of_stock={}",
            check.quote.total_kopecks,
            check.quote.unknown.len(),
            check.quote.out_of_stock.len()
        );
        if self
            .audit
            .iter()
            .any(|entry| entry.entry.action == "order.invoice.mismatch" && entry.entry.subject == subject && entry.entry.note.as_deref() == Some(detail.as_str()))
        {
            return;
        }
        self.log_action("order.invoice.mismatch", subject, ts, Some(detail));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn difference_saturates_instead_of_wrapping() {
        assert_eq!(saturating_difference(29_900, 29_900), 0);
        assert_eq!(saturating_difference(35_000, 29_900), 5_100);
        assert_eq!(saturating_difference(1, 100_000), -99_999);
        assert_eq!(saturating_difference(u64::MAX, 0), i64::MAX);
    }
}
