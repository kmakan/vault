// Node-смоук features/bot-catalog.js — каталог ботов (ADR-012).
//
// ЧТО ЛОВИТСЯ. Каталог — точка входа доверия: если фронт покажет записи
// непроверенного каталога или пересортирует их по-своему, человек увидит либо
// чужого бота, либо порядок, разошедшийся с подписанным. Подпись и порядок
// проверяет ядро (Rust), поэтому здесь — ровно то, что делает фронт:
//   · https-only (http-каталог подменяется по дороге);
//   · строки списка: имя/адрес/описание, признак «поднято» и ОБЯЗАТЕЛЬНАЯ плашка;
//   · порядок не пересортировывается;
//   · доверие каталога отображается как есть, без «на глазок».
import { readFileSync } from 'node:fs';
import path from 'node:path';
import * as B from '../src/bot-catalog.js';

let pass = 0;
let fail = 0;
function check(name, ok, extra) {
  if (ok) {
    pass += 1;
    console.log('  ✓ ' + name);
  } else {
    fail += 1;
    console.log('  ✗ ' + name + (extra === undefined ? '' : ' — ' + JSON.stringify(extra)));
  }
}

console.log('bot-catalog-smoke');

// --- https-only -----------------------------------------------------------
check('https-каталог принимается', B.botCatalogUrlOk('https://vault-msg.ru/bots/index.json'));
check('http-каталог отвергается (подмена по дороге)', B.botCatalogUrlOk('http://vault-msg.ru/bots/index.json') === false);
check('file:// отвергается', B.botCatalogUrlOk('file:///etc/passwd') === false);
check('пустая строка отвергается', B.botCatalogUrlOk('') === false);
check('мусор не роняет проверку', B.botCatalogUrlOk('не ссылка') === false);
check('адрес по умолчанию — официальный каталог',
  B.DEFAULT_BOT_CATALOG_URL === 'https://vault-msg.ru/bots/index.json');
check('лимит каталога 256 КБ совпадает с ядром', B.MAX_BOT_CATALOG_BYTES === 256 * 1024);

// --- загрузка не ходит в сеть по http -------------------------------------
// Проверяем именно СТОРОЖ в botCatalogDownload: проверка схемы отдельной
// функцией не гарантирует, что её вызовут перед fetch.
let httpRejected = false;
try {
  await B.botCatalogDownload('http://example.org/bots.json');
} catch (e) {
  // Важна ПРИЧИНА, а не факт исключения: сетевая ошибка тоже даёт throw, и
  // тогда снятая проверка схемы осталась бы незамеченной.
  const why = String((e && (e.code || e.message)) || e);
  httpRejected = why.includes('https_only');
}
check('загрузка по http отклоняется до сети (причина — https_only)', httpRejected);

// --- строки списка --------------------------------------------------------
const parsed = {
  trust: 'trusted',
  entries: [
    { id: 'vault.zzz', address: 'z@example.org', name: 'Ярик', description: 'Второй', promoted: true, featured: -5, api: 1 },
    { id: 'vault.aaa', address: 'a@example.org', name: 'Альфа', description: '  Первый  ', promoted: false, api: 1 },
    { id: 'vault.bbb', address: 'b@example.org', name: '', description: '', promoted: false },
  ],
};
const rows = B.botCatalogRows(parsed);

check('строк столько же, сколько записей', rows.length === 3, rows.length);
check('порядок ядра НЕ пересортировывается (платная запись остаётся первой)',
  rows.map((r) => r.id).join(',') === 'vault.zzz,vault.aaa,vault.bbb', rows.map((r) => r.id));
check('платная запись помечена плашкой', rows[0].badge === 'promoted' && rows[0].promoted === true, rows[0]);
check('обычная запись без плашки', rows[1].badge === '' && rows[1].promoted === false, rows[1]);
check('описание обрезается по краям', rows[1].description === 'Первый', rows[1].description);
check('пустое имя заменяется адресом (человек видит, кому пишет)',
  rows[2].name === 'b@example.org', rows[2].name);
check('api без значения — 0, а не undefined', rows[2].api === 0, rows[2].api);
check('docs по умолчанию пустая строка', rows[2].docs === '');
check('ключ из записи каталога доходит до строки списка',
  B.botCatalogRows({ entries: [{ id: 'vault.k', address: 'k@example.org', key: 'ab'.repeat(32) }] })[0].key === 'ab'.repeat(32));

