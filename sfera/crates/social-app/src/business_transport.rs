//! Транспорт подписанной коммерческой карточки (ADR-006 §9).
//!
//! Карточка живёт у продавца, каталог нужен покупателю. Без этого модуля
//! покупатель вводил SKU вручную и мог ошибиться: карточка оставалась лишь
//! локальным файлом для экспорта витрины. Здесь та же адресная доставка, что
//! у заказов: `social_bridge::seal_for_contacts` → outbox → приём в inbox.
//!
//! Доверие не изобретается заново: форма конверта и подпись проверяются в
//! `social_business`, корень только решает, куда положить проверенную
//! карточку и что записать в отчёт о доставке.

use crate::{
    AppError, DeliveryKind, DeliveryReport, Fingerprint, RecipientOutcome, RecipientStatus,
    SferaApp,
};

/// Сколько чужих карточек держим. Каталог приходит по почте от контактов:
/// без потолка один собеседник может заполнить память устройства.
pub const MAX_PEER_CARDS: usize = 200;

/// Итог приёма карточки второй стороны.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusinessCardOutcome {
    Inserted,
    Updated,
    Duplicate,
}

impl BusinessCardOutcome {
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Inserted => "inserted",
            Self::Updated => "updated",
            Self::Duplicate => "duplicate",
        }
    }
}

impl SferaApp {
    /// Отправить свою подписанную карточку одному контакту и записать отчёт.
    ///
    /// Ключ очереди включает идентификатор карточки: повторная отправка той
    /// же версии не плодит письма, а отредактированный каталог уходит как
    /// новый конверт.
    pub fn deliver_business_card(
        &mut self,
        peer_fp: &Fingerprint,
        now: u64,
    ) -> Result<DeliveryReport, AppError> {
        let card = self
            .business_card
            .clone()
            .ok_or_else(|| AppError::Canonical("no business card to deliver".into()))?;
        let peer = self
            .peers
            .iter()
            .find(|link| link.fp.same(peer_fp))
            .cloned()
            .ok_or_else(|| AppError::Canonical("business card recipient is not linked".into()))?;
        let sender = self.encryption.as_ref().ok_or_else(|| {
            social_discussion::DiscussionError::DeliveryUnavailable(
                "sender encryption identity is unavailable".into(),
            )
        })?;
        let payload = social_business::BusinessCardEnvelope::new(card.clone())
            .to_json()
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        let batch = social_bridge::seal_for_contacts(&payload, sender, std::slice::from_ref(&peer));

        let mut sealed = 0usize;
        let mut recipients = Vec::new();
        for item in batch.sealed {
            let wire = serde_json::to_string(&item.envelope)
                .map_err(|e| AppError::Canonical(e.to_string()))?;
            if !item.address.trim().is_empty() {
                self.outbox.enqueue_envelope(
                    format!("card:{}:{}", peer_fp.as_str(), card.card.card_id()),
                    item.address,
                    wire,
                    false,
                    now,
                )?;
            }
            sealed += 1;
            recipients.push(RecipientStatus {
                fp: item.to.as_str().to_string(),
                outcome: RecipientOutcome::Sealed,
            });
        }
        for fp in &batch.skipped {
            recipients.push(RecipientStatus {
                fp: fp.as_str().to_string(),
                outcome: RecipientOutcome::SkippedNoMaterial,
            });
        }
        let report = DeliveryReport {
            id: format!("card:{}", peer_fp.as_str()),
            kind: DeliveryKind::BusinessCard,
            ts: now,
            sealed,
            skipped: batch.skipped.len(),
            failed: 0,
            recipients,
        };
        self.record_delivery(report.clone());
        Ok(report)
    }

