// Смоук прав апплетов (M3.3). Гейт feature-coverage требует смоук на каждый
// файл в src/features, и здесь проверяется именно обёртка: какие команды уходят
// в Rust, что отсекается до IPC и как формируются подписи прав.
//
// Тест на ДЕФЕКТ: если обёртка начнёт «решать» за ядро (например, фильтровать
// права по своему списку) или потеряет аргументы, интерфейс покажет одно, а
// Rust запишет другое — это ловится здесь, без запуска приложения.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/applet-permissions-smoke-mocks';
mkdirSync(MOCKS, { recursive: true });

writeFileSync(
  path.join(MOCKS, 'core-mock.mjs'),
  `export const calls = [];
export async function invoke(cmd, args) {
  calls.push({ cmd, args });
  if (cmd === 'applet_permissions_status') {
    return { id: args.id, version: 1, requested: ['chat.send'], granted: [], missing: ['chat.send'], unused: [] };
  }
  if (cmd === 'applet_permissions_grant') {
    return { id: args.id, version: 1, requested: args.perms, granted: args.perms, missing: [], unused: [] };
  }
  if (cmd === 'applet_permissions_revoke') {
    return { id: args.id, version: 1, requested: ['chat.send'], granted: [], missing: ['chat.send'], unused: [] };
  }
  if (cmd === 'applet_is_paid') {
    return args.id === 'vault.free';
  }
  return null;
}
`,
);

// Копия модуля с подменённым импортом Tauri: иначе invoke уйдёт в реальный IPC.
writeFileSync(
  path.join(MOCKS, 'applet-permissions.mjs'),
  readFileSync(path.join(ROOT, 'src', 'features', 'applet-permissions.js'), 'utf8')
    .replaceAll("from '@tauri-apps/api/core'", "from './core-mock.mjs'")
    // Модуль кодов ошибок берём настоящий: он без зависимостей, и проверять надо
    // именно его, а не копию (копия из /tmp не нашла бы ../lib/errors.js).
    .replaceAll("from '../lib/errors.js'", `from "${ROOT}/src/lib/errors.js"`),
);

const P = await import(path.join(MOCKS, 'applet-permissions.mjs'));
const core = await import(path.join(MOCKS, 'core-mock.mjs'));

let pass = 0;
let fail = 0;
const ok = (name, cond, extra = '') => {
  if (cond) {
    pass++;
    console.log('  ✓', name);
  } else {
    fail++;
    console.log('  ✗ ПРОВАЛ:', name, extra);
  }
};

console.log('\nM3.3 · права апплетов: обёртки над Rust');

// ── статус: команда и аргумент ─────────────────────────────────────────
core.calls.length = 0;
const st = await P.permissionStatus('vault.polls');
const statusCall = core.calls[0];
ok('статус идёт командой applet_permissions_status', statusCall?.cmd === 'applet_permissions_status');
ok('в статус передаётся id апплета', statusCall?.args?.id === 'vault.polls');
ok('статус возвращается как есть', st?.missing?.[0] === 'chat.send');

// ── выдача: массив прав доходит целиком, без фильтрации в JS ───────────
core.calls.length = 0;
const granted = await P.grantPermissions('vault.polls', ['chat.send', 'links.open']);
const grantCall = core.calls[0];
ok('выдача идёт командой applet_permissions_grant', grantCall?.cmd === 'applet_permissions_grant');
ok(
  'все запрошенные права доходят до Rust',
  JSON.stringify(grantCall?.args?.perms) === JSON.stringify(['chat.send', 'links.open']),
  JSON.stringify(grantCall?.args),
);
ok('ответ ядра не переписывается в JS', granted?.missing?.length === 0);

// ── пустой список прав: отказ ДО IPC ───────────────────────────────────
core.calls.length = 0;
let threw = '';
try {
  await P.grantPermissions('vault.polls', []);
} catch (e) {
  threw = String(e);
}
ok('пустой список прав отклоняется до IPC', core.calls.length === 0 && threw.length > 0, threw);

// ── отзыв ─────────────────────────────────────────────────────────────
core.calls.length = 0;
await P.revokePermissions('vault.polls');
ok('отзыв идёт командой applet_permissions_revoke', core.calls[0]?.cmd === 'applet_permissions_revoke');
ok('отзыв передаёт id', core.calls[0]?.args?.id === 'vault.polls');

// ── без id не дёргаем Rust ────────────────────────────────────────────
core.calls.length = 0;
let noId = 0;
for (const fn of [P.permissionStatus, P.grantPermissions, P.revokePermissions]) {
  try {
    await fn('', ['chat.send']);
  } catch {
    noId++;
  }
}
ok('без id все три функции отказывают локально', noId === 3 && core.calls.length === 0);

// ── оплата запуска (M3.5): панель спрашивает ядро, а не решает сама ────
core.calls.length = 0;
const freePaid = await P.isAppletPaid('vault.free');
const paidCall = core.calls[0];
ok('оплата спрашивается командой applet_is_paid', paidCall?.cmd === 'applet_is_paid');
ok('в оплату передаётся id апплета', paidCall?.args?.id === 'vault.free');
ok('бесплатный апплет приходит как оплаченный', freePaid === true);
const paidApp = await P.isAppletPaid('vault.paid');
ok('платный без покупки — не оплачен', paidApp === false);

core.calls.length = 0;
let paidNoId = 0;
try {
  await P.isAppletPaid('');
} catch {
  paidNoId++;
}
ok('оплата без id не дёргает Rust', paidNoId === 1 && core.calls.length === 0);

// ── подписи прав: известные переведены, неизвестное не теряется ────────
// Подпись приходит из локалей: логика отдаёт машинное имя, интерфейс переводит.
// Проверяем оба шага — иначе русский текст вернётся в логику незаметно.
const tStub = (key) => (key === 'perm_chat_send' ? 'отправка сообщений в чат' : key);
ok('право переводится через локаль', P.permissionLabelWith('chat.send', tStub) === 'отправка сообщений в чат');
ok('без перевода машинное имя не теряется', P.permissionLabel('chat.send') === 'chat.send');
ok('неизвестное право показывается как есть', P.permissionLabel('custom.x') === 'custom.x');

console.log(`\n=== ИТОГ: ${pass} pass, ${fail} fail ===`);
process.exit(fail === 0 ? 0 : 1);
