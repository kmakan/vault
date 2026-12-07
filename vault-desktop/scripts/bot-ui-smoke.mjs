// Смоук кнопок бота (B2). Гейт feature-coverage требует смоук на каждый файл в
// src/features, и здесь проверяется именно обёртка features/bot-ui.js: какие
// команды уходят в Rust, что уходит в транспорт и что отсекается до отправки.
//
// Тест на ДЕФЕКТ: если обёртка начнёт «решать» за ядро (собирать JSON у себя
// вместо вызова Rust), потеряет msg_id или отправит нажатие без ключа — это
// ловится здесь, без запуска приложения.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/bot-ui-smoke-mocks';
mkdirSync(MOCKS, { recursive: true });

writeFileSync(
  path.join(MOCKS, 'core-mock.mjs'),
  `export const calls = [];
export async function invoke(cmd, args) {
  calls.push({ cmd, args });
  if (cmd === 'vault_bot_ui_parse') {
    if (args.text === 'broken') throw new Error('bot.invalid_ui|parse');
    return { text: 'Выберите', buttons: [{ id: 'yes', label: 'Да', data: 'd1', kind: 'callback' }] };
  }
  if (cmd === 'vault_bot_callback_build') {
    if (!args.id) throw new Error('bot.invalid_ui|callback_id_empty');
    return JSON.stringify({ id: args.id, data: args.data, msg_id: args.msgId });
  }
  return null;
}
`,
);

writeFileSync(
  path.join(MOCKS, 'api-mock.mjs'),
  `export const calls = [];
export default {
  async sendReaction(peer, content) { calls.push({ via: 'reaction', peer, content }); },
  async sendGroupReact(gid, content) { calls.push({ via: 'group', gid, content }); },
};
`,
);

writeFileSync(
  path.join(MOCKS, 'crypto-mock.mjs'),
  `export const calls = [];
export default {
  setPeerPublicKey(key, pq) { calls.push({ op: 'setPeer', key, pq }); },
  async encryptVault(text) { calls.push({ op: 'encryptVault', text }); return 'PEER:' + text; },
  async encryptWithGroupKey(text, key) {
    calls.push({ op: 'encryptGroup', text, key });
    return 'GROUP:' + text;
  },
};
`,
);

// Копия модуля с подменёнными импортами: иначе invoke уйдёт в реальный IPC,
// а api/crypto потребуют окружение браузера.
writeFileSync(
  path.join(MOCKS, 'bot-ui.mjs'),
  readFileSync(path.join(ROOT, 'src', 'features', 'bot-ui.js'), 'utf8')
    .replaceAll("from '@tauri-apps/api/core'", "from './core-mock.mjs'")
    .replaceAll("from '../api.js'", "from './api-mock.mjs'")
    .replaceAll("from '../crypto.js'", "from './crypto-mock.mjs'"),
);

const botUi = await import(path.join(MOCKS, 'bot-ui.mjs'));
const core = await import(path.join(MOCKS, 'core-mock.mjs'));
const apiMock = await import(path.join(MOCKS, 'api-mock.mjs'));
const cryptoMock = await import(path.join(MOCKS, 'crypto-mock.mjs'));

let pass = 0;
let fail = 0;
function ok(name, cond, detail = '') {
  if (cond) {
    pass += 1;
    console.log(`  ✓ ${name}`);
  } else {
    fail += 1;
    console.log(`  ✗ ${name}${detail ? ' — ' + detail : ''}`);
  }
}

const resetCalls = () => {
  core.calls.length = 0;
  apiMock.calls.length = 0;
  cryptoMock.calls.length = 0;
};

// 1. Разбор сообщения идёт через ядро, а не парсится в JS.
resetCalls();
const ui = await botUi.parseBotUi('{"text":"x"}');
ok('parseBotUi вызывает команду ядра', core.calls[0]?.cmd === 'vault_bot_ui_parse', JSON.stringify(core.calls));
ok('parseBotUi возвращает кнопки', ui && ui.buttons && ui.buttons[0].id === 'yes');
ok('parseBotUi передаёт текст как есть', core.calls[0]?.args?.text === '{"text":"x"}');

