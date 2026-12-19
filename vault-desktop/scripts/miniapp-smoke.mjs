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
export let failTrust = false;
export function setTrustFail(v) { failTrust = !!v; }
export async function invoke(cmd, args) {
  calls.push({ cmd, args });
  if (cmd === 'applets_meta_of_zip') {
    return { id: 'vault.polls', name: 'Голосовалка', version: '1.0.0', entry: 'index.html', sha256: 'a'.repeat(64), size: 3184 };
  }
  if (cmd === 'vault_miniapp_build_meta') return '{"ok":true}';
  if (cmd === 'vault_miniapp_build_state_envelope') return '{"vault":1,"type":"miniapp_update"}';
  if (cmd === 'vault_miniapp_build_state') {
    return JSON.stringify({ applet_id: args.appletId, rev: args.rev, state: args.state });
  }
  // Правило ядра: применяем только строго более новую ревизию.
  if (cmd === 'vault_miniapp_should_apply') {
    if (args.currentRev == null) return true;
    return Number(args.incomingRev) > Number(args.currentRev);
  }
  if (cmd === 'vault_miniapp_is_message') return args.msgType === 'miniapp';
  if (cmd === 'vault_miniapp_is_acceptable_update') return true;
  if (cmd === 'vault_miniapp_sha256') return 'b'.repeat(64);
  if (cmd === 'applets_export_zip') return Buffer.from([80, 75, 3, 4, 9]).toString('base64');
  if (cmd === 'vault_miniapp_build_package') return '{"vault_miniapp":1}';
  if (cmd === 'vault_miniapp_build_package_signed') return '{"vault_miniapp":1,"sig":"S","pub":"P"}';
  if (cmd === 'vault_applet_catalog_parse') {
    return { entries: [], publisher: 'p'.repeat(64), publisher_fingerprint: 'pppppppp', trust: 'trusted', updated_ms: 1 };
  }
  if (cmd === 'applets_catalog_keys') return { keys: [], known_authors: [] };
  if (cmd === 'applets_trust_list') return [{ key_hex: 'a'.repeat(64), label: 'Анна', added_ms: 1000 }];
  if (cmd === 'applets_trust_add') return { key_hex: args.keyHex, label: args.label, added_ms: 2000 };
  if (cmd === 'applets_trust_forget') return true;
  if (cmd === 'vault_miniapp_trust') {
    if (failTrust) throw new Error('trust bridge down');
    return { trust: 'self', fingerprint: 'abcd1234' };
  }
  if (cmd === 'vault_miniapp_parse_package') {
    return { vault_miniapp: 1, meta: { id: 'vault.polls', version: '1.0.0' }, name: 'p.zip', mime: 'application/zip', size: 10, data: 'AAAA' };
  }
  return { applet_id: 'vault.polls', rev: 2 };
}
`,
);

// HTTP-мок: ленивый import('@tauri-apps/plugin-http') внутри фичи.
writeFileSync(
  path.join(MOCKS, 'http-mock.mjs'),
  `export const state = { lastUrl: '', text: '{}', bytes: [1, 2, 3], ok: true, status: 200 };
export async function fetch(url) {
  state.lastUrl = url;
  return {
    ok: state.ok,
    status: state.status,
    text: async () => state.text,
    arrayBuffer: async () => new Uint8Array(state.bytes).buffer,
  };
}
`,
);

writeFileSync(
  path.join(MOCKS, 'miniapp-rt.mjs'),
  `export default { sendMessage: async () => {}, sendGroupMessage: async () => {} };
