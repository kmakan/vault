// Node-смоук root-примитива avatar-service.js:
// компоненты не импортируют api напрямую — только этот адаптер.
import { writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';
import { prepareModuleCopy } from './smoke-imports.mjs';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/avatar-service-smoke-mocks';
mkdirSync(MOCKS, { recursive: true });

const calls = [];
let failUpload = false;
let failDelete = false;
writeFileSync(MOCKS + '/api.js', `
const st = globalThis.__avatarSmoke;
export default {
  getAvatar: async (email) => { st.calls.push(['get', email]); return 'stored:' + email; },
  setAvatar: async (email, data) => { st.calls.push(['set', email, data]); },
  uploadAvatar: async (email, data) => {
    st.calls.push(['upload', email, data]);
    if (st.failUpload) throw new Error('sync down');
  },
  removeAvatar: async (email) => { st.calls.push(['remove', email]); },
  uploadGroupAvatar: async (id, data) => {
    st.calls.push(['uploadGroup', id, data]);
    if (st.failGroupUpload) throw new Error('group sync down');
  },
  deleteAvatar: async (email) => {
    st.calls.push(['delete', email]);
    if (st.failDelete) throw new Error('delete down');
  },
};
export const db = {
  kvGet: async (ns, k) => { st.calls.push(['kvGet', ns, k]); return 'stored-group-avatar'; },
  kvSet: async (ns, k, v) => { st.calls.push(['kvSet', ns, k, v]); },
};
`);
globalThis.__avatarSmoke = { calls, failUpload, failDelete };

prepareModuleCopy(
  ROOT + '/src/avatar-service.js',
  MOCKS + '/avatar-service.mjs',
  { './api.js': 'api.js' },
  MOCKS,
);
const A = await import(MOCKS + '/avatar-service.mjs');

let pass = 0, fail = 0;
const check = (name, cond) => {
  if (cond) { pass++; console.log('  ✓ ' + name); }
  else { fail++; console.log('  ✗ ' + name); }
};
const reset = () => { calls.length = 0; globalThis.__avatarSmoke.failUpload = false; globalThis.__avatarSmoke.failDelete = false; globalThis.__avatarSmoke.failGroupUpload = false; };

console.log('\navatar-service');

{
  reset();
  const r = await A.getStoredAvatar('a@x.ru');
  check('getStoredAvatar читает локальный кэш через api', r === 'stored:a@x.ru');
  check('getStoredAvatar передал email', calls.length === 1 && calls[0][0] === 'get' && calls[0][1] === 'a@x.ru');
}

{
  reset();
  await A.saveAvatar('a@x.ru', 'data:image/png;base64,AAA');
  check('saveAvatar пишет в kv_store', calls.some((c) => c[0] === 'set' && c[1] === 'a@x.ru' && c[2] === 'data:image/png;base64,AAA'));
  check('saveAvatar синхронизирует на сервер', calls.some((c) => c[0] === 'upload' && c[1] === 'a@x.ru'));
}

{
  reset();
  globalThis.__avatarSmoke.failUpload = true;
  let threw = false;
  try { await A.saveAvatar('a@x.ru', 'data:image/png;base64,BBB'); } catch (e) { threw = true; }
  check('ошибка синхронизации не роняет сохранение', !threw);
  check('локальная запись всё равно выполнена', calls.some((c) => c[0] === 'set'));
}

{
  reset();
  await A.removeAvatar('a@x.ru');
  check('removeAvatar удаляет локально', calls.some((c) => c[0] === 'remove' && c[1] === 'a@x.ru'));
  check('removeAvatar просит удалить на сервере', calls.some((c) => c[0] === 'delete' && c[1] === 'a@x.ru'));
}

{
  reset();
  globalThis.__avatarSmoke.failDelete = true;
  let threw = false;
  try { await A.removeAvatar('a@x.ru'); } catch (e) { threw = true; }
  check('ошибка удаления на сервере не роняет removeAvatar', !threw);
}

{
  reset();
  const r = await A.getStoredGroupAvatar('G1');
  check('getStoredGroupAvatar читает kv_store', r === 'stored-group-avatar');
  check('getStoredGroupAvatar ключ group-avatar:G1', calls.length === 1 && calls[0][0] === 'kvGet' && calls[0][2] === 'group-avatar:G1');
}

{
  reset();
  await A.saveGroupAvatar('G1', 'data:image/jpeg;base64,GGG');
  check('saveGroupAvatar пишет в kv_store', calls.some((c) => c[0] === 'kvSet' && c[2] === 'group-avatar:G1' && c[3] === 'data:image/jpeg;base64,GGG'));
  check('saveGroupAvatar синхронизирует на сервер', calls.some((c) => c[0] === 'uploadGroup' && c[1] === 'G1' && c[2] === 'data:image/jpeg;base64,GGG'));
}

{
  reset();
  globalThis.__avatarSmoke.failGroupUpload = true;
  let threw = false;
  try { await A.saveGroupAvatar('G1', 'data:image/jpeg;base64,HHH'); } catch (e) { threw = true; }
  check('ошибка синхронизации аватара группы не роняет сохранение', !threw);
  check('локальная запись аватара группы всё равно выполнена', calls.some((c) => c[0] === 'kvSet'));
}

console.log('\n=== ИТОГО: ' + pass + ' pass, ' + fail + ' fail ===');
process.exit(fail ? 1 : 0);
