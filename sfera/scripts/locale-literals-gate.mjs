// Гейт локализации: пользовательские строки не должны жить в коде.
//
// Зачем. Строка, вписанная в разметку или в JS, не переводится вместе с
// приложением: при выборе языка в настройках она остаётся на исходном, и человек
// видит смесь («заголовок китайский, кнопка русская»). Ловить это глазами на
// устройстве — поздно и дорого, поэтому ловим в сборке.
//
// Что считается нарушением:
//   · literal  — кириллица в строковом литерале JS/разметки (кроме комментариев);
//   · template — кириллица в тексте между тегами внутри <template>;
//   · latin    — английский текст (2+ слова) в тексте <template> и в видимых
//                атрибутах (title/placeholder/aria-label/alt).
//
// Границы: у .vue проверяется только секция <template> (код в <script> — это код,
// а не текст), каталог `src/locales` исключён (там и есть переводы).
//
// Режимы: обычный прогон (падение на новых нарушениях), --list (показать),
// --write (записать базу, когда стало лучше).
import { readdirSync, readFileSync, statSync, writeFileSync, existsSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const SRC = path.join(ROOT, 'src');
const BASELINE = path.join(ROOT, 'scripts', 'locale-literals-baseline.json');
const LIST_ONLY = process.argv.includes('--list');
const WRITE = process.argv.includes('--write');

const CYR = /[А-Яа-яЁё]/;
// Строки логирования — не интерфейс: их читает разработчик в консоли, а не
// человек на экране. Переводить логи бессмысленно, поэтому они вне проверки.
const LOG_LINE = /\bconsole\.(log|warn|error|info|debug|trace)\s*\(/;
const VISIBLE_ATTR = /\s(?:title|placeholder|aria-label|alt)="([^"]*)"/;
// Строки, где латиница — часть разметки или кода, а не текст для человека.
const NOT_TEXT =
  /^\s*(class|style|id|ref|key|path|d|viewBox|xmlns|fill|stroke|to|from|name|type|value|for|role|tabindex|width|height|cx|cy|r|x|y|points|transform|@|:|v-)/;

function walk(dir, out = []) {
  for (const name of readdirSync(dir)) {
    const full = path.join(dir, name);
    if (statSync(full).isDirectory()) {
      // `data` — юридические реквизиты и прочие факты: это не текст
      // интерфейса, перевод здесь сделал бы данные неточными.
      if (name === 'locales' || name === 'data' || name === 'node_modules') continue;
      walk(full, out);
    } else if (/\.(js|vue|mjs)$/.test(name)) {
      out.push(full);
    }
  }
  return out;
}

function stripComments(text) {
  return text
    .replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, ' '))
    .replace(/(^|[^:])\/\/[^\n]*/g, (m, p1) => p1 + ' '.repeat(m.length - p1.length))
    .replace(/<!--[\s\S]*?-->/g, (m) => m.replace(/[^\n]/g, ' '));
}

/**
 * Маска видимого текста шаблона: теги (в том числе многострочные) заменяются
 * пробелами, но значения видимых атрибутов остаются. Длина сохраняется, поэтому
 * номера строк не сдвигаются. Без этого многострочные теги с директивами
 * (`:aria-label="t(...)"`) выглядели как английский текст.
 */
function visibleMask(text) {
  const start = text.indexOf('<template');
  if (start < 0) return text.replace(/[^\n]/g, ' ');
  const end = text.lastIndexOf('</template>');
  const head = text.slice(0, start).replace(/[^\n]/g, ' ');
  const body = text.slice(start, end < 0 ? text.length : end);
  const tail = text.slice(end < 0 ? text.length : end).replace(/[^\n]/g, ' ');
  const masked = body.replace(/<[^>]*>/g, (tag) => {
    const m = tag.match(VISIBLE_ATTR);
    const inner = m ? ` ${m[1]} ` : ' ';
    const pad = Math.max(0, tag.length - inner.length);
    return inner + ' '.repeat(pad).replace(/./g, (c) => (c === '\n' ? '\n' : ' '));
  });
  return head + masked + tail;
}

/**
 * Вырезает вызовы console.* вместе с аргументами (включая многострочные).
 * Логи читает разработчик в консоли, а не человек на экране: требовать их
 * перевода — значит заставлять переводить отладку и получать ложные находки.
 */
