// Гейт контракта «App.vue deps-фабрика ↔ features-функция».
//
// ЗАЧЕМ. Фича читает deps.X, а объект-фабрика в App.vue может не иметь X —
// JS молча отдаёт undefined, и функция «работает» без части эффекта
// (так были потеряны cryptoReady в presence и channelById/noteChannel* в channels
// при дублях computed-ключей, а requestGroupAvatarHeal не доезжал до loadGroups).
// Гейт статически сверяет: если App.vue вызывает `Feature.fn(..., this.xxxDeps, ...)`,
// то все прямые `param.X` внутри fn обязаны быть ключами фабрики xxxDeps.
//
// ОГРАНИЧЕНИЕ: проверяются прямые чтения deps.X в теле вызванной функции;
// цепочки через вспомогательные функции и объекты-посредники не трассируются.
import { readFileSync, existsSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const APP = path.join(ROOT, 'src', 'App.vue');

function stripComments(src) {
  let out = '';
  for (let i = 0; i < src.length;) {
    const c = src[i], n = src[i + 1];
    if (c === '/' && n === '/') { while (i < src.length && src[i] !== '\n') i++; continue; }
    if (c === '/' && n === '*') { i += 2; while (i < src.length && !(src[i] === '*' && src[i + 1] === '/')) i++; i += 2; continue; }
    if (c === "'" || c === '"' || c === '`') {
      const q = c; out += c; i++;
      while (i < src.length) {
        const ch = src[i]; out += ch; i++;
        if (ch === '\\') { if (i < src.length) { out += src[i]; i++; } continue; }
        if (ch === q) break;
      }
      continue;
    }
    out += c; i++;
  }
  return out;
}

const appSrc = readFileSync(APP, 'utf8');
const alias = new Map();
for (const m of appSrc.matchAll(/import \* as (\w+) from '\.\/(?:features\/)?([\w/.-]+\.js)';/g)) {
  alias.set(m[1], m[0].includes('/features/') ? 'features/' + m[2] : m[2]);
}

// 1) Фабрики *Deps в computed App.vue: имя → множество ключей объекта.
const lines = appSrc.split('\n');
const cs = lines.findIndex((l) => l.trim() === 'computed: {');
const ws = lines.findIndex((l, i) => i > cs && /^ {2}(watch|methods|created|mounted):/.test(l));
const factories = new Map();
for (let i = cs + 1; i >= 0 && i < ws;) {
  const m = /^ {4}([A-Za-z_$][\w$]*Deps)\(\)\s*\{/.exec(lines[i]);
  if (!m) { i++; continue; }
  const name = m[1];
  let depth = 0, started = false, j = i;
  const buf = [];
  for (; j < ws; j++) {
    buf.push(lines[j]);
    depth += (lines[j].match(/\{/g) || []).length - (lines[j].match(/\}/g) || []).length;
    if (lines[j].includes('{')) started = true;
    if (started && depth <= 0) break;
  }
  const body = buf.join('\n');
  const keys = new Set();
  for (const km of body.matchAll(/^ {8}([A-Za-z_$][\w$]*)\s*[:,]/gm)) keys.add(km[1]);
  factories.set(name, keys);
  i = j + 1;
}

// 2) Экспортированные функции фич: params + прямые обращения param.X.
function featureFunctions(relFile) {
  const file = path.join(ROOT, 'src', relFile);
  if (!existsSync(file)) return new Map();
  const src = stripComments(readFileSync(file, 'utf8'));
  const ls = src.split('\n');
  const map = new Map();
  for (let i = 0; i < ls.length; i++) {
    const m = /^export\s+(?:async\s+)?function\s+([A-Za-z_$][\w$]*)\s*\(([^)]*)\)\s*\{/.exec(ls[i]);
    if (!m) continue;
    const fn = m[1];
    const params = m[2].split(',').map((p) => p.trim().replace(/=.*$/, '').trim()).filter(Boolean);
    let depth = 0, started = false, j = i;
    const buf = [];
    for (; j < ls.length; j++) {
      buf.push(ls[j]);
      depth += (ls[j].match(/\{/g) || []).length - (ls[j].match(/\}/g) || []).length;
      if (ls[j].includes('{')) started = true;
      if (started && depth <= 0) break;
    }
    map.set(fn, { params, body: buf.join('\n'), line: i + 1 });
    i = j;
  }
  return map;
}

const fcache = new Map();
const problems = [];
let checked = 0;

// 3) Вызовы Feature.fn(..., this.xxxDeps, ...) в App.vue.
const callRe = /return\s+(\w+)\.(\w+)\(([^;\n]*)\)/g;
for (const m of appSrc.matchAll(callRe)) {
  const a = m[1], fn = m[2], args = m[3];
  if (!alias.has(a)) continue;
  if (!/this\.\w*Deps\b/.test(args)) continue;
  const rel = alias.get(a);
  if (!fcache.has(rel)) fcache.set(rel, featureFunctions(rel));
  const info = fcache.get(rel).get(fn);
  if (!info) continue;
  // индекс аргумента с this.xxxDeps (учитываем вложенные скобки/запятые).
  const parts = []; let cur = '', depth = 0;
  for (const ch of args) {
    if ('([{'.includes(ch)) depth++;
    else if (')]}'.includes(ch)) depth--;
    if (ch === ',' && depth === 0) { parts.push(cur); cur = ''; } else cur += ch;
  }
  if (cur.trim()) parts.push(cur);
  const idx = parts.findIndex((p) => /this\.\w*Deps\b/.test(p));
  const dm = idx >= 0 ? /this\.(\w*Deps)\b/.exec(parts[idx]) : null;
  if (!dm || idx >= info.params.length) continue;
  const depsName = dm[1];
  if (!factories.has(depsName)) continue;
  const param = info.params[idx];
  if (!/^(deps|d)$/.test(param)) continue;
  const used = new Set([...info.body.matchAll(new RegExp(`\\b${param}\\.([A-Za-z_$][\\w$]*)`, 'g'))].map((x) => x[1]));
  const keys = factories.get(depsName);
  const missing = [...used].filter((k) => !keys.has(k)).sort();
  checked++;
  if (missing.length) {
    problems.push(`src/${rel}:${info.line} ${fn}() читает ${param}.${missing.join(`, ${param}.`)} — нет в App.vue ${depsName}()`);
  }
}

if (problems.length) {
  console.log(`✗ deps-contract-gate: ${problems.length} проблем(ы) в контракте App.vue ↔ features`);
  for (const p of problems) console.log('  ' + p);
  console.log('\n  Добавь ключ в фабрику *Deps или убери обращение: иначе фича молча получает undefined.');
  process.exit(1);
}
console.log(`✓ deps-contract-gate: ${factories.size} фабрик *Deps, проверено вызовов ${checked} — контракт депсов полон`);
