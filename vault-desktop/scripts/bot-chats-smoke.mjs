// Смоук пометки «бот» (B4). Проверяет features/bot-chats.js: что считается
// ботом, как хранится ключ, как переживается битый диск.
//
// Тест на ДЕФЕКТ: если пометка начнёт «съезжать» на другой чат (регистр),
// отпечаток будет показываться из не-hex мусора или битый kv сломает список
// чатов — это ловится здесь, без запуска приложения.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/bot-chats-smoke-mocks';
mkdirSync(MOCKS, { recursive: true });
writeFileSync(
  path.join(MOCKS, 'bot-chats.mjs'),
  readFileSync(path.join(ROOT, 'src', 'features', 'bot-chats.js'), 'utf8'),
);
const m = await import(path.join(MOCKS, 'bot-chats.mjs'));

let pass = 0;
let fail = 0;
function ok(name, cond, detail = '') {
  if (cond) { pass += 1; console.log(`  ✓ ${name}`); }
  else { fail += 1; console.log(`  ✗ ${name}${detail ? ' — ' + detail : ''}`); }
}

const KEY = 'a'.repeat(64);
const KEY2 = 'b'.repeat(64);

// 1. Пометка и регистр.
const st = {};
m.mark(st, 'Bot@Example.org', KEY);
ok('чат помечен ботом', m.isBot(st, 'bot@example.org'));
ok('регистр не важен', m.isBot(st, 'BOT@EXAMPLE.ORG'));
ok('ключ сохранён в нижнем регистре', m.keyOf(st, 'bot@example.org') === KEY);
ok('чужой чат не помечен', m.isBot(st, 'human@example.org') === false);

// 2. Отпечаток: только hex, только первые символы.
ok('отпечаток = первые 16 символов', m.shortFingerprint(KEY) === 'a'.repeat(16));
ok('не-hex не превращается в отпечаток', m.shortFingerprint('не ключ') === '');
ok('короткая строка не считается ключом', m.isHexKey('abc') === false);
ok('isHexKey принимает 64 hex', m.isHexKey(KEY) === true);

// 3. Мусорный ключ не ломает пометку: чат остаётся ботом, отпечатка нет.
const st2 = {};
m.mark(st2, 'weird@x', 'not-a-key');
ok('бот помечен даже без валидного ключа', m.isBot(st2, 'weird@x'));
ok('отпечаток пуст при мусорном ключе', m.shortFingerprint(m.keyOf(st2, 'weird@x')) === '');

// 4. Снятие пометки.
m.forget(st, 'BOT@example.org');
ok('forget снимает пометку', m.isBot(st, 'bot@example.org') === false);

// 5. Сериализация и разбор.
const st3 = {};
m.mark(st3, 'a@x', KEY);
m.mark(st3, 'b@x', KEY2);
const raw = m.serialize(st3);
const back = m.parse(raw);
ok('roundtrip сохраняет оба чата', m.isBot(back, 'a@x') && m.isBot(back, 'b@x'));
ok('serialize — валидный JSON', (() => { try { JSON.parse(raw); return true; } catch (e) { return false; } })());
const safeParse = (raw) => { try { return { state: m.parse(raw) }; } catch (e) { return { threw: String(e) }; } };
const bad = safeParse('{не json');
ok('битый kv → пустое состояние, без исключения', !bad.threw && Object.keys(bad.state).length === 0, bad.threw || '');
const arr = safeParse('[1,2,3]');
ok('массив вместо объекта → пусто', !arr.threw && Object.keys(arr.state).length === 0, arr.threw || '');
const nul = safeParse(null);
ok('null → пусто', !nul.threw && Object.keys(nul.state).length === 0, nul.threw || '');

// 6. Пустой ключ чата игнорируется.
const st4 = {};
m.mark(st4, '', KEY);
ok('пустой chatKey не создаёт запись', Object.keys(st4).length === 0);

// 7. Ограничение размера: старые записи вытесняются.
const big = {};
for (let i = 0; i < m.MAX_BOT_CHATS + 10; i += 1) m.mark(big, `c${i}@x`, KEY);
ok('число записей не превышает MAX_BOT_CHATS', Object.keys(big).length <= m.MAX_BOT_CHATS,
   String(Object.keys(big).length));
ok('свежая запись осталась', m.isBot(big, `c${m.MAX_BOT_CHATS + 9}@x`));

// 8. Ключ хранилища привязан к аккаунту.
ok('storageKey нормализует адрес', m.storageKey('Me@Example.org') === 'bot-chats:me@example.org');

console.log(`\n=== ИТОГ: ${pass} pass, ${fail} fail ===`);
if (fail > 0) process.exit(1);