function stripConsoleCalls(text) {
  let out = '';
  let i = 0;
  const open = /console\.(log|warn|error|info|debug|trace)\s*\(/g;
  let m;
  while ((m = open.exec(text))) {
    out += text.slice(i, m.index);
    let depth = 1;
    let j = m.index + m[0].length;
    while (j < text.length && depth > 0) {
      const ch = text[j];
      if (ch === '(') depth++;
      else if (ch === ')') depth--;
      else if (ch === '"' || ch === "'" || ch === '`') {
        const q = ch;
        j++;
        while (j < text.length && text[j] !== q) {
          if (text[j] === '\\') j++;
          j++;
        }
      }
      j++;
    }
    // пробелы вместо кода, переводы строк сохраняем — номера строк не сдвигаются
    out += text.slice(m.index, j).replace(/[^\n]/g, ' ');
    i = j;
    open.lastIndex = j;
  }
  return out + text.slice(i);
}

const findings = [];
for (const file of walk(SRC)) {
  const rel = path.relative(ROOT, file).split(path.sep).join('/');
  const isVue = file.endsWith('.vue');
  const source = stripConsoleCalls(stripComments(readFileSync(file, 'utf8')));
  const lines = source.split('\n');
  const visibleLines = isVue ? visibleMask(source).split('\n') : [];

  lines.forEach((line, i) => {
    if (LOG_LINE.test(line)) return;

    // 1. Кириллица в литерале — в любом месте файла.
    if (CYR.test(line)) {
      const literals = [...line.matchAll(/(['"`])((?:\\.|(?!\1)[^\\])*)\1/g)].map((m) => m[2]);
      const bad = literals.find((s) => CYR.test(s));
      if (bad !== undefined) {
        findings.push({ file: rel, line: i + 1, kind: 'literal', sample: bad.trim().slice(0, 70) });
      }
    }

    // 2. Видимый текст шаблона: кириллица и английские слова.
    if (isVue) {
      const visible = (visibleLines[i] || '').replace(/\{\{[^}]*\}\}/g, ' ').trim();
      if (visible && !NOT_TEXT.test(visible)) {
        if (CYR.test(visible)) {
          findings.push({ file: rel, line: i + 1, kind: 'template', sample: visible.slice(0, 70) });
        } else if (/[A-Za-z]{3,}[^A-Za-z]+[A-Za-z]{3,}/.test(visible)) {
          findings.push({ file: rel, line: i + 1, kind: 'latin', sample: visible.slice(0, 70) });
        }
      }
    }
  });
}

// Латиница проверяется эвристикой и потому бывает ложной (примеры адресов,
// объекты в разметке). Такие находки полезны при аудите, но блокировать ими
// сборку нельзя: гейту, который «иногда врёт», перестают верить и его отключают.
const blocking = findings.filter((f) => f.kind !== 'latin');
const byFile = {};
for (const f of blocking) byFile[f.file] = (byFile[f.file] || 0) + 1;
const total = blocking.length;

if (LIST_ONLY) {
  for (const f of findings.slice(0, 300)) console.log(`  · ${f.file}:${f.line} [${f.kind}] ${f.sample}`);
  if (findings.length > 300) console.log(`  … и ещё ${findings.length - 300}`);
  const latin = findings.filter((f) => f.kind === 'latin').length;
  console.log(`\nвсего: ${findings.length} (блокирующих ${total}, латиница справочно ${latin})`);
  process.exit(0);
}

if (WRITE) {
  writeFileSync(BASELINE, JSON.stringify(byFile, null, 2) + '\n');
  console.log(`✓ locale-literals: база записана (${Object.keys(byFile).length} файлов, ${total} строк)`);
  process.exit(0);
}

const baseline = existsSync(BASELINE) ? JSON.parse(readFileSync(BASELINE, 'utf8')) : {};
const grown = Object.entries(byFile)
  .filter(([file, n]) => n > (baseline[file] || 0))
  .map(([file, n]) => ({ file, now: n, was: baseline[file] || 0 }));
const baseTotal = Object.values(baseline).reduce((a, b) => a + b, 0);

if (grown.length) {
  console.log('✗ locale-literals: пользовательские строки вне локалей');
  for (const g of grown.slice(0, 20)) console.log(`  · ${g.file}: было ${g.was}, стало ${g.now}`);
  for (const f of blocking.filter((x) => grown.some((g) => g.file === x.file)).slice(0, 12)) {
    console.log(`    ${f.file}:${f.line} [${f.kind}] ${f.sample}`);
  }
  console.log('  Правило: текст только через t(), файлы локалей — src/locales/*.js');
  process.exit(1);
}

if (total < baseTotal) {
  console.log(`✓ locale-literals: ${total} (в базе ${baseTotal}) — стало лучше, обновите: --write`);
} else {
  console.log(`✓ locale-literals: новых строк вне локалей нет (всего ${total})`);
}
