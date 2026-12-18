// Node-смоук root-адаптера email-accounts-service.js.
import { writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';
import { prepareModuleCopy } from './smoke-imports.mjs';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/email-accounts-service-smoke-mocks';
mkdirSync(MOCKS, { recursive: true });
writeFileSync(MOCKS + '/api.js', `
const st = globalThis.__emailAccountsSmoke;
export default {
  getEmailAccounts: async () => { st.calls.push(['list']); return [{ id: 'a1' }]; },
  createEmailAccount: async (form) => { st.calls.push(['create', form]); return { id: 'a2' }; },
  deleteEmailAccount: async (id) => { st.calls.push(['delete', id]); },
  sendEmail: async (accountId, payload) => { st.calls.push(['send', accountId, payload]); return { ok: true }; },
};
`);
globalThis.__emailAccountsSmoke = { calls: [] };
prepareModuleCopy(ROOT + '/src/email-accounts-service.js', MOCKS + '/email-accounts-service.mjs', { './api.js': 'api.js' }, MOCKS);
const S = await import(MOCKS + '/email-accounts-service.mjs');

let pass = 0, fail = 0;
const check = (name, cond) => { if (cond) { pass++; console.log('  ✓ ' + name); } else { fail++; console.log('  ✗ ' + name); } };
const calls = globalThis.__emailAccountsSmoke.calls;
const reset = () => { calls.length = 0; };

console.log('\nemail-accounts-service');
{
  reset();
  const list = await S.listEmailAccounts();
  check('listEmailAccounts возвращает список', Array.isArray(list) && list.length === 1 && list[0].id === 'a1');
  check('listEmailAccounts идёт через api', calls.length === 1 && calls[0][0] === 'list');
}
{
  reset();
  const form = { email: 'a@x.ru' };
  const r = await S.createEmailAccount(form);
  check('createEmailAccount передаёт форму', calls.length === 1 && calls[0][0] === 'create' && calls[0][1].email === 'a@x.ru');
  check('createEmailAccount возвращает результат', !!r && r.id === 'a2');
}
{
  reset();
  await S.deleteEmailAccount('a1');
  check('deleteEmailAccount удаляет по id', calls.length === 1 && calls[0][0] === 'delete' && calls[0][1] === 'a1');
}
{
  reset();
  const r = await S.sendEmailFromAccount('acc1', { to: 'b@x.ru', subject: 'S', body: 'B' });
  check('sendEmailFromAccount передаёт accountId и payload', calls.length === 1 && calls[0][0] === 'send' && calls[0][1] === 'acc1' && calls[0][2].to === 'b@x.ru');
  check('sendEmailFromAccount возвращает результат', !!r && r.ok === true);
}

console.log('\n=== ИТОГО: ' + pass + ' pass, ' + fail + ' fail ===');
process.exit(fail ? 1 : 0);
