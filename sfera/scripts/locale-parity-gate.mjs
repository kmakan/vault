// Гейт единообразия локалей: язык считается переведённым, только если он полный.
//
// Почему это отдельный гейт, а не «посмотреть глазами». Смесь языков на экране
// появляется не из-за забытого `t()`, а из-за неполного перевода: часть ключей
// есть, часть отсутствует, и приложение подставляет английский (или ключ).
// Проверять такое на устройстве — дорого и поздно.
//
// Что проверяется для каждого файла `src/locales/<код>.js`:
//   1. набор ключей совпадает с эталоном (`en.js`) — нет пропущенных и лишних;
//   2. нет пустых значений;
//   3. плейсхолдеры `{name}` у одного ключа одинаковы во всех языках
//      (иначе подстановка молча теряется);
//   4. письменность соответствует языку: в русском нет иероглифов, в китайском
//      нет кириллицы, в английском нет ни того, ни другого. Язык объявляет свою
//      письменность полем `language_script` (`latin` | `cyrillic` | `han`).
//   5. если у какого-то ключа есть формы множественного числа (`<key>_other`),
//      они есть во всех языках.
//
// Новый язык: положите файл и запустите сборку — гейт перечислит всё, что нужно
// дописать. Ничего, кроме файла, править не требуется.
//
// Запуск: node scripts/locale-parity-gate.mjs [--write-report]
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const ROOT = path.resolve(import.meta.dirname, '..');
const LOCALES_DIR = path.join(ROOT, 'src', 'locales');
const REFERENCE = 'en';

// Вспомогательные ключи метаданных — не переводы интерфейса, но и они должны
// быть одинаковы во всех языках (кроме самого названия языка).
const META_KEYS = ['language_name', 'language_self', 'language_script', 'language_dir'];

// Sfera объявляет письменность необязательно: если поля нет, выводим из кода
// языка — так новые файлы можно добавлять, не помня про служебные ключи.
const SCRIPT_BY_CODE = { ru: 'cyrillic', zh: 'han', en: 'latin', de: 'latin', es: 'latin', fr: 'latin' };

// Названия языков в списке выбора пишутся на СВОЁМ языке (так их узнаёт
// носитель), поэтому к ним проверка письменности не применяется — это не
// смесь языков, а осознанное исключение.
const isLanguageNameKey = (key) => key.startsWith('language_');

const CYRILLIC = /[\u0400-\u04FF]/;
const HAN = /[\u3400-\u4DBF\u4E00-\u9FFF\uF900-\uFAFF]/;
const LATIN = /[A-Za-z]/;

const SCRIPT_OF = { latin: LATIN, cyrillic: CYRILLIC, han: HAN };

function placeholders(value) {
  if (typeof value !== 'string') return [];
  return [...value.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
}

const files = readdirSync(LOCALES_DIR)
  .filter((f) => f.endsWith('.js') && !['index.js', 'core.js'].includes(f))
  .sort();

if (!files.length) {
  console.error('✗ locale-parity: нет файлов локалей');
  process.exit(1);
}

const tables = {};
for (const file of files) {
  const code = file.replace(/\.js$/, '');
  const url = pathToFileURL(path.join(LOCALES_DIR, file)).href;
  const mod = await import(url);
  tables[code] = mod.default || mod;
}

const problems = [];
const ref = tables[REFERENCE];
if (!ref) {
  console.error(`✗ locale-parity: нет эталонной локали ${REFERENCE}.js`);
  process.exit(1);
}
const refKeys = Object.keys(ref).sort();

for (const [code, table] of Object.entries(tables)) {
  if (code === REFERENCE) continue;
  const keys = Object.keys(table).sort();
  const missing = refKeys.filter((k) => !keys.includes(k));
  const extra = keys.filter((k) => !refKeys.includes(k));
  for (const k of missing.slice(0, 20)) problems.push(`${code}: нет ключа «${k}»`);
  if (missing.length > 20) problems.push(`${code}: и ещё ${missing.length - 20} отсутствующих ключей`);
  for (const k of extra.slice(0, 10)) problems.push(`${code}: лишний ключ «${k}» (нет в ${REFERENCE})`);
}

for (const [code, table] of Object.entries(tables)) {
  const script = table.language_script || SCRIPT_BY_CODE[code];
  if (!SCRIPT_OF[script]) {
    problems.push(`${code}: не указан или неизвестен language_script («${script}») — нужен latin/cyrillic/han`);
  }
  for (const [key, value] of Object.entries(table)) {
    if (typeof value !== 'string') {
      problems.push(`${code}.${key}: значение не строка (${typeof value})`);
      continue;
    }
    if (!value.trim()) {
      problems.push(`${code}.${key}: пустое значение`);
      continue;
    }
    // 4. Чужая письменность: латиница разрешена везде (бренды, «Vault», «HTTP»).
    if (isLanguageNameKey(key)) continue;
    if (script && script !== 'latin') {
      for (const [otherScript, re] of Object.entries(SCRIPT_OF)) {
        if (otherScript === script || otherScript === 'latin') continue;
        if (re.test(value)) {
          problems.push(`${code}.${key}: чужая письменность (${otherScript}) → «${value.slice(0, 40)}»`);
        }
      }
    } else if (script === 'latin') {
      for (const otherScript of ['cyrillic', 'han']) {
        if (SCRIPT_OF[otherScript].test(value)) {
          problems.push(`${code}.${key}: чужая письменность (${otherScript}) → «${value.slice(0, 40)}»`);
        }
      }
    }
  }
}

// 3. Плейсхолдеры одинаковы у одного ключа во всех языках.
for (const key of refKeys) {
  const refPh = placeholders(ref[key]).join(',');
  for (const [code, table] of Object.entries(tables)) {
    if (code === REFERENCE || !(key in table)) continue;
    const ph = placeholders(table[key]).join(',');
    if (ph !== refPh) {
      problems.push(`${code}.${key}: подстановки не совпадают с ${REFERENCE} ({${refPh}} vs {${ph}})`);
    }
  }
}

// 5. Формы множественного числа: если `_other` есть хоть где-то — нужен всем.
const pluralBases = new Set();
for (const table of Object.values(tables)) {
  for (const key of Object.keys(table)) {
    const m = key.match(/^(.*)_(one|few|many|other)$/);
    if (m) pluralBases.add(m[1]);
  }
}
for (const base of pluralBases) {
  for (const [code, table] of Object.entries(tables)) {
    if (!(`${base}_other` in table)) problems.push(`${code}: нет формы «${base}_other» для множественного числа`);
  }
}

if (problems.length) {
  console.log(`✗ locale-parity: ${problems.length} проблема(и) в переводах`);
  for (const p of problems.slice(0, 60)) console.log(`  · ${p}`);
  if (problems.length > 60) console.log(`  … и ещё ${problems.length - 60}`);
  console.log('\n  Правило: полный набор ключей, те же подстановки, своя письменность.');
  process.exit(1);
}

const keyCount = refKeys.length;
console.log(
  `✓ locale-parity: ${Object.keys(tables).length} локал(и/ей), по ${keyCount} ключей, подстановки и письменность совпадают`
);
