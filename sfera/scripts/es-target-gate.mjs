// ГЕЙТ ЦЕЛЕВОГО СИНТАКСИСА БАНДЛА SFERA: то, что уедет на телефон, обязано
// разбираться системным WebView при minSdk = 24.
//
// ЗАЧЕМ. Телефон Sfera собирается ИЗ ЭТОГО дерева (sfera/src/ui), а minSdk = 24 —
// это Android 7.0, где системный WebView — Chrome 50-80. Такой WebView не
// разбирает ES2020: `?.`, `??`, `??=`, `||=`, `&&=`. Синтаксическая ошибка в
// главном чанке = БЕЛЫЙ ЭКРАН при запуске, без падения и без крэш-маркера в
// logcat: приёмка на новом WebView этого не видит вообще.
//
// ЧТО БЫЛО. В sfera/vite.config.js стоял build.target = 'es2022' (наследие
// десктопной сборки), и в бандле 29.12.2026 было 329 вхождений `?.` и 290 `??`
// (t_cca47c2c — у Vault та же дыра закрыта 12.11: target 'es2018' + этот гейт).
//
// ПОЧЕМУ РАЗБОР, А НЕ ГРЕП. `?.` и `??` встречаются в СТРОКАХ и регулярках
// легально, а `a??b` без пробелов грепом не отличить от `a ?? b` в шаблоне.
// Гейт, который ловит текст, врёт в обе стороны: пропускает реальный синтаксис
// внутри минифицированной строки и валит законный бандл из-за сообщения об
// ошибке. Поэтому бандл РАЗБИРАЕТСЯ (@babel/parser, он уже в дереве через
// @vitejs/plugin-vue) и ищутся УЗЛЫ: OptionalMemberExpression,
// OptionalCallExpression, LogicalExpression/AssignmentExpression с ??/||=/&&=,
// BigInt-литералы, top-level await. Это ровно то, чего нет в ES2018.
//
// ЗАПУСК:
//   node scripts/es-target-gate.mjs             # проверить dist/
//   node scripts/es-target-gate.mjs --dir DIR   # проверить другой каталог
//   node scripts/es-target-gate.mjs --selftest  # проверить сам гейт (без dist)
// Код возврата 1 = в бандле синтаксис новее ES2018, сборку на телефон не давать.
import { readdirSync, statSync, existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const parser = require('@babel/parser');

const HERE = import.meta.dirname;                  // sfera/scripts
const SFERA = path.resolve(HERE, '..');            // sfera
const argDir = process.argv.indexOf('--dir');
const DIST = argDir > -1 ? path.resolve(process.argv[argDir + 1]) : path.join(SFERA, 'dist');
const SELFTEST = process.argv.includes('--selftest');

// Узлы, которых нет в ES2018. Имя узла -> как называть человеку.
const BANNED_NODES = new Map([
  ['OptionalMemberExpression', '?. (optional chaining)'],
  ['OptionalCallExpression', '?.() (optional call)'],
  ['BigIntLiteral', 'BigInt-литерал (ES2020)'],
]);

// Операторы, которых нет в ES2018. `??` — ES2020, присваивания `??=`/`||=`/`&&=` —
// ES2021; для WebView разница не важна (не разбирает ни то, ни другое), но в
// отчёте пусть стоит правильная версия.
const BANNED_OPERATORS = new Map([
  ['??', 'ES2020'],
  ['??=', 'ES2021'],
  ['||=', 'ES2021'],
  ['&&=', 'ES2021'],
]);

// Обход дерева без рекурсии по служебным полям (loc/start/end/extra). inFn —
// мы внутри функции или метода: await там разрешён в ES2017, а ВНЕ функции это
// top-level await (ES2022) — его старый WebView тоже не разбирает, а vite его
// не транспилирует, а только предупреждает «Top-level await is not available...»
// в лог сборки, который никто не читает.
const FN_TYPES = /Function|ArrowFunction|Method/;

function walk(node, visit, inFn = false) {
  if (!node || typeof node !== 'object') return;
  if (Array.isArray(node)) {
    for (const item of node) walk(item, visit, inFn);
    return;
  }
  const isFn = FN_TYPES.test(node.type || '');
  if (typeof node.type === 'string') visit(node, inFn);
  for (const key of Object.keys(node)) {
    if (key === 'loc' || key === 'start' || key === 'end' || key === 'range' || key === 'extra') continue;
    walk(node[key], visit, inFn || isFn);
  }
}

// -> массив { line, what } для одного JS-файла.
function scan(code) {
  const findings = [];
  let ast;
  try {
    ast = parser.parse(code, { sourceType: 'module', errorRecovery: false });
  } catch (e) {
    findings.push({ line: 0, what: `не разбирается: ${e.message}` });
    return findings;
  }
  walk(ast.program, (node, inFn) => {
    const banned = BANNED_NODES.get(node.type);
    if (banned) {
      findings.push({ line: node.loc?.start.line ?? 0, what: banned });
      return;
    }
    if (node.type === 'AwaitExpression' && !inFn) {
      findings.push({ line: node.loc?.start.line ?? 0, what: 'top-level await (ES2022)' });
      return;
    }
    if ((node.type === 'LogicalExpression' || node.type === 'AssignmentExpression')
        && BANNED_OPERATORS.has(node.operator)) {
      const ver = BANNED_OPERATORS.get(node.operator);
      findings.push({ line: node.loc?.start.line ?? 0, what: `${node.operator} (${ver})` });
    }
  });
  return findings;
}

if (SELFTEST) {
  const cases = [
    ['const a = x?.y;', true, '?.'],
    ['const a = f?.();', true, '?.()'],
    ['const a = x ?? y;', true, '??'],
    ['x ??= 1;', true, '??='],
    ['x ||= 1;', true, '||='],
    ['x &&= 1;', true, '&&='],
    ['const a = 10n;', true, 'BigInt'],
    ['await p;', true, 'top-level await'],
    ['const a = { ...x, b: 1 }; const c = x?.toString();', true, '?.'],
    ['const s = "текст со знаком ?. и ?? в строке";', false, ''],
    ['async function f() { return await g(); }', false, ''],
    ['const a = x ? .5 : 1;', false, ''],
  ];
  let bad = 0;
  for (const [code, expectBanned, needle] of cases) {
    const got = scan(code);
    const ok = expectBanned
      ? got.length > 0 && (!needle || got.some((f) => f.what.includes(needle)))
      : got.length === 0;
    if (!ok) {
      bad += 1;
      console.error(`✗ selftest: ${JSON.stringify(code)} -> ${got.map((f) => f.what).join(', ') || 'пусто'}`);
    }
  }
  if (bad > 0) {
    console.error(`✗ ES-цель selftest: ${bad} из ${cases.length} не прошли`);
    process.exit(1);
  }
  console.log(`ES-цель selftest: ${cases.length} случаев, гейт ловит запрещённый синтаксис и не ловит строки`);
  process.exit(0);
}

if (!existsSync(DIST)) {
  console.error(`✗ нет каталога сборки: ${DIST}`);
  console.error('  сначала собери фронт: npm run build (или vite build)');
  process.exit(1);
}

function collectBundles(dir, out) {
  for (const name of readdirSync(dir)) {
    const full = path.join(dir, name);
    const st = statSync(full);
    if (st.isDirectory()) collectBundles(full, out);
    else if (name.endsWith('.js')) out.push(full);
  }
  return out;
}

const files = collectBundles(DIST, []).sort();
if (files.length === 0) {
  console.error(`✗ в ${DIST} нет .js — сборка пустая, мерить нечего`);
  process.exit(1);
}

const findings = [];
for (const file of files) {
  const code = readFileSync(file, 'utf8');
  for (const f of scan(code)) findings.push({ ...f, file });
}

const rel = (f) => path.relative(SFERA, f);

if (findings.length > 0) {
  console.error('✗ ES-цель: в бандле Sfera синтаксис новее ES2018 — на Android 7-9 будет БЕЛЫЙ ЭКРАН');
  const byFile = new Map();
  for (const f of findings) {
    const key = rel(f.file);
    if (!byFile.has(key)) byFile.set(key, []);
    byFile.get(key).push(f);
  }
  for (const [file, items] of byFile) {
    const kinds = [...new Set(items.map((i) => i.what))].join(', ');
    console.error(`  ${file}: ${items.length} — ${kinds}`);
  }
  console.error('');
  console.error("  чинится в sfera/vite.config.js: build.target = 'es2018'");
  console.error('  (это не стиль: minSdk = 24, системный WebView на Android 7-9 — Chrome 50-80)');
  process.exit(1);
}

console.log(`ES-цель Sfera: ${files.length} файлов бандла разобраны, синтаксиса новее ES2018 нет`);
