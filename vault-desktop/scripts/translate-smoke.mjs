// Node-смоук features/translate.js — адаптер офлайн-перевода.
// Проверяем: какие команды и аргументы уходят в Rust (текст, JSON глоссария),
// и что пустой/undefined текст не ломает вызов.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/translate-smoke-mocks';
mkdirSync(MOCKS, { recursive: true });

writeFileSync(
  path.join(MOCKS, 'core-mock.mjs'),
  `export const calls = [];
export async function invoke(cmd, args) {
  calls.push({ cmd, args });
  if (cmd === 'vault_translate_detect') return args.text ? 'ru' : 'other';
  if (cmd === 'vault_translate_glossary_load') return '[{"from":"Привет","to":"Hello"}]';
  if (cmd === 'vault_translate_text') {
    const g = JSON.parse(args.glossaryJson || '[]');
    let out = args.text || '';
    for (const p of g) out = out.split(p.from).join(p.to);
    return out;
  }
  return null;
}
`,
);
writeFileSync(
  path.join(MOCKS, 'translate.mjs'),
  readFileSync(path.join(ROOT, 'src/features/translate.js'), 'utf8')
    .replaceAll("from '@tauri-apps/api/core'", "from './core-mock.mjs'"),
);

const core = await import(MOCKS + '/core-mock.mjs');
const T = await import(MOCKS + '/translate.mjs');

let pass = 0, fail = 0;
function check(name, cond, extra) {
  if (cond) { pass++; console.log('  ✓ ' + name); }
  else { fail++; console.log('  ✗ ' + name + (extra !== undefined ? ' — ' + JSON.stringify(extra) : '')); }
}

core.calls.length = 0;
await T.detectLanguage(undefined);
check('detect: undefined-текст превращается в пустую строку', core.calls[0]?.args?.text === '', core.calls[0]?.args);
core.calls.length = 0;
const lang = await T.detectLanguage('Привет');
check('detect: команда vault_translate_detect', core.calls[0]?.cmd === 'vault_translate_detect', core.calls[0]);
check('detect: текст передан как строка', core.calls[0]?.args?.text === 'Привет', core.calls[0]?.args);
check('detect: возвращает ответ Rust', lang === 'ru', lang);

const glossary = [{ from: 'Привет', to: 'Hello' }, { from: 'мир', to: 'world' }];
core.calls.length = 0;
const tr = await T.translateText('Привет, мир', glossary);
check('translate: команда vault_translate_text', core.calls[0]?.cmd === 'vault_translate_text', core.calls[0]);
check('translate: текст передан как строка', core.calls[0]?.args?.text === 'Привет, мир', core.calls[0]?.args);
check('translate: глоссарий уехал JSON-строкой', core.calls[0]?.args?.glossaryJson === JSON.stringify(glossary), core.calls[0]?.args);
check('translate: возвращает ответ Rust', tr === 'Hello, world', tr);

core.calls.length = 0;
await T.translateText(undefined);
check('translate: undefined-текст превращается в пустую строку', core.calls[0]?.args?.text === '', core.calls[0]?.args);
check('translate: без глоссария уходит пустой массив', core.calls[0]?.args?.glossaryJson === '[]', core.calls[0]?.args);

core.calls.length = 0;
const gl = await T.loadGlossary();
check('glossary: команда vault_translate_glossary_load', core.calls[0]?.cmd === 'vault_translate_glossary_load', core.calls[0]);
check('glossary: возвращает JSON из Rust', JSON.parse(gl)[0].to === 'Hello', gl);

console.log(`translate-smoke: ${pass} ok, ${fail} fail`);
if (fail) process.exit(1);
