//! Проверка контракта витрины: экспорт HTML не должен существовать только в ядре.
//!
//! Правило то же, что у заказов: команда, объявленная в Rust, обязана иметь
//! строку в bridge.js и метод в app.js. Иначе кнопка «экспорт витрины» молча
//! ничего не делает, а тесты ядра при этом зелёные.

import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

// Корень можно подменить: так проверка контракта проверяется сама —
// на дереве, где метод удалён, она обязана упасть.
const root =
  process.env.SFERA_CONTRACT_ROOT ?? join(dirname(fileURLToPath(import.meta.url)), '..');
const read = (path) => readFileSync(join(root, path), 'utf8');

const bridge = read('src/ui/bridge.js');
const app = read('src/ui/app.js') + '\n' + read('src/ui/orders.js');
const ffi = read('crates/social-ffi/src/lib.rs');

const problems = [];
const require = (ok, message) => {
  if (!ok) problems.push(message);
};

for (const [command, constant] of [
  ['social_business_storefront', 'businessStorefront'],
  ['social_business_storefront_html', 'businessStorefrontHtml'],
]) {
  const rustDefinitions = ffi.split(`fn ${command}(`).length - 1;
  require(rustDefinitions >= 1, `команда ${command} не объявлена в social-ffi`);
  require(
    ffi.includes(`        ${command},`),
    `команда ${command} не зарегистрирована в generate_handler!`,
  );
  require(
    bridge.includes(`${constant}: '${command}'`),
    `bridge.js: нет соответствия ${constant} → ${command}`,
  );
}

// Второй параметр (аватар) необязателен: проверяем имя метода и первый аргумент.
require(
  /storefrontHtml\(exportedAt[,)]/.test(bridge),
  'bridge.js: нет метода storefrontHtml(exportedAt)',
);
require(
  /async storefrontHtml\(exportedAt[,)]/.test(app),
  'app.js: нет метода storefrontHtml(exportedAt)',
);

if (problems.length > 0) {
  console.error('FAIL: контракт витрины нарушен');
  for (const problem of problems) console.error(` — ${problem}`);
  process.exit(1);
}

console.log('OK: витрина — HTML-команда есть в ядре, мосту и приложении');