export const db = {};
export const sessionStore = { getCurrentEmail: () => '' };
export const chatStore = { state: {} };
export const uiStore = { tr: (k) => k, toast: () => {} };
export const groupsStore = { state: {} };
export const identityStore = { state: {} };
export const profilesState = { displayName: '' };
export const newMessageId = () => 'id';
export const crypto = { publicKey: '', encryptWithGroupKey: async () => '', encryptVault: async () => '' };
export const api = { sendMessage: async () => {}, sendGroupMessage: async () => {} };
`,
);

writeFileSync(
  path.join(MOCKS, 'miniapp.mjs'),
  readFileSync(path.join(ROOT, 'src', 'features', 'miniapp.js'), 'utf8')
    .replaceAll("from '@tauri-apps/api/core'", "from './core-mock.mjs'")
    .replaceAll("'@tauri-apps/plugin-http'", "'./http-mock.mjs'")
     .replaceAll("from '../lib/errors.js'", 'from "' + ROOT + '/src/lib/errors.js"')
    .replaceAll("from '../api.js'", "from './miniapp-rt.mjs'")
    .replaceAll("from '../crypto.js'", "from './miniapp-rt.mjs'")
    .replaceAll("from '../session-state.js'", "from './miniapp-rt.mjs'")
    .replaceAll("from '../chat-state.js'", "from './miniapp-rt.mjs'")
    .replaceAll("from '../ui-store.js'", "from './miniapp-rt.mjs'")
    .replaceAll("from '../groups-runtime.js'", "from './miniapp-rt.mjs'")
    .replaceAll("from './identity-store.js'", "from './miniapp-rt.mjs'")
    .replaceAll("from '../profiles-runtime.js'", "from './miniapp-rt.mjs'")
    .replaceAll("from '../message-format.js'", "from './miniapp-rt.mjs'"),
);

const M = await import(path.join(MOCKS, 'miniapp.mjs'));
const core = await import(path.join(MOCKS, 'core-mock.mjs'));
const http = await import(path.join(MOCKS, 'http-mock.mjs'));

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
ok('пакет больше 2 МиБ отклонён', err === 'applet.too_big', `получили: ${err}`);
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
  core.calls[0]?.args?.dataB64 === 'AAAA',
  JSON.stringify(core.calls[0] || {}),
);
ok(
  'payloadBuilder подписывает пакет (не просто собирает)',
  core.calls[0]?.cmd === 'vault_miniapp_build_package_signed',
  String(core.calls[0]?.cmd),
);

core.calls.length = 0;
const dodBuilder = M.packagePayloadBuilder({ id: 'vault.polls', version: '1.0.0' });
await dodBuilder({ base64: 'AAAA', useDod: true, dodMid: '<mid@x>' });
ok(
  'payloadBuilder: для апплета данные едут всегда (DoD не применяется)',
  core.calls[0]?.args?.dataB64 === 'AAAA' && core.calls[0]?.args?.dod === undefined,
  JSON.stringify(core.calls[0] || {}),
);

// ── экспорт установленного апплета в файл ────────────────────────────
const exported = await M.exportPackageFile('vault.polls', '1.0.0');
ok('exportPackageFile вернул File', exported.file instanceof File, String(exported.file));
ok('имя файла содержит id и версию', exported.file.name === 'vault.polls-1.0.0.zip');
ok('метаданные посчитаны из архива', exported.meta && exported.meta.id === 'vault.polls');

// ── конверт состояния собирает ядро (ADR-005 R1) ──────────────────────
core.calls.length = 0;
const envText = await M.buildStateEnvelope({
  id: 'm1', text: '{"applet_id":"vault.polls","rev":5,"state":{"v":1}}',
  name: 'Maksim', key: 'pub', ts: 1700000000000,
});
ok('buildStateEnvelope вернул строку конверта', typeof envText === 'string' && envText.length > 0);
ok('сборка конверта ушла в Rust', core.calls[0]?.cmd === 'vault_miniapp_build_state_envelope');
ok(
  'в мост уходят id/text/name/key/ts',
  core.calls[0]?.args?.id === 'm1' &&
    String(core.calls[0]?.args?.text).includes('vault.polls') &&
    core.calls[0]?.args?.name === 'Maksim' &&
    core.calls[0]?.args?.key === 'pub' &&
    core.calls[0]?.args?.tsMs === 1700000000000,
  JSON.stringify(core.calls[0]?.args || {}),
);

// ── отправка состояния: групповой и 1-на-1 путь ───────────────────────
function stateDeps(over) {
  const sent = { messages: [], groups: [] };
  return {
    sent,
    newMessageId: () => 'msg-1',
    displayName: () => 'Maksim',
    key: () => 'pub',
    activeChat: 'peer@example.com',
    activeChatType: 'chat',
    currentGroup: null,
    groupKeys: {},
    peerKeys: {},
    peerPqKeys: {},
    cryptoReady: false,
    encryptWithGroupKey: async (e) => 'G:' + e,
    encryptVault: async (e) => 'P:' + e,
    sendMessage: async (chat, wire) => { sent.messages.push([chat, wire]); },
    sendGroupMessage: async (id, wire, meta) => { sent.groups.push([id, wire, meta]); },
    ...(over || {}),
  };
}

core.calls.length = 0;
const d1 = stateDeps();
await M.sendAppletState(d1, { appletId: 'vault.polls', rev: 5, state: { v: 1 } });
ok('состояние ушло в 1-на-1', d1.sent.messages.length === 1 && d1.sent.messages[0][0] === 'peer@example.com');
ok(
  'текст состояния собран ядром (build_state)',
  core.calls[0]?.cmd === 'vault_miniapp_build_state' &&
    core.calls[0]?.args?.appletId === 'vault.polls' &&
    core.calls[0]?.args?.rev === 5,
  JSON.stringify(core.calls[0] || {}),
);

const d2 = stateDeps({
  activeChatType: 'group',
  currentGroup: { id: 'g1' },
  groupKeys: { g1: 'gkey' },
});
await M.sendAppletState(d2, { appletId: 'vault.polls', rev: 6, state: { v: 2 } });
ok('состояние ушло в группу', d2.sent.groups.length === 1 && d2.sent.groups[0][0] === 'g1');
ok('в группе конверт зашифрован групповым ключом', String(d2.sent.groups[0][1]).startsWith('G:'));

// без ключа группы отправка обязана упасть, а не уйти открытым текстом
const d3 = stateDeps({ activeChatType: 'group', currentGroup: { id: 'g2' }, groupKeys: {} });
let groupErr = '';
try { await M.sendAppletState(d3, { appletId: 'vault.polls', rev: 1, state: {} }); }
catch (e) { groupErr = String(e.message || e); }
ok('без ключа группы — ошибка, а не открытый текст', groupErr === 'applet.no_group_key' && d3.sent.groups.length === 0);

// ── применение состояния: строго новее ────────────────────────────────
M.resetAppliedRevs();
core.calls.length = 0;
const delivered = [];
ok('первое состояние применяется', await M.applyIncomingState({ applet_id: 'vault.polls', rev: 10, state: { a: 1 } }, (p) => delivered.push(p)));
ok('равная ревизия игнорируется', !(await M.applyIncomingState({ applet_id: 'vault.polls', rev: 10, state: { a: 2 } }, (p) => delivered.push(p))));
ok('старая ревизия игнорируется', !(await M.applyIncomingState({ applet_id: 'vault.polls', rev: 9, state: { a: 3 } }, (p) => delivered.push(p))));
ok('новая ревизия применяется', await M.applyIncomingState({ applet_id: 'vault.polls', rev: 11, state: { a: 4 } }, (p) => delivered.push(p)));
ok('в апплет ушли только применённые', delivered.length === 2 && delivered[1].state.a === 4);

// доставка в закрытое окно не должна ронять применение
M.resetAppliedRevs();
const boom = () => { throw new Error('окно закрыто'); };
ok('ошибка доставки не мешает применить', await M.applyIncomingState({ applet_id: 'vault.polls', rev: 1, state: {} }, boom));
ok('состояние без applet_id игнорируется', !(await M.applyIncomingState({ rev: 1 }, null)));

// ── подпись и доверие ────────────────────────────────────────────────
core.calls.length = 0;
const parsed = await M.parsePackage('{"vault_miniapp":1}');
ok('parsePackage зовёт разбор в ядре', core.calls[0]?.cmd === 'vault_miniapp_parse_package');
ok('parsePackage возвращает вердикт доверия', parsed.trust === 'self');
ok('отпечаток автора доходит до карточки', parsed.fingerprint === 'abcd1234');

// Если вердикт доверия недоступен — это НЕ «доверенный по умолчанию».
core.setTrustFail(true);
const parsed2 = await M.parsePackage('{"vault_miniapp":1}');
core.setTrustFail(false);
ok('без вердикта доверия пакет помечается как неподписанный', parsed2.trust === 'unsigned');

// ── доверенные авторы ────────────────────────────────────────────────
const list0 = await M.trustList();
ok('trustList возвращает список авторов', Array.isArray(list0) && list0.length === 1);

core.calls.length = 0;
await M.trustAdd('a'.repeat(64), 'Анна');
ok(
  'trustAdd передаёт ключ и метку',
  core.calls[0]?.cmd === 'applets_trust_add' &&
    core.calls[0]?.args?.keyHex === 'a'.repeat(64) &&
    core.calls[0]?.args?.label === 'Анна',
  JSON.stringify(core.calls[0] || {}),
);

core.calls.length = 0;
let noKeyErr = '';
try { await M.trustAdd('', 'x'); } catch (e) { noKeyErr = String(e.message || e); }
ok('trustAdd без ключа не ходит в мост', noKeyErr === 'applet.no_author_key' && core.calls.length === 0);

core.calls.length = 0;
await M.trustForget('b'.repeat(64));
ok('trustForget передаёт ключ', core.calls[0]?.args?.keyHex === 'b'.repeat(64));

// ── каталог апплетов ─────────────────────────────────────────────────
core.calls.length = 0;
const cat = await M.catalogParse('{"version":1,"entries":[],"sig":"s","pub":"p"}');
ok(
  'catalogParse передаёт текст каталога в ядро',
  core.calls[0]?.cmd === 'vault_applet_catalog_parse' &&
    String(core.calls[0]?.args?.text).includes('"version":1'),
  JSON.stringify(core.calls[0] || {}),
);
ok('каталог возвращает записи и вердикт', Array.isArray(cat.entries) && typeof cat.trust === 'string');

core.calls.length = 0;
await M.catalogKeys();
ok('catalogKeys читает ключи каталога', core.calls[0]?.cmd === 'applets_catalog_keys');

// ── роль ключа при доверии ───────────────────────────────────────────
core.calls.length = 0;
await M.trustAdd('a'.repeat(64), 'Издатель', 'catalog');
ok(
  'trustAdd передаёт роль каталога',
  core.calls[0]?.args?.role === 'catalog',
  JSON.stringify(core.calls[0]?.args || {}),
);
core.calls.length = 0;
await M.trustForget('a'.repeat(64), 'catalog');
ok('trustForget передаёт роль', core.calls[0]?.args?.role === 'catalog');
core.calls.length = 0;
await M.trustAdd('a'.repeat(64), 'Анна');
ok('по умолчанию роль — автор', core.calls[0]?.args?.role === 'author');

// ── загрузка каталога и пакета по https ──────────────────────────────
http.state.text = '{"version":1,"entries":[]}';
const catText = await M.catalogDownload('https://vault-msg.ru/applets/index.json');
ok('catalogDownload вернул текст каталога', catText.includes('"version":1'));
ok('каталог качается по переданному адресу', http.state.lastUrl === 'https://vault-msg.ru/applets/index.json');

let httpErr = '';
try { await M.catalogDownload('http://insecure.example/index.json'); } catch (e) { httpErr = String(e.message || e); }
ok('http-ссылка каталога отклоняется', httpErr.includes('https'), `получили: ${httpErr}`);

http.state.ok = false; http.state.status = 404;
let netErr = '';
try { await M.catalogDownload('https://vault-msg.ru/applets/index.json'); } catch (e) { netErr = String(e.message || e); }
// Код + данные: интерфейс покажет «Каталог недоступен: HTTP 404».
ok('недоступный каталог — понятная ошибка', netErr === 'applet.catalog_unavailable', `получили: ${netErr}`);
http.state.ok = true; http.state.status = 200;

http.state.bytes = [80, 75, 3, 4];
const pkgB64 = await M.packageDownload('https://vault-msg.ru/applets/polls.zip');
ok('packageDownload отдаёт base64 архива', Buffer.from(pkgB64, 'base64').length === 4);

http.state.bytes = new Array(M.MAX_PACKAGE_BYTES + 1).fill(7);
let bigErr = '';
try { await M.packageDownload('https://vault-msg.ru/applets/big.zip'); } catch (e) { bigErr = String(e.message || e); }
ok('пакет больше 2 МиБ отклоняется до установки', bigErr === 'applet.too_big', `получили: ${bigErr}`);
http.state.bytes = [1, 2, 3];

http.state.text = 'x'.repeat(300 * 1024);
let catBigErr = '';
try { await M.catalogDownload('https://vault-msg.ru/applets/index.json'); } catch (e) { catBigErr = String(e.message || e); }
ok('каталог больше 256 КБ отклоняется', catBigErr === 'applet.catalog_too_big', `получили: ${catBigErr}`);
http.state.text = '{}';

// ── константы совпадают с ядром ───────────────────────────────────────
ok('MINIAPP_TYPE = miniapp', M.MINIAPP_TYPE === 'miniapp');
ok('MINIAPP_UPDATE_TYPE = miniapp_update', M.MINIAPP_UPDATE_TYPE === 'miniapp_update');
ok('лимит состояния 64 КиБ', M.MAX_STATE_BYTES === 65536);

console.log(`\nитог: ${pass} прошло, ${fail} провалено`);
if (fail > 0) process.exit(1);
