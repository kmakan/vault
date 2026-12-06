// Гейт локализации: пользовательские строки не должны жить в коде.
//
// Зачем. Строки, вписанные в разметку или в JS, не переводятся вместе с
// приложением: при выборе языка в настройках они остаются на исходном языке, и
// человек видит смесь («заголовок китайский, кнопка русская»). Проверять это
// глазами на устройстве — поздно и дорого, поэтому проверяем в сборке.
//
// Как устроено:
//   · ENFORCED — файлы, где нарушений должно быть НОЛЬ всегда (блок мини-приложений);
//   · остальной src сверяется с базой `locale-literals-baseline.json`: больше
//     базы — падение, меньше — подсказка обновить базу (`--write`).
//
// Что считается нарушением: кириллица в строковом литерале или в тексте шаблона
// Vue, вне комментариев.
//
// Что НЕ проверяется: src/locales/* (это и есть переводы), scripts/, tests/.
// Rust — отдельный шаг плана (docs/design/localization.md, шаг 7).
//
// Запуск: node scripts/locale-literals-gate.mjs [--list] [--write]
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
// Строки логирования — не интерфейс: их читает разработчик в консоли, а не
// человек на экране. Переводить логи бессмысленно, поэтому они вне проверки.

// Файлы, где ноль нарушений обязателен уже сейчас.
const ENFORCED = [
  /^src\/components\/AppletsPanel\.vue$/,
  /^src\/components\/AppletFrame\.vue$/,
  /^src\/features\/applets\.js$/,
  /^src\/features\/applet-frame\.js$/,
  /^src\/features\/applet-permissions\.js$/,
  /^src\/features\/miniapp\.js$/,
];

function walk(dir, out = []) {
  for (const name of readdirSync(dir)) {
    const full = path.join(dir, name);
    const st = statSync(full);
    if (st.isDirectory()) {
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

function stripComments(text, isVue) {
  let out = text.replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, ' '));
  out = out.replace(/^\s*\/\/.*$/gm, (m) => ' '.repeat(m.length));
  out = out.replace(/([^:])\/\/[^\n]*/g, (m, p1) => p1 + ' '.repeat(m.length - p1.length));
  if (isVue) out = out.replace(/<!--[\s\S]*?-->/g, (m) => m.replace(/[^\n]/g, ' '));
  return out;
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
const VISIBLE_ATTR = /\s(?:title|placeholder|aria-label|alt)="([^"]*)"/;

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
  const raw = readFileSync(file, 'utf8');
  const source = stripConsoleCalls(stripComments(raw, isVue));
  // Маска строится по ИСХОДНОМУ тексту: вырезание логов меняет разметку так, что
  // границы шаблона уезжают (проверено: последний </template> «переезжал» с
  // 50373 на 19941, и весь шаблон после этой точки считался пустым). Комментарии
  // при этом не мешают — они маскируются как теги.
  const visibleLines = isVue ? visibleMask(raw).split('\n') : [];
  source.split('\n').forEach((line, i) => {
    if (LOG_LINE.test(line)) return;

    // Английская проза в разметке — такая же непереведённая строка, как
    // кириллица: на русском и китайском экране она остаётся английской.
    // Проверяем до фильтра по кириллице, иначе такие строки не видны гейту.
    if (isVue) {
      const text = (visibleLines[i] || '').replace(/\{\{[^}]*\}\}/g, ' ').trim();
      if (text && !CYR.test(text) && isProseLatin(text)) {
        findings.push({ file: rel, line: i + 1, kind: 'latin', sample: text.slice(0, 70) });
      }
    }

    if (!CYR.test(line)) return;
    const literals = [...line.matchAll(/(['"`])((?:\\.|(?!\1)[^\\])*)\1/g)].map((m) => m[2]);
    const bad = literals.find((s) => CYR.test(s));
    if (bad !== undefined) {
      findings.push({ file: rel, line: i + 1, kind: 'literal', sample: bad.trim().slice(0, 70) });
      return;
    }
    if (isVue) {
      const stripped = (visibleLines[i] || '').replace(/\{\{[^}]*\}\}/g, ' ').trim();
      if (stripped && CYR.test(stripped)) {
        findings.push({ file: rel, line: i + 1, kind: 'template', sample: stripped.slice(0, 70) });
      }
    }
  });
}

const byFile = {};
for (const f of findings) byFile[f.file] = (byFile[f.file] || 0) + 1;

// 1. Обязательный ноль в блоке мини-приложений.
const enforcedViolations = findings.filter((f) => ENFORCED.some((re) => re.test(f.file)));

// 2. Сверка остального с базой.
const baseline = existsSync(BASELINE) ? JSON.parse(readFileSync(BASELINE, 'utf8')) : {};
if (WRITE) {
  writeFileSync(BASELINE, JSON.stringify(byFile, null, 2) + '\n');
  console.log(`✓ locale-literals: база записана (${Object.keys(byFile).length} файлов, ${findings.length} строк)`);
  process.exit(0);
}

const grown = Object.entries(byFile)
  .filter(([file, n]) => !ENFORCED.some((re) => re.test(file)) && n > (baseline[file] || 0))
  .map(([file, n]) => ({ file, now: n, was: baseline[file] || 0 }));

const total = findings.length;
const baseTotal = Object.values(baseline).reduce((a, b) => a + b, 0);

if (LIST_ONLY) {
  for (const f of findings.slice(0, 300)) {
    console.log(`  · ${f.file}:${f.line} [${f.kind}] ${f.sample}`);
  }
  if (total > 300) console.log(`  … и ещё ${total - 300}`);
  console.log(`\nвсего: ${total} (в базе ${baseTotal}); блок мини-приложений: ${enforcedViolations.length}`);
  process.exit(0);
}

if (enforcedViolations.length || grown.length) {
  console.log('✗ locale-literals: пользовательские строки вне локалей');
  for (const f of enforcedViolations.slice(0, 30)) {
    console.log(`  · блок апплетов ${f.file}:${f.line} → ${f.sample}`);
  }
  for (const g of grown) {
    console.log(`  · выросло ${g.file}: было ${g.was}, стало ${g.now}`);
  }
  console.log('  Правило: строки только через t(), файл локалей — src/locales/{ru,en,zh}.js');
  process.exit(1);
}

if (total < baseTotal) {
  console.log(`✓ locale-literals: ${total} строк в базе ${baseTotal} — стало лучше, обновите базу: --write`);
  process.exit(0);
}

console.log(`✓ locale-literals: новых строк вне локалей нет (всего ${total}, блок апплетов 0)`);
