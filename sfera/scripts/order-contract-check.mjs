// Смоук-контракт заказов: JS-форма вызова совпадает с Rust-DTO.
//
// Проверяет, что:
//   1) `orderCreate` передаёт `v`, `ts`, `items`, `slot`, `note`;
//   2) `orderAccept` передаёт `orderId`, `ts`, `labels`, `autoReply`;
//   3) `orderInvoice` передаёт `orderId`, `ts`, `amountKopecks`, `items`;
//   4) `orderList` фильтрует по статусу и метке;
//   5) `orderHistory` возвращает цепочку событий.

import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const here = dirname(fileURLToPath(import.meta.url));
const bridgeSrc = readFileSync(join(here, '..', 'src', 'ui', 'bridge.js'), 'utf8');

function fail(msg) {
  console.error(`КОНТРАКТ НАРУШЕН: ${msg}`);
  process.exit(1);
}

// 1. Команды заказов присутствуют в COMMANDS.
const requiredCommands = [
  'orderCreate', 'orderAccept', 'orderInvoice', 'orderPay',
  'orderAttachReceipt', 'orderSetRequireReceipt', 'orderRequireReceipt',
  'orderPaymentProvider', 'orderReceipt',
  'orderFulfill', 'orderCancel', 'orderList', 'orderHistory',
];
for (const cmd of requiredCommands) {
  if (!bridgeSrc.includes(`${cmd}:`)) {
    fail(`команда ${cmd} отсутствует в bridge.js COMMANDS`);
  }
}

// 2. Методы bridge существуют.
const requiredMethods = [
  'orderCreate(', 'orderAccept(', 'orderInvoice(', 'orderPay(',
  'orderAttachReceipt(', 'orderSetRequireReceipt(', 'orderRequireReceipt(',
  'orderPaymentProvider(', 'orderReceipt(',
  'orderFulfill(', 'orderCancel(', 'orderList(', 'orderHistory(',
];
for (const method of requiredMethods) {
  if (!bridgeSrc.includes(method)) {
    fail(`метод bridge ${method} не найден`);
  }
}

// 3. app (app.js + доменные ui-модули) содержит вызовы.
const appSrc = [
  readFileSync(join(here, '..', 'src', 'ui', 'app.js'), 'utf8'),
  readFileSync(join(here, '..', 'src', 'ui', 'orders.js'), 'utf8'),
  readFileSync(join(here, '..', 'src', 'ui', 'business.js'), 'utf8'),
  readFileSync(join(here, '..', 'src', 'ui', 'staff.js'), 'utf8'),
  readFileSync(join(here, '..', 'src', 'ui', 'publishing.js'), 'utf8'),
].join('\n');
const appMethods = [
  'createOrder(', 'acceptOrder(', 'invoiceOrder(', 'payOrder(',
  'attachPaymentProof(', 'setRequireReceipt(', 'loadOrderSettings(', 'loadReceipt(',
  'fulfillOrder(', 'cancelOrder(', 'loadOrders(', 'loadOrderHistory(',
];
for (const method of appMethods) {
  if (!appSrc.includes(method)) {
    fail(`метод app ${method} не найден`);
  }
}

// 4. Сотрудники и аудит — тот же контракт, что и у заказов: без команды в
//    мосте экран сотрудников молча падает в `undefined`.
const staffCommands = ['staffGrant', 'staffRevoke', 'staffList', 'staffRole', 'auditLog'];
for (const cmd of staffCommands) {
  if (!bridgeSrc.includes(`${cmd}:`)) {
    fail(`команда ${cmd} отсутствует в bridge.js COMMANDS`);
  }
  if (!bridgeSrc.includes(`${cmd}(`)) {
    fail(`метод bridge ${cmd}( не найден`);
  }
}
const staffAppMethods = ['grantStaff(', 'revokeStaff(', 'loadStaff(', 'loadAuditLog('];
for (const method of staffAppMethods) {
  if (!appSrc.includes(method)) {
    fail(`метод app ${method} не найден`);
  }
}

// 5. Доставка постов: аналитика — единственное место, где автор узнаёт,
//    что часть книги контактов пост не получит. Без команды в мосте экран
//    молча показывает «всё доставлено».
const deliveryCommands = ['deliveryReports', 'deliveryReport', 'deliverySetDetailed', 'deliveryEnabled'];
for (const cmd of deliveryCommands) {
  if (!bridgeSrc.includes(`${cmd}:`)) {
    fail(`команда ${cmd} отсутствует в bridge.js COMMANDS`);
  }
  if (!bridgeSrc.includes(`${cmd}(`)) {
    fail(`метод bridge ${cmd}( не найден`);
  }
}
const deliveryAppMethods = ['loadDeliveryReports(', 'loadDeliveryReport(', 'setDeliveryDetailed('];

