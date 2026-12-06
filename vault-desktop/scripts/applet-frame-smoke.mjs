// Смоук мобильного пути апплета (iframe на локальном сервере Rust).
//
// Гейт feature-coverage требует смоук на каждый файл в src/features. Проверяем
// именно обёртку, где ошибки не видны на глаз:
//   * событие applet-open заполняет состояние (id, url, version, paid);
//   * applet-deliver НЕ пересылается в чужой апплет (id сверяется);
//   * событие без url не открывает пустой оверлей;
//   * закрытие сначала снимает окно, потом зовёт Rust: при ошибке команды
//     интерфейс не должен остаться на экране;
//   * внутрь уходит postMessage с меткой source: 'vault'.
//
// Тест на ДЕФЕКТ: перепутанный id в applet-deliver отправил бы состояние одного
// апплета другому — это утечка между приложениями, а не косметика.
import { writeFileSync, mkdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/applet-frame-smoke-mocks';
mkdirSync(MOCKS, { recursive: true });

const listenHandlers = new Map();
globalThis.__handlers = listenHandlers;

writeFileSync(
  path.join(MOCKS, 'event-mock.mjs'),
  `export async function listen(name, cb) {
  globalThis.__handlers.set(name, cb);
  return () => globalThis.__handlers.delete(name);
}`,
);
writeFileSync(
  path.join(MOCKS, 'core-mock.mjs'),
  `export const calls = [];
export async function invoke(cmd, args) {
  calls.push({ cmd, args });
  if (cmd === 'applet_close' && args.id === 'vault.broken') throw new Error('нет привязки');
  return null;
}`,
);
writeFileSync(path.join(MOCKS, 'vue-mock.mjs'), 'export const reactive = (o) => o;');

const src = readFileSync(path.join(ROOT, 'src/features/applet-frame.js'), 'utf8')
  .replace("from '@tauri-apps/api/event'", `from '${path.join(MOCKS, 'event-mock.mjs')}'`)
  .replace("from '@tauri-apps/api/core'", `from '${path.join(MOCKS, 'core-mock.mjs')}'`)
  .replace("from 'vue'", `from '${path.join(MOCKS, 'vue-mock.mjs')}'`);
const modPath = path.join(MOCKS, 'applet-frame-under-test.mjs');
writeFileSync(modPath, src);

const mod = await import(pathToFileURL(modPath).href);
const core = await import(pathToFileURL(path.join(MOCKS, 'core-mock.mjs')).href);

let passed = 0;
let failed = 0;
function check(name, cond, detail) {
  if (cond) {
    passed++;
    console.log(`  ✓ ${name}`);
  } else {
    failed++;
    console.log(`  ✗ ${name}${detail ? ' — ' + detail : ''}`);
  }
}

await mod.startAppletFrame();
check('подписка на applet-open есть', listenHandlers.has('applet-open'));
check('подписка на applet-deliver есть', listenHandlers.has('applet-deliver'));

// Событие без url: оверлей открывать нечем, показывать пустой экран нельзя.
listenHandlers.get('applet-open')({ payload: { id: 'vault.probe' } });
check('без url апплет не открывается', mod.appletFrame.open === false);

const URL = 'http://127.0.0.1:41234/токен/index.html';
listenHandlers.get('applet-open')({
  payload: { id: 'vault.probe', url: URL, version: '1.1.0', paid: false },
});
check('открытие: id', mod.appletFrame.id === 'vault.probe', mod.appletFrame.id);
check('открытие: url с токеном', mod.appletFrame.url === URL, mod.appletFrame.url);
check('открытие: версия', mod.appletFrame.version === '1.1.0');
check('открытие: демо-флаг', mod.appletFrame.paid === false && mod.appletFrame.open === true);

// Доставка внутрь: только своему апплету, через postMessage с меткой.
let posted = null;
mod.setFrameElement({ contentWindow: { postMessage: (m) => { posted = m; } } });
listenHandlers.get('applet-deliver')({ payload: { id: 'vault.other', payload: { secret: 1 } } });
check('чужому апплету данные не уходят', posted === null, JSON.stringify(posted));
listenHandlers.get('applet-deliver')({ payload: { id: 'vault.probe', payload: { v: 2 } } });
check('своему апплету данные уходят', posted && posted.source === 'vault' && posted.payload.v === 2, JSON.stringify(posted));

// Закрытие: состояние снимается сразу, команда Rust — потом.
await mod.closeAppletFrame();
check('закрытие: оверлей снят', mod.appletFrame.open === false && mod.appletFrame.id === '');
check('закрытие: applet_close вызван', core.calls.some((c) => c.cmd === 'applet_close' && c.args.id === 'vault.probe'));

listenHandlers.get('applet-open')({ payload: { id: 'vault.broken', url: URL, version: '1.0.0', paid: true } });
await mod.closeAppletFrame();
check('ошибка applet_close не оставляет оверлей', mod.appletFrame.open === false);

await mod.stopAppletFrame();
check('отписка снимает оба обработчика', !listenHandlers.has('applet-open') && !listenHandlers.has('applet-deliver'));

console.log(`\n=== applet-frame-smoke: ${passed} passed, ${failed} failed ===`);
process.exit(failed ? 1 : 0);
