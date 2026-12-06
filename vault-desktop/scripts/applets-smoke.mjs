// Смоук фичи мини-приложений (M3.1). Гейт feature-coverage требует смоук на
// каждый файл в src/features, поэтому здесь проверяется именно обёртка:
// что уходит в invoke, что отсекается до вызова Rust и что возвращается наружу.
//
// Тест на ДЕФЕКТ: если base64 поедет (кириллица/бинарные байты) или размер
// перестанет проверяться до IPC, апплет либо не установится, либо в Rust
// прилетит мусор — оба случая ловятся здесь, без запуска приложения.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/applets-smoke-mocks';
mkdirSync(MOCKS, { recursive: true });

// Моки Tauri: запоминаем вызовы, чтобы проверить аргументы.
writeFileSync(
  path.join(MOCKS, 'core-mock.mjs'),
  `export const calls = [];
export async function invoke(cmd, args) {
  calls.push({ cmd, args });
  if (cmd === 'applets_install') {
    return { id: 'vault.polls', name: 'Голосовалка', version: '1.0.0', entry: 'index.html' };
  }
  if (cmd === 'applets_list') {
    return [{ id: 'vault.polls', name: 'Голосовалка', version: '1.0.0', entry: 'index.html' }];
  }
  return null;
}
`,
);
writeFileSync(
  path.join(MOCKS, 'event-mock.mjs'),
  `export const listeners = {};
export async function listen(name, handler) {
  listeners[name] = handler;
  return () => { delete listeners[name]; };
}
`,
);

// Копия модуля с подменёнными импортами Tauri.
writeFileSync(
  path.join(MOCKS, 'applets.mjs'),
  readFileSync(path.join(ROOT, 'src', 'features', 'applets.js'), 'utf8')
    .replaceAll("from '@tauri-apps/api/core'", "from './core-mock.mjs'")
    // event-модуль теперь импортируется лениво: подменяем оба вида импорта.
    .replaceAll("'@tauri-apps/api/event'", "'./event-mock.mjs'")
    // Модуль кодов ошибок — настоящий, без зависимостей: копия из /tmp не нашла
    // бы ../lib/errors.js и смоук падал бы на импорте, а не на логике.
    .replaceAll("from '../lib/errors.js'", 'from "' + ROOT + '/src/lib/errors.js"'),
);

const A = await import(path.join(MOCKS, 'applets.mjs'));
const core = await import(path.join(MOCKS, 'core-mock.mjs'));
const events = await import(path.join(MOCKS, 'event-mock.mjs'));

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

/** Двойник File: только те поля, которые читает модуль. */
function fakeFile(name, bytes) {
  return {
    name,
    size: bytes.length,
    async arrayBuffer() {
      return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
    },
  };
}

console.log('\nM3.1 · мини-приложения: обёртки над Rust');

// ── лимит размера режется ДО IPC ──────────────────────────────────────
core.calls.length = 0;
let err = '';
try {
  await A.installAppletFromFile(fakeFile('big.zip', new Uint8Array(A.MAX_APPLET_ZIP + 1)));
} catch (e) {
  err = String(e.message || e);
}
// Логика отдаёт КОД ошибки, текст подставляет интерфейс (см. src/lib/errors.js).
ok('пакет больше 2 МиБ отклонён', err === 'applet.too_big', `получили: ${err}`);
ok('при отказе по размеру invoke не вызывался', core.calls.length === 0);

// ── не ZIP не пускаем ─────────────────────────────────────────────────
err = '';
try {
  await A.installAppletFromFile(fakeFile('notes.txt', new Uint8Array([1, 2, 3])));
} catch (e) {
  err = String(e.message || e);
}
ok('не .zip отклонён', err === 'applet.no_zip', `получили: ${err}`);

// ── бинарные байты переживают base64 без искажений ────────────────────
const payload = new Uint8Array([0, 1, 2, 127, 128, 200, 255, 65, 66, 67]);
core.calls.length = 0;
const manifest = await A.installAppletFromFile(fakeFile('polls.zip', payload));
ok('установка вернула манифест', manifest && manifest.id === 'vault.polls');
const call = core.calls.find((c) => c.cmd === 'applets_install');
ok('invoke applets_install вызван один раз', core.calls.length === 1 && !!call);
const decoded = call ? Buffer.from(call.args.dataB64, 'base64') : Buffer.alloc(0);
ok(
  'base64 передаёт байты без искажений',
  decoded.length === payload.length && payload.every((b, i) => decoded[i] === b),
  `получили ${decoded.length} байт`,
);

// ── установка из каталога: ожидаемые отпечаток и размер ───────────────
core.calls.length = 0;
await A.installAppletFromBase64('AAAA', { sha256: 'a'.repeat(64), size: 3184 });
ok(
  'ожидаемый отпечаток передаётся в Rust',
  core.calls[0]?.cmd === 'applets_install' &&
    core.calls[0]?.args?.expectedSha256 === 'a'.repeat(64) &&
    core.calls[0]?.args?.expectedSize === 3184,
  JSON.stringify(core.calls[0] || {}),
);

core.calls.length = 0;
await A.installAppletFromBase64('AAAA');
ok(
  'без ожиданий поля остаются null (не подставляем «любой»)',
  core.calls[0]?.args?.expectedSha256 === null &&
    core.calls[0]?.args?.expectedSize === null &&
    core.calls[0]?.args?.expectedPrice === null,
  JSON.stringify(core.calls[0] || {}),
);

// Цена из каталога тоже должна доезжать до Rust: иначе сверка «каталог ↔
// манифест» в Rust не сработает и человек увидит одну цену, а заплатит другую.
core.calls.length = 0;
await A.installAppletFromBase64('AAAA', { sha256: 'b'.repeat(64), size: 2048, price: 19900 });
ok(
  'цена каталога передаётся в Rust числом',
  core.calls[0]?.args?.expectedPrice === 19900,
  JSON.stringify(core.calls[0]?.args || {}),
);

// ── chatId по умолчанию ───────────────────────────────────────────────
core.calls.length = 0;
await A.openApplet('vault.polls');
ok(
  'openApplet без чата подставляет local',
  core.calls[0]?.args?.chatId === 'local',
  JSON.stringify(core.calls[0] || {}),
);
core.calls.length = 0;
await A.openApplet('vault.polls', 'peer@example.com');
ok('openApplet передаёт chatId как есть', core.calls[0]?.args?.chatId === 'peer@example.com');

// ── список и закрытие ─────────────────────────────────────────────────
const list = await A.listApplets();
ok('listApplets возвращает массив из Rust', Array.isArray(list) && list.length === 1);
core.calls.length = 0;
await A.closeApplet('vault.polls');
ok('closeApplet вызывает applet_close', core.calls[0]?.cmd === 'applet_close');

// ── подписка на мост ──────────────────────────────────────────────────
let received = null;
const un = await A.onAppletMessage((p) => {
  received = p;
});
events.listeners['applet-message']({
  payload: { applet_id: 'vault.polls', chat_id: 'local', payload: { type: 'poll.state' } },
});
ok('мост доставляет событие в обработчик', received && received.applet_id === 'vault.polls');
un();
ok('отписка снимает обработчик', !events.listeners['applet-message']);

console.log(`\nитог: ${pass} прошло, ${fail} провалено`);
if (fail > 0) process.exit(1);
