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
import path from 'node:path';
import * as B from '../src/features/bot-catalog.js';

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

console.log('');
console.log('ИТОГО: ' + pass + ' pass, ' + fail + ' fail');
process.exit(fail ? 1 : 0);
