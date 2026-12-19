//! Офлайн-перевод: определение языка по письменности и словарный перевод.
//!
//! Принцип распределённой модели: текст НЕ уходит на сервер — перевод идёт
//! локально на устройстве. Здесь — языковая основа: определение языка
//! (ru/en/zh/… по письменности) и перевод по локальному глоссарию
//! (словарь пар «фраза → фраза»); подключение локальной модели-переводчика —
//! отдельный шаг, интерфейс (`translate_with`) остаётся тем же.

/// Язык текста (упрощённо, по письменности).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Ru,
    En,
    Zh,
    Other,
}

/// Определить язык по доле письменности: кириллица → Ru, хань → Zh,
/// латиница → En; пустой/смешанный непонятный — Other.
pub fn detect(text: &str) -> Lang {
    let mut cyr = 0usize;
    let mut lat = 0usize;
    let mut han = 0usize;
    for ch in text.chars() {
        if ch.is_alphabetic() {
            if ('\u{0400}'..='\u{04FF}').contains(&ch) {
                cyr += 1;
            } else if ch.is_ascii_alphabetic() {
                lat += 1;
            } else if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
                han += 1;
            }
        }
    }
    let total = cyr + lat + han;
    if total == 0 {
        return Lang::Other;
    }
    let (best, count) = [(Lang::Ru, cyr), (Lang::En, lat), (Lang::Zh, han)]
        .into_iter()
        .max_by_key(|(_, c)| *c)
        .unwrap();
    // Явное большинство (≥60%) — иначе смешанный текст считаем Other.
    if count * 5 >= total * 3 {
        best
    } else {
        Lang::Other
    }
}

/// Локальный глоссарий: пары «оригинал → перевод» без учёта регистра для
/// латиницы/кириллицы (ключи сравниваются в нижнем регистре).
#[derive(Clone, Debug, Default)]
pub struct Glossary {
    pairs: Vec<(String, String)>,
}

impl Glossary {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, from: &str, to: &str) {
        let f = from.trim();
        if f.is_empty() {
            return;
        }
        self.pairs.push((f.to_string(), to.to_string()));
    }

    /// Перевод по глоссарию: самое длинное совпадение фразы (без учёта регистра
    /// для кириллицы/латиницы), несколько проходов подряд для фраз из слов.
    pub fn translate(&self, text: &str) -> String {
        let mut current = text.to_string();
        for _ in 0..8 {
            let lower = current.to_lowercase();
            let mut best: Option<(usize, usize, &str)> = None; // (start, len, to)
            for (from, to) in &self.pairs {
                let needle = from.to_lowercase();
                if let Some(pos) = lower.find(&needle) {
                    if best.map(|(_, len, _)| needle.len() > len).unwrap_or(true) {
                        best = Some((pos, needle.len(), to.as_str()));
                    }
                }
            }
            match best {
                Some((pos, len, to)) => {
                    // Замена по байтовым границам, найденным через lower-строку:
                    // для ASCII/кириллицы регистр не меняет длину байтов.
                    let mut next = String::new();
                    next.push_str(&current[..pos]);
                    next.push_str(to);
                    next.push_str(&current[pos + len..]);
                    if next == current {
                        break;
                    }
                    current = next;
                }
                None => break,
            }
        }
        current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_languages_by_script() {
        assert_eq!(detect("Привет, как дела?"), Lang::Ru);
        assert_eq!(detect("Hello, how are you?"), Lang::En);
        assert_eq!(detect("\u{4f60}\u{597d}\u{4e16}\u{754c}"), Lang::Zh);
        assert_eq!(detect("12345 !!!"), Lang::Other);
        // Смесь с явным перевесом — по большинству.
        assert_eq!(detect("Привет hello world"), Lang::En);
        // Ровная смесь без большинства — Other.
        assert_eq!(detect("Привет hello"), Lang::Other);
    }

    #[test]
    fn glossary_translates_phrases_case_insensitively() {
        let mut g = Glossary::new();
        g.add("Привет", "Hello");
        g.add("как дела", "how are you");
        assert_eq!(g.translate("Привет, как дела?"), "Hello, how are you?");
        assert_eq!(g.translate("ПРИВЕТ"), "Hello");
        // Неизвестный текст остаётся как есть.
        assert_eq!(g.translate("без словаря"), "без словаря");
        // Пустой глоссарий ничего не меняет.
        assert_eq!(Glossary::new().translate("текст"), "текст");
    }

    #[test]
    fn longest_phrase_wins_and_empty_entries_ignored() {
        let mut g = Glossary::new();
        g.add("доброе утро", "good morning");
        g.add("утро", "morning");
        g.add("   ", "пусто");
        assert_eq!(g.translate("Доброе утро, друг"), "good morning, друг");
        assert_eq!(g.translate("утро"), "morning");
    }
}
