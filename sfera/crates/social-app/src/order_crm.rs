//! Шаблоны автоответа — правило, а не текст в UI.
//!
//! Автоответ живёт в подписанном событии `Accepted`, поэтому клиент видит его
//! как утверждение продавца. Значит решать, какой текст подставить, должен
//! один детерминированный порядок, иначе «автоответ включён» означает разное
//! на двух устройствах одного продавца.

use serde::{Deserialize, Serialize};

/// Шаблон автоответа для метки. `label = None` — для заказов без меток.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoReplyRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub text: String,
}

impl AutoReplyRule {
    fn usable(&self) -> bool {
        !self.text.trim().is_empty()
    }
}

/// Книга шаблонов автоответа.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OrderCrm {
    #[serde(default)]
    rules: Vec<AutoReplyRule>,
}

impl OrderCrm {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Поставить шаблон. Пустой текст — это не шаблон, а удаление: иначе
    /// «автоответ настроен» показывал бы клиенту пустое сообщение.
    pub fn set(&mut self, label: Option<String>, text: impl Into<String>) {
        let text = text.into();
        let label = label.map(|name| name.trim().to_string()).filter(|name| !name.is_empty());
        self.rules.retain(|rule| rule.label != label);
        if !text.trim().is_empty() {
            self.rules.push(AutoReplyRule { label, text });
        }
    }

    pub fn clear(&mut self) {
        self.rules.clear();
    }

    #[must_use]
    pub fn rules(&self) -> &[AutoReplyRule] {
        &self.rules
    }

    /// Какой текст ставить в событие `Accepted`.
    ///
    /// Порядок жёсткий и его надо объяснять человеку в UI:
    /// 1. текст, который менеджер ввёл сам, — всегда побеждает;
    /// 2. шаблон точной метки — в порядке меток ЭТОГО заказа (человек выбрал
    ///    метки, они и задают приоритет), а не в порядке настройки;
    /// 3. шаблон «без меток» — запасной, если точного не нашлось;
    /// 4. иначе автоответа нет, и это нормально.
    #[must_use]
    pub fn resolve(&self, labels: &[String], explicit: Option<String>) -> Option<String> {
        if let Some(text) = explicit.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            return Some(text.to_string());
        }
        for label in labels {
            if let Some(rule) = self
                .rules
                .iter()
                .find(|rule| rule.usable() && rule.label.as_deref() == Some(label.as_str()))
            {
                return Some(rule.text.trim().to_string());
            }
        }
        self.rules
            .iter()
            .find(|rule| rule.usable() && rule.label.is_none())
            .map(|rule| rule.text.trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crm_rules(rules: &[(Option<&str>, &str)]) -> OrderCrm {
        let mut crm = OrderCrm::new();
        for (label, text) in rules {
            crm.set(label.map(str::to_string), *text);
        }
        crm
    }

    #[test]
    fn explicit_text_beats_template() {
        let crm = crm_rules(&[(None, "заказ принят")]);
        assert_eq!(
            crm.resolve(&[], Some("сам напишу".into())),
            Some("сам напишу".to_string())
        );
    }

    #[test]
    fn exact_label_beats_default_rule() {
        let crm = crm_rules(&[(None, "принят"), (Some("торт"), "торт в работе")]);
        assert_eq!(
            crm.resolve(&["торт".to_string()], None),
            Some("торт в работе".to_string())
        );
        assert_eq!(
            crm.resolve(&["букет".to_string()], None),
            Some("принят".to_string())
        );
    }

    #[test]
    fn label_order_of_the_order_decides() {
        // Оба шаблона существуют; метки заказа задают приоритет, а не порядок
        // настройки — иначе два устройства продавца подставили бы разное.
        let crm = crm_rules(&[(Some("срочно"), "срочный"), (Some("торт"), "торт")]);
        assert_eq!(
            crm.resolve(&["торт".to_string(), "срочно".to_string()], None),
            Some("торт".to_string())
        );
        assert_eq!(
            crm.resolve(&["срочно".to_string(), "торт".to_string()], None),
            Some("срочный".to_string())
        );
    }

    #[test]
    fn blank_text_is_not_a_template() {
        let blank = crm_rules(&[(Some("торт"), "   ")]);
        assert!(blank.rules().is_empty(), "пустой шаблон не хранится");
        assert_eq!(blank.resolve(&["торт".to_string()], None), None);
        // Пустой явный текст не блокирует шаблон: человек просто ничего не ввёл.
        let crm = crm_rules(&[(None, "принят")]);
        assert_eq!(crm.resolve(&[], Some("  ".into())), Some("принят".into()));
    }

    #[test]
    fn setting_again_replaces_instead_of_duplicating() {
        let mut crm = crm_rules(&[(Some("торт"), "старый")]);
        crm.set(Some("торт".into()), "новый");
        assert_eq!(crm.rules().len(), 1);
        assert_eq!(
            crm.resolve(&["торт".to_string()], None),
            Some("новый".to_string())
        );
        crm.set(Some("торт".into()), "");
        assert!(crm.rules().is_empty(), "пустой текст удаляет шаблон");
    }
}