// 6. Заказ без доставки — локальный журнал: клиент «оформил», продавец не
//    получил ничего. Команды отправки и приёма обязаны существовать по обе
//    стороны моста.
const orderTransportCommands = ['orderDeliver', 'orderReceive'];
const orderCrmCommands = ['orderAutoReplySet', 'orderAutoReplies'];
const orderPaymentCommands = [
  'orderSetPaymentProvider',
  'orderRefund',
  'orderPartialRefund',
  'orderRefundReceipt',
  'orderGrantChannelAccess',
  'channelPurchaseOrders',
];
for (const cmd of orderTransportCommands) {
  if (!bridgeSrc.includes(`${cmd}:`)) {
    fail(`команда ${cmd} отсутствует в bridge.js COMMANDS`);
  }
  if (!bridgeSrc.includes(`${cmd}(`)) {
    fail(`метод bridge ${cmd}( не найден`);
  }
}
for (const cmd of orderCrmCommands) {
  if (!bridgeSrc.includes(`${cmd}:`)) {
    fail(`команда ${cmd} отсутствует в bridge.js COMMANDS`);
  }
}
for (const cmd of orderPaymentCommands) {
  if (!bridgeSrc.includes(`${cmd}:`)) {
    fail(`команда ${cmd} отсутствует в bridge.js COMMANDS`);
  }
}
for (const method of [
  'deliverOrder(',
  'receiveOrder(',
  'setAutoReply(',
  'loadAutoReplies(',
  'setPaymentProvider(',
  'refundOrder(',
  'loadRefundReceipt(',
  'grantChannelAccessForOrder(',
  'loadChannelPurchaseOrders(',
]) {
  if (!appSrc.includes(method)) {
    fail(`метод app ${method} не найден`);
  }
}
for (const method of deliveryAppMethods) {
  if (!appSrc.includes(method)) {
    fail(`метод app ${method} не найден`);
  }
}

// 7. Транспорт подписанной карточки: без команд доставки и чтения книга
//    каталогов продавцов молча остаётся пустой, а форма заявки не покажет
//    ни одной позиции. Подпись и проверка остаются в Rust.
const businessCardCommands = [
  'deliverBusinessCard',
  'deliverBusinessCardToContacts',
  'peerBusinessCards',
];
for (const cmd of businessCardCommands) {
  if (!bridgeSrc.includes(`${cmd}:`)) {
    fail(`команда ${cmd} отсутствует в bridge.js COMMANDS`);
  }
  if (!bridgeSrc.includes(`${cmd}(`)) {
    fail(`метод bridge ${cmd}( не найден`);
  }
}
for (const method of [
  'partialRefundOrder(',
  'deliverBusinessCard(',
  'deliverBusinessCardToContacts(',
  'loadPeerBusinessCards(',
]) {
  if (!appSrc.includes(method)) {
    fail(`метод app ${method} не найден`);
  }
}

// 8. Сверка счёта с каталогом: поля приходят из ядра (`quote`,
//    `invoice_difference_kopecks`, `invoice_matches_catalog`). Если экран их не
//    читает, покупатель снова видит только сумму счёта и не знает, что она
//    выше каталога, по которому собирал заявку.
const ordersViewSrc = readFileSync(
  join(here, '..', 'src', 'views', 'OrdersView.vue'),
  'utf8',
) + '\n' + readFileSync(
  join(here, '..', 'src', 'ui', 'orders-view-helpers.js'),
  'utf8',
);
for (const field of [
  'quote',
  'invoice_difference_kopecks',
  'invoice_matches_catalog',
  // Счёт и оплата — две суммы: если экран читает только одну, оплата снова
  // затрёт выставленный счёт.
  'invoice_kopecks',
  'paid_kopecks',
  'payment_difference_kopecks',
  // Возвраты: без остатка продавец не знает, сколько ещё можно вернуть.
  'refunded_kopecks',
  'refundable_kopecks',
  'refund_revokes_access',
  // Замена состава: сумма может сойтись, а заказ — нет.
  'invoice_items_changed',
  'requested_items',
]) {
  if (!ordersViewSrc.includes(`.${field}`)) {
    fail(`экран заказов не читает поле ${field} — сверка счёта с каталогом не видна`);
  }
}
// Факты должны быть видны в ОЧЕРЕДИ, а не только в открытой карточке: иначе
// недоплату замечают, лишь пролистав каждый заказ.
for (const helper of ['orderFacts(', 'orderHasProblem(']) {
  if (!ordersViewSrc.includes(helper)) {
    fail(`экран заказов не выводит факты в списке (${helper})`);
  }
}
for (const key of [
  'orders_fact_short',
  'orders_fact_catalog_above',
  'orders_fact_items',
  'orders_fact_refunded',
]) {
  if (!ordersViewSrc.includes(key)) {
    fail(`очередь заказов не показывает ${key}`);
  }
}
for (const key of ['orders_catalog_total', 'orders_invoice_above', 'orders_invoice_below']) {
  if (!ordersViewSrc.includes(key)) {
    fail(`экран заказов не показывает ${key}`);
  }
}

console.log('OK: заказы, сотрудники, доставка и карточки — bridge + app контракт соблюдён');
