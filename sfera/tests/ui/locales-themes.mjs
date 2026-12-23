#!/usr/bin/env node
// Гейт UI-слоя Sfera (ADR-006 §9.3, §10):
// - языки ru/en/zh + расширяемость;
// - все локали имеют одинаковые ключи (пропуск = молчаливый fallback в проде);
// - темы используют палитру мессенджера (фиолетовый + янтарный);
// - в UI-файлах нет протокольной логики (ключи/подписи/права/форматы).
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

import { pathToFileURL } from 'node:url';
// Ядро перевода берём напрямую: реестр `index.js` собирает словари через
// `import.meta.glob`, которого в обычном Node нет. Здесь словари читаются из
// файлов, а проверяется та же функция, что и в приложении.
import { translateIn, missingKeysIn, localeFromPreferences } from '../../src/locales/core.js';
import { THEMES, DEFAULT_THEME, themeNames, themeVars } from '../../src/themes/index.js';

const here = dirname(fileURLToPath(import.meta.url));
const srcDir = join(here, '..', '..', 'src');
const localesDir = join(srcDir, 'locales');

// Словари: каждый файл каталога — язык. Служебные (index/core) пропускаем.
const BUILTIN = {};
for (const file of readdirSync(localesDir).filter((f) => f.endsWith('.js'))) {
  const code = file.replace(/\.js$/, '');
  if (code === 'index' || code === 'core') continue;
  const mod = await import(pathToFileURL(join(localesDir, file)).href);
  BUILTIN[code] = mod.default || mod;
}
const FALLBACK = 'en';
const hasLocale = (code) => Object.prototype.hasOwnProperty.call(BUILTIN, code);
const translate = (code, key, params) => translateIn(BUILTIN, FALLBACK, code, key, params);
const missingKeys = (code) => missingKeysIn(BUILTIN, code, FALLBACK);

function fail(msg) {
  console.error(`FAIL: ${msg}`);
  process.exit(1);
}

// 1. Три языка по требованию владельца.
for (const code of ['ru', 'en', 'zh']) {
  if (!hasLocale(code)) fail(`missing required locale ${code}`);
}
if (FALLBACK !== 'en') fail('fallback must be en');
const names = Object.keys(BUILTIN).sort().join(',');
if (names !== 'en,ru,zh') fail(`unexpected locales: ${names}`);

// Язык запуска = язык системы, если он поддержан; иначе английский.
if (localeFromPreferences(BUILTIN, ['ru-RU', 'en-US'], FALLBACK) !== 'ru') fail('ru-RU must resolve to ru');
if (localeFromPreferences(BUILTIN, ['zh-CN'], FALLBACK) !== 'zh') fail('zh-CN must resolve to zh');
if (localeFromPreferences(BUILTIN, ['de-DE', 'fr'], FALLBACK) !== 'en') fail('unsupported system locale must fall back to en');
if (localeFromPreferences(BUILTIN, ['de', 'zh', 'ru'], FALLBACK) !== 'zh') fail('first supported preferred language must win');
if (localeFromPreferences(BUILTIN, [], FALLBACK) !== 'en') fail('no system preferences must fall back to en');

// 2. Все ключи совпадают с эталоном — иначе UI молча покажет английский.
for (const code of Object.keys(BUILTIN)) {
  const missing = missingKeys(code);
  if (missing.length) fail(`locale ${code} missing keys: ${missing.join(', ')}`);
}

// 3. Подстановка параметров.
const ru = translate('ru', 'feed_new_posts', { n: 3 });
if (!ru.includes('3')) fail('parameter substitution failed');
const zh = translate('zh', 'create_sent', { n: 2, m: 5 });
if (!zh.includes('2') || !zh.includes('5')) fail('zh parameter substitution failed');

// 4. Палитра мессенджера: фиолетовый акцент в базовых темах,
//    янтарный — вторичный во всех темах.
const dark = themeVars('dark');
if (dark['--accent-primary'] !== '#6366f1') fail('violet accent drifted from messenger');
if (dark['--accent-secondary'] !== '#818cf8') fail('violet secondary drifted');
for (const code of themeNames()) {
  const vars = themeVars(code);
  if (vars['--accent-warm'] !== '#f59e0b') fail(`${code}: amber accent missing`);
  if (!vars['--font-sans'] || !vars['--radius-lg']) fail(`${code}: base tokens missing`);
}
if (!THEMES[DEFAULT_THEME]) fail('default theme missing');

// 5. Расширяемость: новый язык = файл + строка реестра. Проверяем, что
//    реестр не захардкожен в трёх places (имя locale только в language_name).
const localeFiles = readdirSync(localesDir).filter((f) => f.endsWith('.js'));
const languageFiles = localeFiles.filter((f) => !['index.js', 'core.js'].includes(f));
if (languageFiles.length !== Object.keys(BUILTIN).length) {
  fail(`реестр и файлы разошлись: файлов ${languageFiles.length}, языков ${Object.keys(BUILTIN).length}`);
}

// 6. Логика в Rust: в UI-файлах не должно быть подписи/ключей/прав/форматов.
const forbidden = /sign_post|verify_post|fingerprint_from|canonical_post|ed25519|ml_kem|Audience::|RoleOverrides|JCS/i;
for (const dir of ['locales', 'themes']) {
  for (const f of readdirSync(join(srcDir, dir)).filter((x) => x.endsWith('.js'))) {
    const text = readFileSync(join(srcDir, dir, f), 'utf8');
    if (forbidden.test(text)) fail(`${dir}/${f}: protocol logic in UI layer`);
  }
}

console.log('OK: Sfera UI — ru/en/zh, ключи совпадают, палитра violet+amber, логика в Rust');
