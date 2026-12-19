// Node-смоук root-адаптера src/translate-service.js: перевод сохраняется
// в uiStore.translations, ошибка говорит тостом, скрытие убирает запись.
import { readFileSync, writeFileSync, mkdirSync, rmSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/translate-service-smoke-mocks';
rmSync(MOCKS, { recursive: true, force: true });
mkdirSync(MOCKS, { recursive: true });

writeFileSync(
  path.join(MOCKS, 'translate-mock.mjs'),
  `export const calls = [];
export async function loadGlossary() {
  calls.push({ fn: 'loadGlossary' });
  return '[{"from":"Привет","to":"Hello"}]';
}
export async function translateText(text, glossary) {
  calls.push({ fn: 'translateText', text, glossary });
  if (text === 'boom') throw new Error('offline');
  let out = text;
  for (const p of glossary) out = out.split(p.from).join(p.to);
  return out;
}
export async function detectLanguage(text) {
  calls.push({ fn: 'detectLanguage', text });
  return text ? 'ru' : 'other';
}
`,
);
writeFileSync(
  path.join(MOCKS, 'ui-store-mock.mjs'),
  `export const uiStore = {
  fields: {},
  toasts: [],
  getFormField(k) { return this.fields[k]; },
  setFormField(k, v) { this.fields[k] = v; },
  tr(k) { return 'tr:' + k; },
  toast(m) { this.toasts.push(m); },
};
`,
);
writeFileSync(
  path.join(MOCKS, 'translate-service.mjs'),
  readFileSync(path.join(ROOT, 'src/translate-service.js'), 'utf8')
    .replaceAll("from './features/translate.js'", "from './translate-mock.mjs'")
    .replaceAll("from './ui-store.js'", "from './ui-store-mock.mjs'"),
);

const T = await import(MOCKS + '/translate-mock.mjs');
const { uiStore } = await import(MOCKS + '/ui-store-mock.mjs');
const S = await import(MOCKS + '/translate-service.mjs');

let pass = 0, fail = 0;
function check(name, cond, extra) {
  if (cond) { pass++; console.log('  ✓ ' + name); }
  else { fail++; console.log('  ✗ ' + name + (extra !== undefined ? ' — ' + JSON.stringify(extra) : '')); }
}

uiStore.fields = {};
uiStore.toasts = [];
T.calls.length = 0;
const entry = await S.translateMessage('m1', '  Привет  ');
check('перевод сохранён под id сообщения', uiStore.fields.translations?.m1?.text === 'Hello', uiStore.fields);
check('язык определён и сохранён', uiStore.fields.translations?.m1?.lang === 'ru', uiStore.fields);
check('глоссарий загружен и передан в перевод', T.calls.some(c => c.fn === 'loadGlossary') && T.calls.find(c => c.fn === 'translateText')?.glossary?.[0]?.to === 'Hello', T.calls);
check('текст обрезан перед переводом', T.calls.find(c => c.fn === 'translateText')?.text === 'Привет', T.calls);
check('возвращён объект перевода', entry?.text === 'Hello' && entry?.lang === 'ru', entry);
check('при успехе тоста нет', uiStore.toasts.length === 0, uiStore.toasts);

uiStore.fields.translations = { m1: { text: 'Hello', lang: 'ru' }, m2: { text: 'world', lang: 'en' } };
S.hideTranslation('m1');
check('скрытие убирает только свой id', !('m1' in uiStore.fields.translations) && uiStore.fields.translations.m2?.text === 'world', uiStore.fields.translations);

T.calls.length = 0;
const empty = await S.translateMessage('m3', '   ');
check('пустой текст не переводится', empty === null && T.calls.length === 0, { empty, calls: T.calls });

uiStore.fields.translations = { m1: { text: 'Hello', lang: 'ru' } };
uiStore.toasts = [];
const bad = await S.translateMessage('m4', 'boom');
check('ошибка перевода не пишет запись', bad === null && !('m4' in uiStore.fields.translations), uiStore.fields);
check('ошибка показывает тост', uiStore.toasts[0] === 'tr:translate_failed', uiStore.toasts);

console.log(`translate-service-smoke: ${pass} ok, ${fail} fail`);
if (fail) process.exit(1);
