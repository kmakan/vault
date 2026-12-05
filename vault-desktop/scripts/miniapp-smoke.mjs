// Смоук фичи конвертов мини-приложений (M3.2). Гейт feature-coverage требует
// смоук на каждый файл в src/features, поэтому проверяется именно обёртка:
// какие аргументы уходят в мост и что возвращается наружу.
//
// Тест на ДЕФЕКТ: если имя аргумента поедет (Tauri ждёт camelCase), ядро
// получит пустое поле и отклонит конверт на приёме — то есть апплет «отправился»,
// но ни у кого не открылся. Ловится здесь, без запуска приложения.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/miniapp-smoke-mocks';
mkdirSync(MOCKS, { recursive: true });

writeFileSync(
  path.join(MOCKS, 'core-mock.mjs'),
  `export const calls = [];
export async function invoke(cmd, args) {
  calls.push({ cmd, args });
  if (cmd === 'applets_meta_of_zip') {
    return { id: 'vault.polls', name: 'Голосовалка', version: '1.0.0', entry: 'index.html', sha256: 'a'.repeat(64), size: 3184 };
  }
  if (cmd === 'vault_miniapp_build_meta') return '{"ok":true}';
  if (cmd === 'vault_miniapp_should_apply') return true;
  if (cmd === 'vault_miniapp_is_message') return args.msgType === 'miniapp';
  if (cmd === 'vault_miniapp_is_acceptable_update') return true;
  if (cmd === 'vault_miniapp_sha256') return 'b'.repeat(64);
  if (cmd === 'applets_export_zip') return Buffer.from([80, 75, 3, 4, 9]).toString('base64');
  if (cmd === 'vault_miniapp_build_package') return '{"vault_miniapp":1}';
  return { applet_id: 'vault.polls', rev: 2 };
}
`,
);

writeFileSync(
  path.join(MOCKS, 'miniapp.mjs'),
  readFileSync(path.join(ROOT, 'src', 'features', 'miniapp.js'), 'utf8').replaceAll(
    "from '@tauri-apps/api/core'",
    "from './core-mock.mjs'",
  ),
);

const M = await import(path.join(MOCKS, 'miniapp.mjs'));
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

function fakeFile(name, bytes) {
  return {
    name,
    size: bytes.length,
    async arrayBuffer() {
      return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
    },
  };
}

console.log('\nM3.2 · конверты мини-приложений: обёртки над ядром');

// ── лимит пакета режется до IPC ───────────────────────────────────────
core.calls.length = 0;
let err = '';
try {
  await M.metaFromZip(fakeFile('big.zip', new Uint8Array(M.MAX_PACKAGE_BYTES + 1)));
} catch (e) {
  err = String(e.message || e);
}
ok('пакет больше 2 МиБ отклонён', err.includes('2 МиБ'), `получили: ${err}`);
ok('при отказе по размеру мост не звали', core.calls.length === 0);

// ── метаданные берутся из Rust ────────────────────────────────────────
const payload = new Uint8Array([0, 1, 127, 128, 255]);
core.calls.length = 0;
const meta = await M.metaFromZip(fakeFile('polls.zip', payload));
ok('metaFromZip вернул метаданные', meta && meta.id === 'vault.polls');
const call = core.calls[0];
ok('вызван applets_meta_of_zip', call && call.cmd === 'applets_meta_of_zip');
const decoded = call ? Buffer.from(call.args.dataB64, 'base64') : Buffer.alloc(0);
ok(
  'base64 передаёт байты без искажений',
  decoded.length === payload.length && payload.every((b, i) => decoded[i] === b),
);

// ── имена аргументов моста (camelCase!) ───────────────────────────────
core.calls.length = 0;
await M.buildMeta({ id: 'vault.polls' });
ok('buildMeta передаёт metaJson', core.calls[0]?.args?.metaJson === '{"id":"vault.polls"}');

core.calls.length = 0;
await M.buildState('vault.polls', 3, { votes: 1 });
ok(
  'buildState передаёт appletId/rev/state',
  core.calls[0]?.args?.appletId === 'vault.polls' &&
    core.calls[0]?.args?.rev === 3 &&
    core.calls[0]?.args?.state?.votes === 1,
  JSON.stringify(core.calls[0] || {}),
);

core.calls.length = 0;
await M.shouldApplyState(null, 2);
ok('shouldApplyState: null уходит как null, не как 0', core.calls[0]?.args?.currentRev === null);
core.calls.length = 0;
await M.shouldApplyState('5', '6');
ok(
  'shouldApplyState приводит строки к числам',
  core.calls[0]?.args?.currentRev === 5 && core.calls[0]?.args?.incomingRev === 6,
  JSON.stringify(core.calls[0]?.args || {}),
);

core.calls.length = 0;
await M.isAppletMessage('miniapp');
ok('isAppletMessage передаёт msgType', core.calls[0]?.args?.msgType === 'miniapp');
core.calls.length = 0;
let threw = false;
try {
  await M.isAppletMessage(undefined);
} catch (e) {
  threw = true;
}
ok('isAppletMessage: пустой тип не падает', !threw && core.calls[0]?.args?.msgType === '');

core.calls.length = 0;
await M.isAcceptableUpdate('vault.polls', '1.0.0', { id: 'vault.polls', version: '1.1.0' });
ok(
  'isAcceptableUpdate передаёт установленную версию и metaJson',
  core.calls[0]?.args?.installedVersion === '1.0.0' &&
    String(core.calls[0]?.args?.metaJson).includes('1.1.0'),
);

// ── тело конверта: обычный путь и download-on-demand ─────────────────
core.calls.length = 0;
const builder = M.packagePayloadBuilder({ id: 'vault.polls', version: '1.0.0' });
await builder({ base64: 'AAAA', useDod: false, dodMid: '' });
ok(
  'payloadBuilder: данные едут в конверте',
  core.calls[0]?.cmd === 'vault_miniapp_build_package' &&
    core.calls[0]?.args?.dataB64 === 'AAAA' &&
    core.calls[0]?.args?.dod === null,
  JSON.stringify(core.calls[0] || {}),
);

core.calls.length = 0;
const dodBuilder = M.packagePayloadBuilder({ id: 'vault.polls', version: '1.0.0' });
await dodBuilder({ base64: 'AAAA', useDod: true, dodMid: '<mid@x>' });
ok(
  'payloadBuilder: при DoD данные не едут, едет ссылка',
  core.calls[0]?.args?.dataB64 === null && core.calls[0]?.args?.dod === '<mid@x>',
  JSON.stringify(core.calls[0] || {}),
);

// ── экспорт установленного апплета в файл ────────────────────────────
const exported = await M.exportPackageFile('vault.polls', '1.0.0');
ok('exportPackageFile вернул File', exported.file instanceof File, String(exported.file));
ok('имя файла содержит id и версию', exported.file.name === 'vault.polls-1.0.0.zip');
ok('метаданные посчитаны из архива', exported.meta && exported.meta.id === 'vault.polls');

// ── константы совпадают с ядром ───────────────────────────────────────
ok('MINIAPP_TYPE = miniapp', M.MINIAPP_TYPE === 'miniapp');
ok('MINIAPP_UPDATE_TYPE = miniapp_update', M.MINIAPP_UPDATE_TYPE === 'miniapp_update');
ok('лимит состояния 64 КиБ', M.MAX_STATE_BYTES === 65536);

console.log(`\nитог: ${pass} прошло, ${fail} провалено`);
if (fail > 0) process.exit(1);
