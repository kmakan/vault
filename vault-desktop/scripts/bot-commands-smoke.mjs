// Смоук подсказки команд бота (B3). Проверяет обёртку features/bot-commands.js:
// что уходит в ядро, что кэшируется, что показывается в палитре.
//
// Тест на ДЕФЕКТ: если обёртка начнёт фильтровать команды по-своему (а не
// ядром), потеряет язык или начнёт показывать палитру посреди обычного текста —
// это ловится здесь, без запуска приложения.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/bot-commands-smoke-mocks';
mkdirSync(MOCKS, { recursive: true });

writeFileSync(
  path.join(MOCKS, 'core-mock.mjs'),
  `export const calls = [];
export async function invoke(cmd, args) {
  calls.push({ cmd, args });
  if (cmd === 'vault_bot_commands_hints') {
    if (args.text === 'broken') throw new Error('bot.invalid_commands|parse');
    return [{ cmd: 'start', desc: 'Начать' }, { cmd: 'stop', desc: 'Стоп' }];
  }
  return null;
}
`,
);

writeFileSync(
  path.join(MOCKS, 'bot-commands.mjs'),
  readFileSync(path.join(ROOT, 'src', 'features', 'bot-commands.js'), 'utf8')
    .replaceAll("from '@tauri-apps/api/core'", "from './core-mock.mjs'"),
);

const mod = await import(path.join(MOCKS, 'bot-commands.mjs'));
const core = await import(path.join(MOCKS, 'core-mock.mjs'));

let pass = 0;
let fail = 0;
function ok(name, cond, detail = '') {
  if (cond) { pass += 1; console.log(`  ✓ ${name}`); }
  else { fail += 1; console.log(`  ✗ ${name}${detail ? ' — ' + detail : ''}`); }
}
const reset = () => { core.calls.length = 0; };

// 1. Разбор — в ядре, с языком и префиксом.
reset();
const hints = await mod.parseHints('{"commands":[]}', 'ru', 'st');
ok('parseHints вызывает команду ядра', core.calls[0]?.cmd === 'vault_bot_commands_hints');
ok('parseHints передаёт язык', core.calls[0]?.args?.lang === 'ru');
// Не только ru: иначе мутация «язык подменён на русский» выживает, и англоязычный
// пользователь получает подсказки на чужом языке.
core.calls.length = 0;
await mod.parseHints('envelope', 'en', 'st');
ok('parseHints передаёт НЕ-русский язык как есть', core.calls[0]?.args?.lang === 'en', core.calls[0]);
ok('parseHints передаёт префикс', core.calls[0]?.args?.prefix === 'st');
ok('parseHints отдаёт список', Array.isArray(hints) && hints.length === 2);
ok('битый конверт → null', (await mod.parseHints('broken', 'ru')) === null);

// 2. Кэш и диск.
const kvCalls = [];
const kv = { get: async () => null, set: async (k, v) => { kvCalls.push({ k, v }); } };
await mod.remember('bot@x', new Array(12).fill({ cmd: 'a', desc: 'd' }), kv);
ok('remember пишет в kv', kvCalls.length === 1 && kvCalls[0].k === 'bot-commands:bot@x');
const stored = JSON.parse(kvCalls[0].v);
ok('remember обрезает до MAX_HINTS', stored.length === mod.MAX_HINTS, String(stored.length));
ok('hintsFor отдаёт из памяти', (await mod.hintsFor('bot@x', kv)).length === mod.MAX_HINTS);
ok('ключ чата нормализуется', mod.storageKey('Bot@X') === 'bot-commands:bot@x');

// 3. Чтение с диска + битые данные.
const disk = { get: async () => JSON.stringify([{ cmd: 'help', desc: 'Помощь' }]), set: async () => {} };
const fromDisk = await mod.hintsFor('other@x', disk);
ok('hintsFor читает диск при промахе', fromDisk.length === 1 && fromDisk[0].cmd === 'help');
const brokenDisk = { get: async () => '{не json', set: async () => {} };
const broken = await mod.hintsFor('broken@x', brokenDisk);
ok('битый диск не ломает ввод', Array.isArray(broken) && broken.length === 0);

// 4. Палитра: только «/», только без пробела, только совпадения.
const list = [{ cmd: 'start', desc: 's' }, { cmd: 'stop', desc: 'p' }, { cmd: 'help', desc: 'h' }];
ok('обычный текст — без палитры', mod.visibleHints('привет', list).length === 0);
ok('«/» — показываем всё', mod.visibleHints('/', list).length === 3);
ok('«/st» — только start и stop', mod.visibleHints('/st', list).map((h) => h.cmd).join(',') === 'start,stop');
ok('«/start аргумент» — палитра скрыта', mod.visibleHints('/start 42', list).length === 0);
// Наблюдаемый случай для правила «пробел → без палитры»: подсказка, чьё имя само
// содержит пробел. Без правила она бы всплыла поверх переписки во время набора.
const spaced = [{ cmd: 'start 42', desc: 'с аргументом' }];
ok('команда с пробелом в имени не всплывает во время набора',
  mod.visibleHints('/start 42', spaced).length === 0, mod.visibleHints('/start 42', spaced));
ok('регистр не важен', mod.visibleHints('/ST', list).length === 2);
ok('несовпадение — пусто', mod.visibleHints('/zzz', list).length === 0);
ok('visibleHints обрезает по MAX_HINTS',
   mod.visibleHints('/', new Array(20).fill({ cmd: 'a', desc: '' })).length === mod.MAX_HINTS);

// 5. Подстановка.
ok('commandDraft добавляет слэш и пробел', mod.commandDraft('start') === '/start ');
ok('commandDraft не падает на пустом', mod.commandDraft() === '/ ');

console.log(`\n=== ИТОГ: ${pass} pass, ${fail} fail ===`);
if (fail > 0) process.exit(1);
