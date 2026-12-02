//! Сколько просили и сколько заплатили — две разные суммы.
//!
//! В заказе сумма живёт в двух событиях: счёт несёт `amount_kopecks` («сколько
//! просят»), оплата — свою сумму («сколько заплатили»). Пока их читали одним
//! `find_map`, оплата затирала счёт: продавец видел «оплачено 1 ₽» и терял
//! сумму, которую сам же выставил. Здесь обе суммы разведены, разница считается
//! явно, а недоплата становится фактом в аудите (`order.payment.mismatch`), а не
//! тишиной.
//!
//! Недоплата не запрещается: наличными могли дать меньше, часть могла уйти
//! бонусами, возврат — отдельное действие. Задача ядра — не дать этому пройти
//! незамеченным, а не решать за человека.

/// Суммы заказа: счёт и оплата по отдельности.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OrderAmounts {
    /// Сколько просили (последний выставленный счёт).
    pub invoice_kopecks: Option<u64>,
    /// Сколько заплатили (последнее событие оплаты).
    pub paid_kopecks: Option<u64>,
    /// Оплата минус счёт: плюс — переплата, минус — недоплата.
    pub difference_kopecks: Option<i64>,
    /// Заплатили меньше, чем просили.
    pub short: bool,
}

fn saturating_difference(paid: u64, invoiced: u64) -> i64 {
    let diff = paid as i128 - invoiced as i128;
    if diff > i64::MAX as i128 {
        i64::MAX
    } else if diff < i64::MIN as i128 {
        i64::MIN
    } else {
        diff as i64
    }
}

impl super::SferaApp {
    /// Счёт и оплата по отдельности.
    ///
    /// Берутся свои события: «сколько просят» — из последнего счёта, «сколько
    /// заплатили» — из последней оплаты. Смешивать их нельзя, иначе одна сумма
    /// молча съедает другую.
    #[must_use]
    pub fn order_amounts(&self, order_id: &str) -> OrderAmounts {
        let history = self.orders.history(order_id);
        let invoice_kopecks = history
            .iter()
            .rev()
            .find(|event| event.event.status == social_orders::OrderStatus::Invoiced)
            .and_then(|event| event.event.amount_kopecks);
        let paid_kopecks = history
            .iter()
            .rev()
            .find(|event| event.event.status == social_orders::OrderStatus::Paid)
            .and_then(|event| event.event.amount_kopecks);
        let difference_kopecks = match (invoice_kopecks, paid_kopecks) {
            (Some(invoiced), Some(paid)) => Some(saturating_difference(paid, invoiced)),
            _ => None,
        };
        let short = matches!(difference_kopecks, Some(diff) if diff < 0);
        OrderAmounts {
            invoice_kopecks,
            paid_kopecks,
            difference_kopecks,
            short,
        }
    }

    /// Записать недоплату в аудит, если она есть.
    ///
    /// Совпавшая оплата и оплата без счёта молчат: первое — норма, второе —
    /// сверять не с чем (наличные без счёта). Повтор того же расхождения не
    /// плодит записей: аудит читает человек.
    pub(crate) fn note_payment_against_invoice(&mut self, order_id: &str, ts: u64) {
        let amounts = self.order_amounts(order_id);
        if !amounts.short {
            return;
        }
        let (Some(invoiced), Some(paid)) = (amounts.invoice_kopecks, amounts.paid_kopecks) else {
            return;
        };
        let subject = order_id.to_string();
        let detail = format!("paid={paid} invoiced={invoiced}");
        if self.audit.iter().any(|entry| {
            entry.entry.action == "order.payment.mismatch"
                && entry.entry.subject == subject
                && entry.entry.note.as_deref() == Some(detail.as_str())
        }) {
            return;
        }
        self.log_action("order.payment.mismatch", subject, ts, Some(detail));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn difference_is_signed_and_saturating() {
        assert_eq!(saturating_difference(29_900, 29_900), 0);
        assert_eq!(saturating_difference(1, 29_900), -29_899);
        assert_eq!(saturating_difference(30_000, 29_900), 100);
        assert_eq!(saturating_difference(0, u64::MAX), i64::MIN);
    }
}