// 2. Битый конверт не превращается в кнопки.
const broken = await botUi.parseBotUi('broken');
ok('битый конверт → null (а не исключение)', broken === null);

// 3. Нажатие собирается ядром; id/data/msg_id не теряются.
resetCalls();
const text = await botUi.buildBotCallback({ id: 'yes', data: 'd1', msgId: 'm7' });
ok('buildBotCallback вызывает команду ядра', core.calls[0]?.cmd === 'vault_bot_callback_build');
ok('buildBotCallback передаёт msg_id', core.calls[0]?.args?.msgId === 'm7');
ok('buildBotCallback возвращает JSON ядра', text === JSON.stringify({ id: 'yes', data: 'd1', msg_id: 'm7' }));

// 4. Отправка 1-на-1: ключ выставляется, шифрование и отправка — по одному разу.
resetCalls();
await botUi.sendBotCallback({
  id: 'yes', data: 'd1', msgId: 'm7',
  activeChat: 'peer@x', activeChatType: 'chat',
  peerKeys: { 'peer@x': 'PK' }, peerPqKeys: { 'peer@x': 'PQ' },
});
ok('setPeerPublicKey с ключом и PQ', cryptoMock.calls.some((c) => c.op === 'setPeer' && c.key === 'PK' && c.pq === 'PQ'));
ok('шифрование 1-на-1 через encryptVault', cryptoMock.calls.some((c) => c.op === 'encryptVault'));
ok('отправка через sendReaction в тот же чат', apiMock.calls.length === 1 && apiMock.calls[0].via === 'reaction' && apiMock.calls[0].peer === 'peer@x');
ok('в чат уходит шифротекст, а не открытый JSON', apiMock.calls[0].content.startsWith('PEER:'));

// 5. Группа: групповой ключ, групповой транспорт.
resetCalls();
await botUi.sendBotCallback({
  id: 'no', data: '', msgId: 'm8',
  activeChatType: 'group', currentGroup: { id: 'g1' }, groupKeys: { g1: 'GK' },
});
ok('в группе шифрует групповым ключом', cryptoMock.calls.some((c) => c.op === 'encryptGroup' && c.key === 'GK'));
ok('в группе отправляет через sendGroupReact', apiMock.calls.length === 1 && apiMock.calls[0].via === 'group' && apiMock.calls[0].gid === 'g1');
ok('в группе не трогает peer-ключи', !cryptoMock.calls.some((c) => c.op === 'setPeer'));

// 6. Без ключей — отказ ДО отправки (иначе нажатие молча теряется).
resetCalls();
let err = '';
try {
  await botUi.sendBotCallback({ id: 'yes', activeChat: 'nokey@x', activeChatType: 'chat', peerKeys: {} });
} catch (e) {
  err = e.message;
}
ok('без peer-ключа — ошибка bot.no_peer_key', err === 'bot.no_peer_key', err);
ok('без peer-ключа ничего не отправлено', apiMock.calls.length === 0);

resetCalls();
err = '';
try {
  await botUi.sendBotCallback({ id: 'yes', activeChatType: 'group', currentGroup: { id: 'g9' }, groupKeys: {} });
} catch (e) {
  err = e.message;
}
ok('без группового ключа — ошибка bot.no_group_key', err === 'bot.no_group_key', err);

// 7. Предикат типов не путает ботовые конверты с чужими.
ok('isBotMessageType(bot_ui) = true', botUi.isBotMessageType('bot_ui') === true);
ok('isBotMessageType(bot_callback) = true', botUi.isBotMessageType(botUi.BOT_CALLBACK_TYPE) === true);
ok('isBotMessageType(miniapp) = false', botUi.isBotMessageType('miniapp') === false);

console.log(`\n=== ИТОГ: ${pass} pass, ${fail} fail ===`);
if (fail > 0) process.exit(1);
