// Node-смоук features/local-store.js — курсоры и отметки «прочитано».
// Владельцы: email — session-store (мок), db — api.js (мок), localStorage —
// глобальный (подделка в тесте). Курсоры-кэш — состояние модуля.
import { writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';
import { prepareModuleCopy } from './smoke-imports.mjs';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/local-store-smoke-mocks';
mkdirSync(MOCKS, { recursive: true });

writeFileSync(MOCKS + '/api.js',
  'export const db = { cursorsSave: (acc, data) => { if (globalThis.__lsThrow) throw new Error("sqlite недоступен"); globalThis.__cursorsSaved = [acc, data]; } };\nexport default { db };\n');
writeFileSync(MOCKS + '/session-store.js',
  'export const sessionStore = { getCurrentEmail: () => globalThis.__lsEmail || "" };\n');
prepareModuleCopy(
  ROOT + '/src/features/local-store.js',
  MOCKS + '/local-store.mjs',
  { '../api.js': 'api.js', './session-store.js': 'session-store.js', '../session-state.js': 'session-store.js' },
  MOCKS,
);
const L = await import(MOCKS + '/local-store.mjs');

let pass = 0, fail = 0;
function check(name, cond, extra) {
  if (cond) { pass++; console.log('  ✓ ' + name); }
  else { fail++; console.log('  ✗ ' + name + (extra !== undefined ? ' — ' + JSON.stringify(extra) : '')); }
}
function makeStorage() {
  const m = new Map();
  return { m, getItem: (k) => (m.has(k) ? m.get(k) : null), setItem: (k, v) => { m.set(k, String(v)); } };
}
function reset() {
  globalThis.__lsEmail = 'me@x.ru';
  globalThis.__cursorsSaved = null;
  globalThis.__lsThrow = false;
  globalThis.localStorage = makeStorage();
  L.setCursorsCache({});
}

// ── Ключ отметок «прочитано» ───────────────────────────────────────────
{
  reset();
  check('ключ отметок — на аккаунт', L.readsSentStorageKey() === 'vault-reads-sent-me@x.ru', L.readsSentStorageKey());
  globalThis.__lsEmail = '';
  check('без адреса ключ не ломается', L.readsSentStorageKey() === 'vault-reads-sent-anon');
}

// ── Курсоры ────────────────────────────────────────────────────────────
{
  reset();
  check('без кэша курсоры — пустой объект', JSON.stringify(L.loadCursors('acc')) === '{}');
}
{
  reset();
  L.saveCursors('acc', { inbox: 'uid-1' });
  check('курсоры сохранены в кэш', L.loadCursors('acc').inbox === 'uid-1', L.loadCursors('acc'));
  check('курсоры записаны в sqlite',
    globalThis.__cursorsSaved && globalThis.__cursorsSaved[0] === 'acc' && globalThis.__cursorsSaved[1] === '{"inbox":"uid-1"}',
    globalThis.__cursorsSaved);
  check('прочитанные курсоры = сохранённые', L.loadCursors('acc').inbox === 'uid-1');
}
{
  reset();
  L.saveCursors('acc', {});
  check('пустые курсоры не пишутся (и не затирают сохранённые)',
    globalThis.__cursorsSaved === null && JSON.stringify(L.loadCursors('acc')) === '{}', globalThis.__cursorsSaved);
}
{
  reset();
  globalThis.__lsThrow = true;
  let threw = false;
  try { L.saveCursors('acc', { a: 1 }); } catch (e) { threw = true; }
  check('ошибка sqlite не пробрасывается наружу', threw === false, threw);
}

// ── Отметки «прочитано» ────────────────────────────────────────────────
{
  reset();
  check('без записанных отметок — пустой объект', JSON.stringify(L.loadSentReads()) === '{}');
  L.saveSentReads({ 'msg-1': 1700000000 });
  check('отметки записаны в localStorage',
    globalThis.localStorage.getItem('vault-reads-sent-me@x.ru') === '{"msg-1":1700000000}',
    globalThis.localStorage.getItem('vault-reads-sent-me@x.ru'));
  check('отметки прочитаны обратно', L.loadSentReads()['msg-1'] === 1700000000);
}
{
  reset();
  globalThis.localStorage.setItem('vault-reads-sent-me@x.ru', '{бито');
  let brokenReads = null, brokenThrew = null;
  try { brokenReads = L.loadSentReads(); } catch (e) { brokenThrew = e; }
  check('битые отметки → пустой объект, без исключения',
    brokenThrew === null && JSON.stringify(brokenReads) === '{}',
    brokenThrew ? String(brokenThrew.message) : brokenReads);
}
{
  reset();
  L.saveSentReads({ x: 1 });
  globalThis.__lsEmail = 'other@x.ru';
  check('у другого аккаунта — свои отметки (не чужие)', JSON.stringify(L.loadSentReads()) === '{}', L.loadSentReads());
}
{
  reset();
  delete globalThis.localStorage;
  check('без localStorage чтение → пустой объект', JSON.stringify(L.loadSentReads()) === '{}');
  let threw = false;
  try { L.saveSentReads({ x: 1 }); } catch (e) { threw = true; }
  check('без localStorage запись — тихий no-op', threw === false, threw);
}

console.log('\n=== ИТОГ: ' + pass + ' pass, ' + fail + ' fail ===');
process.exit(fail ? 1 : 0);
