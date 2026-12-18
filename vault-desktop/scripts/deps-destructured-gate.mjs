// Гейт: вызовы Feature.fn(this.xxxDeps) с ДЕСТРУКТУРИРОВАННЫМ контрактом.
import { readFileSync, existsSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const app = readFileSync(path.join(ROOT, 'src', 'App.vue'), 'utf8');

const alias = new Map();
for (const m of app.matchAll(/import \* as (\w+) from '\.\/((?:features\/)?[\w/.-]+\.js)';/g)) {
  alias.set(m[1], m[2]);
}

const lines = app.split(String.fromCharCode(10));
const factories = new Map();
for (let i = 0; i < lines.length; i++) {
  const m = /^    (\w+Deps)\(\)\s*\{/.exec(lines[i]);
  if (!m) continue;
  const name = m[1];
  let depth = 0, started = false, j = i;
  const block = [];
  for (; j < lines.length; j++) {
    const l = lines[j];
    depth += (l.match(/\{/g) || []).length - (l.match(/\}/g) || []).length;
    if (l.includes('{')) started = true;
    block.push(l);
    if (started && depth <= 0) break;
  }
  const keys = new Set();
  for (const k of block.join(String.fromCharCode(10)).matchAll(/([A-Za-z_$][\w$]*)\s*:/g)) keys.add(k[1]);
  factories.set(name, keys);
  i = j;
}

let calls = 0, problems = 0;
for (const m of app.matchAll(/(\w+)\.(\w+)\(\s*this\.(\w+Deps)(?:\(\))?/g)) {
  const mod = m[1], fn = m[2], depsName = m[3];
  const rel = alias.get(mod);
  if (!rel) continue;
  const file = path.join(ROOT, 'src', rel);
  if (!existsSync(file)) continue;
  const src = readFileSync(file, 'utf8');
  const def = new RegExp('export (?:async )?function ' + fn + '\\s*\\(([^)]*)\\)').exec(src);
  if (!def) continue;
  const param = def[1].trim();
  if (!param.startsWith('{')) continue;
  const names = param.slice(1, param.indexOf('}')).split(',').map((x) => x.trim().split(':')[0].split('=')[0].trim()).filter(Boolean);
  calls++;
  const missing = names.filter((n) => !factories.get(depsName)?.has(n));
  if (missing.length) {
    problems++;
    console.error('✗ ' + rel + '::' + fn + ' — в ' + depsName + '() нет ключей: ' + missing.join(', '));
  }
}
// Волна снятия *Deps: современный контракт — Feature.fn(null, ...) с
// default-зависимостями внутри фичи. Считаем такие вызовы, чтобы гейт не
// «ослеп», когда деструктурированных фабричных вызовов не осталось.
let modernCalls = 0;
for (const m of app.matchAll(/(\w+)\.(\w+)\(\s*null\b/g)) {
  const rel = alias.get(m[1]);
  if (!rel) continue;
  const file = path.join(ROOT, 'src', rel);
  if (!existsSync(file)) continue;
  const src = readFileSync(file, 'utf8');
  const fn = new RegExp('export (?:async )?function ' + m[2] + '\\s*\\(').exec(src);
  if (fn) modernCalls++;
}
if (calls === 0 && modernCalls === 0) {
  console.error('✗ deps-destructured-gate: не рассмотрено ни одного вызова (гейт ослеп)');
  process.exit(1);
}
if (problems) {
  console.error('✗ deps-destructured-gate: ' + problems + ' расхождений в ' + calls + ' вызовах');
  process.exit(1);
}
console.log('✓ deps-destructured-gate: ' + calls + ' деструктурированных + ' + modernCalls + ' вызовов с default-зависимостями — расхождений нет');
