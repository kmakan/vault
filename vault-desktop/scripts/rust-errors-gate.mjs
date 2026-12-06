// Гейт: у пользовательских ошибок ядра (Rust) должен быть КОД, а не текст.
//
// ЗАЧЕМ. `Err("что-то по-русски")` из Rust попадает в интерфейс как есть: на
// английском и китайском экране человек видит русскую фразу вперемешку со своим
// языком. Фронтовые смоуки этого не видят — строка приходит из другого языка.
//
// ФОРМАТ. `Err("область.причина|деталь")`:
//   · до `|` — код, он переводится в src/locales (`err_<код>`);
//   · после `|` — деталь для логов (пользователю не показывается: errorText
//     пишет её в console.warn). Деталь может быть по-русски: это внутренняя
//     диагностика, а не интерфейс.
//
// Что проверяется: каждый `Err(...)` (в том числе `format!`) с кириллицей обязан
// начинаться с кода перед `|`. Исключение — внутренний HTTP-сервер апплета: его
// ответы уходят самому апплету, а не человеку в окне.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..', '..');
const DIRS = [
  path.join(ROOT, 'vault-client', 'src'),
  path.join(ROOT, 'vault-core', 'src'),
  path.join(ROOT, 'vault-desktop', 'src-tauri', 'src'),
].filter((d) => statSafe(d));

const ALLOWED_FILES = new Set(['vault-desktop/src-tauri/src/applet_server.rs']);

const CYR = /[А-Яа-яЁё]/;
// Код перед текстом: `Err("applet.bad|…")` или `Err(format!("applet.bad|…"))`.
const CODED = /Err\s*\(\s*(?:\w+::\w+\s*\(\s*)?(?:format!\s*\(\s*)?"[a-z][a-z0-9_]*(\.[a-z0-9_]+)+\|/;

function statSafe(dir) {
  try {
    return statSync(dir).isDirectory();
  } catch (e) {
    return false;
  }
}

function walk(dir, out = []) {
  for (const name of readdirSync(dir)) {
    const full = path.join(dir, name);
    if (statSync(full).isDirectory()) walk(full, out);
    else if (name.endsWith('.rs')) out.push(full);
  }
  return out;
}

/**
 * Возвращает аргументы вызова, начинающегося с `open` (индекс в тексте).
 * Учитывает строки и вложенные скобки: ошибки часто собраны как
 * `Err(format!(…))`, где литерал лежит двумя строками ниже.
 */
function callArgs(text, open) {
  let depth = 0;
  let j = open;
  while (j < text.length) {
    const ch = text[j];
    if (ch === '(') depth++;
    else if (ch === ')') {
      depth--;
      if (depth === 0) return text.slice(open + 1, j);
    } else if (ch === '"') {
      j++;
      while (j < text.length && text[j] !== '"') {
        if (text[j] === '\\') j++;
        j++;
      }
    }
    j++;
  }
  return text.slice(open + 1);
}

const findings = [];
const scanned = new Set();
for (const dir of DIRS) {
  for (const file of walk(dir)) {
    const rel = path.relative(ROOT, file).split(path.sep).join('/');
    if (ALLOWED_FILES.has(rel)) continue;
    scanned.add(rel);
    const text = readFileSync(file, 'utf8');
    const re = /Err\s*\(/g;
    let m;
    while ((m = re.exec(text))) {
      const args = callArgs(text, m.index + m[0].length - 1);
      // Тесты пишут сообщения по-русски намеренно — это не интерфейс.
      if (/assert!|panic!/.test(args)) continue;
      const lits = args.matchAll(/"((?:\\.|[^"\\])*)"/g);
      for (const lit of lits) {
        const value = lit[1];
        if (!CYR.test(value)) continue;
        // `код|деталь`: до «|» код, после — диагностика для логов.
        if (/^[a-z][a-z0-9_]*(\.[a-z0-9_]+)+\|/.test(value)) continue;
        const line = text.slice(0, m.index).split('\n').length;
        findings.push({ file: rel, line, text: value.slice(0, 90) });
        break;
      }
    }
  }
}

if (findings.length) {
  console.log(`✗ rust-errors: ${findings.length} ошибк(и) без кода в ядре`);
  for (const f of findings.slice(0, 20)) console.log(`  · ${f.file}:${f.line} ${f.text}`);
  console.log('  Правило: `Err("область.причина|деталь")`; перевод кода — в локалях (`err_…`).');
  process.exit(1);
}

console.log(`✓ rust-errors: все ошибки ядра с кодом (проверено ${scanned.size} файлов)`);
