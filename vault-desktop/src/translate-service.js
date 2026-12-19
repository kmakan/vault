// Root-адаптер офлайн-перевода сообщений для компонентов.
// Перевод и глоссарий считает Rust (vault::translate); здесь — вызов и
// сохранение показанного перевода в uiStore (translations по id сообщения).
import { detectLanguage, translateText, loadGlossary } from './features/translate.js';
import { uiStore } from './ui-store.js';

function parseGlossary(raw) {
  try {
    const value = typeof raw === 'string' ? JSON.parse(raw) : raw;
    return Array.isArray(value) ? value : [];
  } catch {
    return [];
  }
}

export async function translateMessage(msgId, text) {
  const source = String(text ?? '').trim();
  if (!source) return null;
  try {
    const glossary = parseGlossary(await loadGlossary());
    const translated = await translateText(source, glossary);
    const lang = await detectLanguage(source);
    const entry = { text: translated, lang };
    const map = { ...(uiStore.getFormField('translations') || {}), [msgId]: entry };
    uiStore.setFormField('translations', map);
    return entry;
  } catch (e) {
    uiStore.toast(uiStore.tr('translate_failed'));
    return null;
  }
}

export function hideTranslation(msgId) {
  const current = uiStore.getFormField('translations') || {};
  const next = { ...current };
  delete next[msgId];
  uiStore.setFormField('translations', next);
}
