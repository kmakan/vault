// Гейт: в features/*.rs нет обращений к «ctx» (переменной, которой нет).
//
// ЗАЧЕМ. Массовый рефакторинг «ctx → deps» оставил в presence.js вызовы
// stopHeartbeats(ctx)/sendHeartbeat(ctx). Они были внутри try/catch, поэтому
// ошибка глоталась и heartbeat presence молча не запускался. Гейт ищет
// голый идентификатор ctx в коде фич (вне комментариев и строк) и требует
// заменить его на явный параметр/импорт.
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const DIRS = [path.join(ROOT, 'src'), path.join(ROOT, 'src', 'features')];

function strip(src) {
  let out = '', i = 0;
  while (i < src.length) {
    const c = src[i], n = src[i + 1];
    if (c === '/' && n === '/') { while (i < src.length && src[i] !== '\n') i++; continue; }
    if (c === '/' && n === '*') { i += 2; while (i < src.length && !(src[i] === '*' && src[i + 1] === '/')) i++; i += 2; continue; }
    if (c === "'" || c === '"' || c === '`') {
      const q = c; out += ' ';
      i++;
      while (i < src.length) {
        if (src[i] === '\\') { i += 2; continue; }
        if (src[i] === q) { i++; break; }
        if (src[i] === '\n') out += '\n';
        i++;
      }
      continue;
    }
    out += c; i++;
  }
  return out;
}

const problems = [];
function walk(dir, recurse = true) {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) { if (recurse && e.name === 'features') walk(p, false); continue; }
    if (!e.name.endsWith('.js')) continue;
    const code = strip(readFileSync(p, 'utf8'));
    code.split('\n').forEach((line, idx) => {
      if (/(?<![.\w$])ctx(?![.\w$])/.test(line)) {
        problems.push(`${path.relative(ROOT, p)}:${idx + 1}: обращение к несуществующему ctx — ${line.trim().slice(0, 110)}`);
      }
    });
  }
}
walk(path.join(ROOT, 'src'), false);
walk(path.join(ROOT, 'src', 'features'), false);

if (problems.length) {
  console.log('✗ ctx-undef-gate: ' + problems.length + ' проблем(ы) — голый ctx в features');
  for (const p of problems) console.log('  ' + p);
  console.log('\n  Передай зависимость явным параметром/deps или убери вызов: try/catch глотает ReferenceError.');
  process.exit(1);
}
console.log('✓ ctx-undef-gate: src и features без голого ctx');
