//! Частичные возвраты: деньги возвращают не только целиком.
//!
//! Раньше квитанция возврата обязана была совпасть с оплатой ровно, а сам
//! возврат закрывал заказ отменой. Это оставляло продавца без честного пути:
//! за испорченный латте он хотел вернуть его цену, но провайдер подписывает
//! фактически возвращённую сумму — и любая попытка сделать правильно
//! отвергалась. Приходилось либо возвращать весь заказ, либо не возвращать
//! ничего и врать в аудите.
//!
//! Здесь возврат меряется остатком: сумма квитанции не больше того, что ещё не
//! возвращено. Сумма всех возвратов не превышает оплату — это проверяется и на
//! своей стороне, и на приёме чужой квитанции, иначе «частичные» возвраты
//! складывались бы в переплату.
//!
//! Полный возврат по-прежнему закрывает заказ отменой (`refund_order`):
//! частичный возврат статус не двигает — заказ остаётся оплаченным, и это
//! правда: деньги вернулись частично, сделка в остальной части жива.

/// Сколько заплатили, сколько вернули и сколько ещё можно вернуть.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RefundSummary {
    /// Оплата по заказу (последнее событие оплаты).
    pub paid_kopecks: Option<u64>,
    /// Сумма всех принятых возвратов по заказу.
    pub refunded_kopecks: u64,
    /// Остаток, который ещё можно вернуть. `None` — оплаты нет, считать не от чего.
    pub refundable_kopecks: Option<u64>,
    /// Вернули всё: дальнейшие возвраты запрещены.
    pub complete: bool,
}

impl super::SferaApp {
    /// Сумма всех возвратов по заказу.
    #[must_use]
    pub fn refunded_kopecks(&self, order_id: &str) -> u64 {
        self.refunds
            .iter()
            .filter(|refund| refund.receipt.order_id == order_id)
            .fold(0u64, |sum, refund| {
                sum.saturating_add(refund.receipt.amount_kopecks)
            })
    }

    /// Сводка возвратов: оплата, возвращено, остаток.
    #[must_use]
    pub fn refund_summary(&self, order_id: &str) -> RefundSummary {
        let paid_kopecks = self.order_amounts(order_id).paid_kopecks;
        let refunded_kopecks = self.refunded_kopecks(order_id);
        let refundable_kopecks = paid_kopecks.map(|paid| paid.saturating_sub(refunded_kopecks));
        RefundSummary {
            paid_kopecks,
            refunded_kopecks,
            refundable_kopecks,
            complete: matches!(refundable_kopecks, Some(0)),
        }
    }

    /// Позиция доступа к каналу в заказе — независимо от статуса.
    ///
    /// `channel_purchase` после возврата отвечает «нет» (заказ закрыт или
    /// деньги вернули), но отзыву доступа нужно знать, о каком канале речь.
    /// Поэтому здесь читается состав заказа, а не факт покупки.
    #[must_use]
    pub fn channel_sku_in_order(&self, order_id: &str) -> Option<(String, u16)> {
        self.orders
            .history(order_id)
            .iter()
            .flat_map(|event| event.event.items.iter())
            .find_map(|item| crate::parse_channel_sku(&item.sku))
    }

    /// Записать в аудит отзыв доступа, случившийся из-за возврата денег.
    ///
    /// Отзыв делает слой, который хранит книгу каналов (книга живёт снаружи
    /// ядра заказов), но факт должен остаться в аудите заказа: иначе доступ
    /// пропадает «сам», и человек не понимает, почему.
    pub fn note_channel_access_revoked(
        &mut self,
        order_id: &str,
        channel_id: &str,
        subject: &str,
        ts: u64,
    ) {
        self.note_channel_membership(
            "channel.access.revoked",
            order_id,
            channel_id,
            subject,
            ts,
        );
    }