// --- «В контакты»: ключ из подписанного каталога сохраняется ---------------
{
  const calls = [];
  const deps = {
    addContact: async (e) => { calls.push(['contact', e]); },
    setPeerKey: (e, k, pq) => { calls.push(['key', e, k, pq]); },
    closePanel: () => { calls.push(['close']); },
    toast: () => {},
    t: (k) => k,
  };
  const ok1 = await B.addFromCatalog({ address: 'k@example.org', key: 'AB'.repeat(32) }, deps);
  check('запись с ключом: ключ сохранён (нижний регистр) до добавления контакта',
    ok1 === true
    && calls.length === 3
    && calls[0][0] === 'key' && calls[0][1] === 'k@example.org' && calls[0][2] === 'ab'.repeat(32)
    && calls[1][0] === 'contact' && calls[1][1] === 'k@example.org',
    calls);
  const calls2 = [];
  const deps2 = { ...deps, addContact: async (e) => { calls2.push(['contact', e]); },
    setPeerKey: (e, k) => { calls2.push(['key', e, k]); } };
  const ok2 = await B.addFromCatalog({ address: 'nokey@example.org', key: 'не-ключ' }, deps2);
  check('невалидный/пустой ключ не сохраняется, но контакт добавляется',
    ok2 === true && calls2.length === 1 && calls2[0][0] === 'contact',
    calls2);
  const calls3 = [];
  const deps3 = { ...deps, addContact: async (e) => { calls3.push(['contact', e]); },
    setPeerKey: (e, k) => { calls3.push(['key', e, k]); } };
  await B.addFromCatalog('plain@example.org', deps3);
  check('старый вызов строкой (адрес) работает и ключ не выдумывает',
    calls3.length === 1 && calls3[0][0] === 'contact',
    calls3);
  // Взаимность: бот узнаёт наш ключ из контактного invite
  const inv = [];
  const deps4 = {
    ...deps,
    addContact: async () => {},
    setPeerKey: () => {},
    publicKey: () => 'cd'.repeat(32),
    sendContactInvite: async (e, p) => { inv.push([e, p]); },
  };
  await B.addFromCatalog({ address: 'k@example.org', key: 'ab'.repeat(32) }, deps4);
  check('invite с нашим ключом уходит боту при добавлении из каталога',
    inv.length === 1 && inv[0][0] === 'k@example.org' && inv[0][1] === 'cd'.repeat(32), inv);
  const inv2 = [];
  const deps5 = { ...deps4, sendContactInvite: async (e, p) => { inv2.push([e, p]); throw new Error('smtp'); } };
  const ok5 = await B.addFromCatalog({ address: 'k@example.org', key: 'ab'.repeat(32) }, deps5);
  check('сбой invite не ломает добавление контакта', ok5 === true && inv2.length === 1, inv2);
}

// --- пустой и битый вход не роняют экран ----------------------------------
check('пустой каталог — пустой список', B.botCatalogRows({ entries: [] }).length === 0);
check('нет поля entries — пустой список', B.botCatalogRows({}).length === 0);
check('null не роняет разбор', B.botCatalogRows(null).length === 0);

// --- доверие --------------------------------------------------------------
check('доверенный каталог — trusted', B.botCatalogTrust({ trust: 'trusted' }) === 'trusted');
check('незнакомый издатель — unknown_publisher',
  B.botCatalogTrust({ trust: 'unknown_publisher' }) === 'unknown_publisher');
check('неизвестное значение трактуется как незнакомый издатель',
  B.botCatalogTrust({ trust: 'что-то' }) === 'unknown_publisher');
check('отсутствие поля — незнакомый издатель', B.botCatalogTrust({}) === 'unknown_publisher');

// --- модуль не тащит логику ядра в JS -------------------------------------
check('правило порядка не дублируется во фронте (сортировки в модуле нет)',
  typeof B.sortedForDisplay === 'undefined');

// --- панель каталога: копирование адреса (требование B5.1) ------------------
// Компонент здесь не исполняется (нужен DOM) — проверяется ПРОВОДКА: у адреса
// бота есть кнопка, она зовёт общий адаптер буфера (src/clipboard.js, с
// фолбэком execCommand), копирует именно адрес и берёт подписи из локалей.
const PANEL = readFileSync(
  path.resolve(import.meta.dirname, '..', 'src', 'components', 'BotCatalogPanel.vue'), 'utf8');
check('панель каталога импортирует общий адаптер копирования',
  /import \{ copyTextToClipboard \} from '\.\.\/clipboard\.js';/.test(PANEL));
check('у адреса бота есть кнопка копирования',
  /@click="copyAddress\(r\)"/.test(PANEL));
check('copyAddress копирует именно адрес',
  /copyTextToClipboard\(String\(r\.address\)\)/.test(PANEL));
check('подписи кнопки — из локалей',
  /t\('bots_catalog_copy'\)/.test(PANEL) && /t\('bots_catalog_copied'\)/.test(PANEL));

console.log('');
console.log('ИТОГО: ' + pass + ' pass, ' + fail + ' fail');
process.exit(fail ? 1 : 0);