    /// Разослать свою карточку всем связанным контактам и записать отчёт.
    ///
    /// Продавец меняет цены — и обязан донести это до всей книги контактов, а
    /// не до тех, кого вспомнил. Обход по одному молчит о тех, кому материал не
    /// ушёл (нет адреса, нет ключей), поэтому здесь возвращается тот же отчёт,
    /// что у постов: поставлено/пропущено, с именами при явном согласии.
    ///
    /// Ключ очереди — пара «адресат + версия карточки»: повторная рассылка той
    /// же версии не плодит писем, а изменённый каталог уходит как новый конверт.
    pub fn deliver_business_card_to_contacts(
        &mut self,
        now: u64,
    ) -> Result<DeliveryReport, AppError> {
        let card = self
            .business_card
            .clone()
            .ok_or_else(|| AppError::Canonical("no business card to deliver".into()))?;
        let recipients = self.peers.clone();
        if recipients.is_empty() {
            return Err(AppError::Canonical(
                "no linked contacts to deliver the business card to".into(),
            ));
        }
        let sender = self.encryption.as_ref().ok_or_else(|| {
            social_discussion::DiscussionError::DeliveryUnavailable(
                "sender encryption identity is unavailable".into(),
            )
        })?;
        let payload = social_business::BusinessCardEnvelope::new(card.clone())
            .to_json()
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        let batch = social_bridge::seal_for_contacts(&payload, sender, &recipients);

        let mut sealed = 0usize;
        let mut recipients_out = Vec::new();
        for item in batch.sealed {
            let wire = serde_json::to_string(&item.envelope)
                .map_err(|e| AppError::Canonical(e.to_string()))?;
            if !item.address.trim().is_empty() {
                self.outbox.enqueue_envelope(
                    format!("card:{}:{}", item.to.as_str(), card.card.card_id()),
                    item.address,
                    wire,
                    false,
                    now,
                )?;
            }
            sealed += 1;
            recipients_out.push(RecipientStatus {
                fp: item.to.as_str().to_string(),
                outcome: RecipientOutcome::Sealed,
            });
        }
        for fp in &batch.skipped {
            recipients_out.push(RecipientStatus {
                fp: fp.as_str().to_string(),
                outcome: RecipientOutcome::SkippedNoMaterial,
            });
        }
        let report = DeliveryReport {
            id: format!("card:{}", card.card.card_id()),
            kind: DeliveryKind::BusinessCard,
            ts: now,
            sealed,
            skipped: batch.skipped.len(),
            failed: 0,
            recipients: recipients_out,
        };
        self.record_delivery(report.clone());
        Ok(report)
    }

    /// Принять проверенную карточку: подпись, форма и «новее побеждает».
    ///
    /// Книга индексируется по отпечатку АВТОРА карточки, а не по отправителю
    /// письма: покупатель ищет каталог продавца, а не «того, кто прислал».
    /// Более старый каталог не откатывает уже принятый, иначе задержавшееся
    /// письмо молча вернёт старые цены.
    pub fn receive_business_card(
        &mut self,
        card: social_business::SignedBusinessCard,
    ) -> Result<BusinessCardOutcome, AppError> {
        card.verify()
            .map_err(|e| AppError::Canonical(format!("business card: {e}")))?;
        let fp = card.card.author.fp.as_str().to_string();
        let incoming_id = card.card.card_id();
        if let Some(known) = self.peer_cards.get(&fp) {
            if known.card.card_id() == incoming_id || known.card.ts >= card.card.ts {
                return Ok(BusinessCardOutcome::Duplicate);
            }
        }
        let existed = self.peer_cards.insert(fp, card).is_some();
        self.trim_peer_cards();
        Ok(if existed {
            BusinessCardOutcome::Updated
        } else {
            BusinessCardOutcome::Inserted
        })
    }

    fn trim_peer_cards(&mut self) {
        while self.peer_cards.len() > MAX_PEER_CARDS {
            let oldest = self
                .peer_cards
                .iter()
                .min_by_key(|(_, card)| card.card.ts)
                .map(|(fp, _)| fp.clone());
            match oldest {
                Some(fp) => {
                    self.peer_cards.remove(&fp);
                }
                None => break,
            }
        }
    }

    /// Каталог конкретного продавца, если его карточка уже принята.
    #[must_use]
    pub fn peer_business_card(
        &self,
        fp: &Fingerprint,
    ) -> Option<&social_business::SignedBusinessCard> {
        self.peer_cards.get(fp.as_str())
    }

    /// Снимок чужих карточек для персиста.
    #[must_use]
    pub fn peer_cards_snapshot(&self) -> Vec<social_business::SignedBusinessCard> {
        self.peer_cards.values().cloned().collect()
    }

    /// Восстановить книгу после рестарта: каждая карточка проверяется заново,
    /// битый снимок не превращается в доверенный каталог.
    pub fn restore_peer_cards(
        &mut self,
        cards: Vec<social_business::SignedBusinessCard>,
    ) -> Result<(), AppError> {
        for card in cards {
            self.receive_business_card(card)?;
        }
        Ok(())
    }
}