    /// Записать в аудит изменение состава канала.
    ///
    /// Ручное добавление и удаление подписчика — такое же действие, как отзыв
    /// по возврату, и должно быть видно в аудите: иначе состав меняется «сам»,
    /// а спросить некого. `subject` — контекст (заказ или сам канал), в
    /// пояснении остаются канал и человек.
    pub fn note_channel_membership(
        &mut self,
        action: &'static str,
        subject: &str,
        channel_id: &str,
        member: &str,
        ts: u64,
    ) {
        self.log_action(
            action,
            subject.to_string(),
            ts,
            Some(format!("channel={channel_id} subject={member}")),
        );
    }

    /// Можно ли по этому заказу вернуть часть денег.
    ///
    /// Заказ с позицией доступа к каналу — покупка целого права: половина права
    /// не существует, и частичный возврат оставил бы доступ при возвращённых
    /// деньгах. Экран спрашивает это у ядра, а не разбирает SKU сам.
    #[must_use]
    pub fn allows_partial_refund(&self, order_id: &str) -> bool {
        !self
            .orders
            .history(order_id)
            .iter()
            .flat_map(|event| event.event.items.iter())
            .any(|item| crate::parse_channel_sku(&item.sku).is_some())
    }

    /// Вернуть часть денег, не закрывая заказ.
    ///
    /// Требования те же, что у полного возврата: право отмены, доверенный
    /// провайдер и квитанция с его подписью. Отличие одно: сумма не обязана
    /// равняться оплате — она не должна превышать остаток. Возврат больше
    /// остатка отклоняется, а не «округляется» до него: подписанная квитанция
    /// с другой суммой означала бы, что провайдер вернул не то, что записано.
    pub fn partial_refund_order(
        &mut self,
        order_id: String,
        refund: social_receipt::SignedRefundReceipt,
        ts: u64,
    ) -> Result<u64, crate::AppError> {
        self.require_order_right(social_staff::StaffAction::Cancel)?;
        self.require_status_seller(&order_id, "refund")?;
        // Доступ к каналу — целое право на срок: половины права не существует.
        // Частичный возврат по такой покупке оставил бы заказ оплаченным, и
        // человек получил бы доступ, вернув часть денег. Поэтому по покупке
        // доступа возможен только полный возврат (`refund_order`), который
        // закрывает заказ, — или никакого.
        if !self.allows_partial_refund(&order_id) {
            return Err(crate::AppError::Canonical(
                "channel access is a whole right: partial refund is not possible, refund in full (refund_order) or not at all".into(),
            ));
        }
        let Some(trusted) = self.payment_provider.clone() else {
            return Err(crate::AppError::Canonical(
                "refund requires a trusted payment provider".into(),
            ));
        };
        let (paid, seller) = self.paid_facts(&order_id).ok_or_else(|| {
            crate::AppError::Canonical("order has no payment to refund".into())
        })?;
        let left = paid.saturating_sub(self.refunded_kopecks(&order_id));
        refund
            .verify_for_partial(&trusted, &order_id, &seller, left)
            .map_err(|e| crate::AppError::Canonical(format!("refund receipt: {e}")))?;
        let amount = refund.receipt.amount_kopecks;
        self.store_refund(refund);
        let left_after = paid.saturating_sub(self.refunded_kopecks(&order_id));
        self.log_action(
            "order.refund.partial",
            order_id,
            ts,
            Some(format!("amount={amount} left={left_after}")),
        );
        Ok(left_after)
    }
}

#[cfg(test)]
mod tests {
    use super::RefundSummary;

    #[test]
    fn summary_without_payment_has_no_remainder() {
        let empty = RefundSummary::default();
        assert_eq!(empty.refundable_kopecks, None);
        assert!(!empty.complete, "нет оплаты — нечего считать «возвращено всё»");
    }

    #[test]
    fn summary_reports_remainder() {
        let partial = RefundSummary {
            paid_kopecks: Some(29_900),
            refunded_kopecks: 10_000,
            refundable_kopecks: Some(19_900),
            complete: false,
        };
        assert_eq!(partial.refundable_kopecks, Some(19_900));
        assert!(!partial.complete);
        let full = RefundSummary {
            paid_kopecks: Some(29_900),
            refunded_kopecks: 29_900,
            refundable_kopecks: Some(0),
            complete: true,
        };
        assert!(full.complete);
    }
}
