// Смоук кодов ошибок.
//
// Гейт feature-coverage требует смоук на каждый файл в src/features. Здесь
// проверяется то, что легко сломать незаметно:
//   · код ошибки становится ключом локали предсказуемо (`applet.no_file` →
//     `err_applet_no_file`), иначе перевод «не находится» и человек видит код;
//   · перевод применяется с подстановками (`{kb}`, `{status}`);
//   · отсутствие перевода НЕ прячет проблему: возвращается код, а не пустая
//     строка — иначе ошибка исчезает с экрана;
//   · обычная ошибка (текст от Rust) проходит как есть, без попытки перевода.
//
// Тест на ДЕФЕКТ: если `errorText` начнёт возвращать пустую строку при
// отсутствующем ключе или перестанет подставлять данные, пользователь увидит
// либо ничего, либо «err_applet_too_big» — оба случая ловятся здесь.
import { writeFileSync, mkdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/errors-smoke-mocks';
mkdirSync(MOCKS, { recursive: true });

// Копия модуля без изменений: у него нет внешних импортов, и это тоже проверка —
// логика не должна зависеть от i18n (иначе смоук без DOM падал бы).
const src = readFileSync(path.join(ROOT, 'src/lib/errors.js'), 'utf8');
if (/from\s+['"].*i18n/.test(src)) {
  console.log('  ✗ errors.js импортирует i18n — логика не должна зависеть от интерфейса');
  process.exit(1);
}
const modPath = path.join(MOCKS, 'errors-under-test.mjs');
writeFileSync(modPath, src);
const mod = await import(pathToFileURL(modPath).href);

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

// Переводчик из «локали»: ключ → текст с подстановкой.
const DICT = {
  err_applet_no_file: 'Файл не выбран',
  err_applet_too_big: 'Пакет больше {kb} КиБ',
  err_applet_catalog_unavailable: 'Каталог недоступен: HTTP {status}',
};
const t = (key, params) => {
  const s = DICT[key];
  if (s === undefined) return key;
  return params ? s.replace(/\{(\w+)\}/g, (w, n) => (n in params ? String(params[n]) : w)) : s;
};

check('код → ключ локали', mod.errorKey('applet.no_file') === 'err_applet_no_file', mod.errorKey('applet.no_file'));
check('дефис тоже заменяется', mod.errorKey('applet.no-file') === 'err_applet_no_file');

check('простой код переводится', mod.errorText('applet.no_file', t) === 'Файл не выбран');
check('подстановка размера работает', mod.errorText(mod.fail('applet.too_big', { kb: 3000 }), t) === 'Пакет больше 3000 КиБ');
check(
  'подстановка HTTP-статуса',
  mod.errorText(mod.fail('applet.catalog_unavailable', { status: 404 }), t) === 'Каталог недоступен: HTTP 404'
);

check('без перевода возвращается код, а не пусто', mod.errorText('applet.unknown_case', t) === 'applet.unknown_case');
check('без переводчика возвращается код', mod.errorText('applet.no_file') === 'applet.no_file');

check('текст от Rust проходит как есть', mod.errorText(new Error('соединение закрыто'), t) === 'соединение закрыто');
check('пустое значение не превращается в мусор', mod.errorText('', t) === '' && mod.errorText(null, t) === '');

check('fail сохраняет код в message', mod.fail('applet.no_file').message === 'applet.no_file');
check('fail сохраняет данные подстановки', mod.fail('applet.too_big', { kb: 1 }).params.kb === 1);
check('код распознаётся как код', mod.isErrorCode('applet.no_file') && !mod.isErrorCode('Файл не выбран'));

console.log(`\n=== errors-smoke: ${passed} passed, ${failed} failed ===`);
process.exit(failed ? 1 : 0);
