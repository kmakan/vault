#!/usr/bin/env node
// Гейт лёгкого UI: семь вкладок, без раздувания навигации.
import { TABS, COMPANION, companionLabelKey, createShell, tabForShortcut } from '../../src/ui/shell.js';

function fail(msg) { console.error(`FAIL: ${msg}`); process.exit(1); }

if (TABS.length !== 8) fail(`expected 8 tabs, got ${TABS.length}`);
const ids = TABS.map((t) => t.id).join(',');
if (ids !== 'feed,contacts,channels,orders,create,storage,live,profile') fail(`unexpected tabs: ${ids}`);
for (const t of TABS) {
  if (!t.labelKey.startsWith('nav_')) fail(`tab ${t.id} must use a locale key`);
}

const shell = createShell();
if (shell.active() !== 'feed') fail('default tab must be feed');
if (!shell.select('profile') || shell.active() !== 'profile') fail('select failed');
if (shell.select('billing')) fail('unknown tab must be rejected');
if (shell.active() !== 'profile') fail('failed select changed state');

if (companionLabelKey(true) !== COMPANION.openLabelKey) fail('installed companion label');
if (companionLabelKey(false) !== COMPANION.installLabelKey) fail('missing companion label');

// Горячие клавиши вкладок: Ctrl+1…7 в порядке навигации.
const key = (code, tag = 'BODY', extra = {}) => ({
  code,
  ctrlKey: true,
  target: { tagName: tag },
  ...extra,
});
TABS.forEach((tab, i) => {
  const got = tabForShortcut(key(`Digit${i + 1}`));
  if (got !== tab.id) fail(`Ctrl+${i + 1} должен открывать ${tab.id}, получено ${got}`);
});
if (tabForShortcut(key('Digit9')) !== null) fail('Ctrl+9 не должен открывать вкладку');
// Ввод в поле не перехватывается: человек пишет пост, а не листает вкладки.
for (const tag of ['INPUT', 'TEXTAREA', 'SELECT']) {
  if (tabForShortcut(key('Digit2', tag)) !== null) fail(`Ctrl+2 внутри ${tag} не должен переключать вкладку`);
}
if (tabForShortcut({ code: 'Digit2', ctrlKey: true, target: { tagName: 'DIV', isContentEditable: true } }) !== null) {
  fail('Ctrl+2 в редактируемом блоке не должен переключать вкладку');
}
// Без Ctrl или с другими модификаторами — не навигация.
if (tabForShortcut({ code: 'Digit2', target: { tagName: 'BODY' } }) !== null) fail('без Ctrl не переключаем');
if (tabForShortcut(key('Digit2', 'BODY', { altKey: true })) !== null) fail('Alt+Ctrl не наш случай');
if (tabForShortcut(key('Digit2', 'BODY', { metaKey: true })) !== null) fail('Meta+Ctrl не наш случай');
if (tabForShortcut(key('KeyA')) !== null) fail('нецифровая клавиша не переключает');

console.log('OK: Sfera UI shell — 8 вкладок, Ctrl+1…8, контекстная кнопка мессенджера');
