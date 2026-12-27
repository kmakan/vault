// Sfera UI: лёгкий каркас из шести вкладок (ADR-006 §10, §17).
// Только навигация и состояние активной вкладки. Никаких правил, цен,
// подписей и форматов — они живут в Rust и приходят через Tauri-команды.
// Организации и платные возможности НЕ получают отдельных вкладок: они
// контекстно появляются в «Профиле» и «Хранилище».

export const TABS = Object.freeze([
  { id: 'feed', labelKey: 'nav_feed' },
  { id: 'contacts', labelKey: 'nav_contacts' },
  { id: 'channels', labelKey: 'nav_channels' },
  { id: 'orders', labelKey: 'nav_orders' },
  { id: 'create', labelKey: 'nav_create' },
  { id: 'storage', labelKey: 'nav_storage' },
  { id: 'live', labelKey: 'nav_live' },
  { id: 'profile', labelKey: 'nav_profile' },
]);

// Контекстная кнопка мессенджера: одна, в профиле. Состояние приходит из
// Rust (sfera-companion): установлен → открыть, нет → установить.
export const COMPANION = Object.freeze({
  openLabelKey: 'companion_open',
  installLabelKey: 'companion_install',
  hintKey: 'companion_hint',
});

export function companionLabelKey(installed) {
  return installed ? COMPANION.openLabelKey : COMPANION.installLabelKey;
}

/// Вкладка, которую переключает сочетание Ctrl+1…N, или null.
///
/// Функция чистая и не трогает DOM: GUI-приёмка проверяет её в node.
/// Ввод в поле не перехватываем — Ctrl+1 в тексте поста не должен уводить
/// с экрана, где человек пишет.
const EDITABLE_TAGS = Object.freeze(['INPUT', 'TEXTAREA', 'SELECT']);

export function tabForShortcut(ev, tabs = TABS) {
  if (!ev || !ev.ctrlKey || ev.altKey || ev.metaKey || ev.shiftKey) return null;
  const match = /^Digit([1-9])$/.exec(String(ev.code || ''));
  if (!match) return null;
  const target = ev.target || {};
  const tag = String(target.tagName || '').toUpperCase();
  if (EDITABLE_TAGS.includes(tag) || target.isContentEditable) return null;
  const tab = tabs[Number(match[1]) - 1];
  return tab ? tab.id : null;
}

export function createShell(initial = 'feed') {
  let active = TABS.some((t) => t.id === initial) ? initial : TABS[0].id;
  return {
    active: () => active,
    select(id) {
      if (!TABS.some((t) => t.id === id)) return false;
      active = id;
      return true;
    },
    tabs: () => TABS,
  };
}
