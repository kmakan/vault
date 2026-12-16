// Офлайн-перевод сообщения — адаптер к Rust-ядру (логики в JS нет).
// Определение языка и перевод по локальному глоссарию считаются в
// vault_client::vault::translate; текст никуда не отправляется.
import { invoke } from '@tauri-apps/api/core';

export async function detectLanguage(text) {
  return invoke('vault_translate_detect', { text: String(text ?? '') });
}

// glossary: [{ from: 'Привет', to: 'Hello' }, ...] — локальный словарь.
export async function translateText(text, glossary = []) {
  return invoke('vault_translate_text', {
    text: String(text ?? ''),
    glossaryJson: JSON.stringify(glossary),
  });
}

// Локальный глоссарий ~/.vault/translate_glossary.json (или [] если нет файла).
export async function loadGlossary() {
  return invoke('vault_translate_glossary_load');
}
