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

// Проза на латинице: два и более слова подряд, без признаков данных.
// Адреса, идентификаторы и «ключ: значение» прозой не считаются — иначе гейт
// ловил бы примеры вроде `https://relay.example.org` и его отключили бы.
function isProseLatin(text) {
  if (/[:=\/@{}<>]/.test(text)) return false;
  return /[A-Za-z]{3,}\s+[A-Za-z]{3,}/.test(text);
}

/**
 * Вырезает вызовы console.* вместе с аргументами, СОХРАНЯЯ длину текста и все
 * переводы строк. Логи читает разработчик, а не человек на экране: требовать их
 * перевода бессмысленно.
 *
 * Инвариант длины принципиален: по этому тексту строится маска видимого текста,
 * и если вырезание сдвинет строки, гейт начнёт смотреть не на те линии и молча
 * пропустит непереведённые подписи (проверено: съезд на 0 строк дал «чистый»
 * результат при живой английской подписи на экране).
 */
function stripConsoleCalls(text) {
  const open = /console\.(?:log|warn|error|info|debug|trace)\s*\(/g;
  let out = '';
  let i = 0;
  let m;
  while ((m = open.exec(text))) {
    out += text.slice(i, m.index);
    let depth = 1;
    let j = m.index + m[0].length;
    let failed = false;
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
        // Незакрытая кавычка (например, апостроф в тексте) — не доверяем разбору
        // и вырезаем только до конца строки, чтобы не «съесть» полфайла.
        if (j >= text.length && depth > 0) failed = true;
        if (failed) break;
      }
      j++;
    }
    if (failed || depth > 0) {
      const eol = text.indexOf('\n', m.index);
      j = eol === -1 ? text.length : eol;
    }
    out += text.slice(m.index, j).replace(/[^\n]/g, ' ');
    i = j;
    open.lastIndex = j;
  }
  out += text.slice(i);
  if (out.length !== text.length) {
    throw new Error('stripConsoleCalls изменил длину текста — маска строк съедет');
  }
  return out;
}

/**
 * Маска видимого текста шаблона. Символы внутри тегов заменяются пробелами,
 * НО значения видимых атрибутов (title / placeholder / aria-label / alt)
 * остаются, а переводы строк сохраняются посимвольно — иначе номера строк
 * съезжают и проверка смотрит не туда (проверено: маска «схлопывала» 7453
 * строки в 7157 и теряла английские подписи кнопок).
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
    if (!m) return tag.replace(/[^\n]/g, ' ');
    const from = m.index + m[0].indexOf(m[1]);
    const to = from + m[1].length;
    return tag.replace(/[^\n]/g, (ch, offset) => (offset >= from && offset < to ? ch : ' '));
  });
  return head + masked + tail;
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
        } else if (isProseLatin(visible)) {
          // Английская проза в разметке — такая же непереведённая строка, как
          // кириллица: на китайском экране она оставалась английской.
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
