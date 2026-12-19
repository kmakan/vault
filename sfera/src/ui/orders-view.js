// Контроллер экрана заказов Sfera: состояние формы и действия-вызовы Rust.
// Правила шагов/сумм/квитанций остаются в Rust; здесь только оркестрация UI.
import { computed, onMounted, ref } from 'vue';
import * as OrdersRules from './orders-view-helpers.js';

export function createOrdersViewController(props) {
// Заказы: очередь, шаги и настройки. Какие шаги доступны, решает Rust
// (`allowed` в DTO); здесь только выбор заказа и передача введённых данных.

const price = (kopecks) => OrdersRules.price(kopecks);
const when = (ts) => OrdersRules.when(ts);
const invoiceVerdict = (order) => OrdersRules.invoiceVerdict(order, props.api);
const orderFacts = (order) => OrdersRules.orderFacts(order, props.api);
const orderHasProblem = (order) => OrdersRules.orderHasProblem(order);
const invoiceVerdictClass = (order) => OrdersRules.invoiceVerdictClass(order);
const contactLabel = (fp) => OrdersRules.contactLabel(fp, props.state);
const toKopecks = (text) => OrdersRules.toKopecks(text);
const parseLabels = (text) => OrdersRules.parseLabels(text);
const toSlot = (startText, endText) => OrdersRules.toSlot(startText, endText);
const catalogLabel = (item) => OrdersRules.catalogLabel(item, props.api);

const selected = ref('');
const filter = ref('');
const busy = ref(false);
const labelsDraft = ref('');
const autoReplyDraft = ref('');
const invoiceAmount = ref('');
const payAmount = ref('');
const receiptJson = ref('');
const providerKey = ref('');
const refundJson = ref('');
const cancelNote = ref('');
const history = ref([]);
const deliveryReport = ref(null);
const refundReceipt = ref(null);
const providerKeySetting = ref('');
const autoReplyLabel = ref('');
const autoReplyText = ref('');
const autoReplies = ref([]);
const newSeller = ref('');
const newSku = ref('');
const newQty = ref('1');
const newNote = ref('');
const newSlotStart = ref('');
const newSlotEnd = ref('');
const manualSku = ref(false);
const cardRecipient = ref('');
const cardReport = ref(null);

const statusFilters = ['Requested', 'Accepted', 'Invoiced', 'Paid', 'Fulfilled', 'Cancelled'];
const orders = computed(() => props.state.orders ?? []);
const contacts = computed(() => props.state.contacts ?? []);
const current = computed(() => orders.value.find((o) => o.order_id === selected.value) ?? null);
const receipt = computed(() => (selected.value ? props.state.receipts?.[selected.value] : null));

// Каталог продавца — подписанная карточка, принятая почтой. Карточку ищет
// Rust по автору книги, здесь только выбор записи для показанного контакта:
// никаких правил о цене и наличии в JS нет.
const sellerCatalog = computed(() => {
  const card = (props.state.peerCards ?? []).find(
    (entry) => entry?.card?.author?.fp === newSeller.value,
  );
  return card?.card?.catalog ?? [];
});

onMounted(async () => {
  await Promise.all([
    props.api.loadOrders(filter.value || null, null),
    props.api.loadOrderSettings(),
    props.api.loadPeerBusinessCards(),
  ]);
  providerKeySetting.value = props.state.paymentProvider ?? '';
  autoReplies.value = await props.api.loadAutoReplies();
});

function can(step) {
  return Boolean(current.value?.allowed?.includes(step));
}

// Имя второй стороны берём из своей книги контактов; отпечаток остаётся
// запасным вариантом, чтобы заказ не стал безымянным.
function resetDrafts() {
  labelsDraft.value = '';
  autoReplyDraft.value = '';
  invoiceAmount.value = '';
  payAmount.value = '';
  receiptJson.value = '';
  providerKey.value = '';
  refundJson.value = '';
  cancelNote.value = '';
  history.value = [];
  deliveryReport.value = null;
  refundReceipt.value = null;
}

async function openOrder(order) {
  selected.value = order.order_id;
  resetDrafts();
  history.value = await props.api.loadOrderHistory(order.order_id);
}

async function refresh() {
  await props.api.loadOrders(filter.value || null, null);
  if (selected.value) history.value = await props.api.loadOrderHistory(selected.value);
}

// Заказы приходят почтой: явный цикл приёма прямо на экране, чтобы не искать
// его в контактах.
function checkMail() {
  return run(async () => {
    await props.api.receiveInbox();
    await refresh();
  });
}

function run(action) {
  if (busy.value) return;
  busy.value = true;
  props.state.error = null;
  return action()
    .catch((error) => {
      props.state.error = String(error?.message ?? error);
    })
    .finally(() => {
      busy.value = false;
    });
}

function now() {
  return Math.floor(Date.now() / 1000);
}

// datetime-local → unix-секунды. Это граница формы: допустимость интервала
// (start < end) проверяет ядро.
// Заявка уходит выбранному контакту. SKU и количество — данные формы; цена и
// допустимость шага остаются за ядром.
function createRequest() {
  return run(async () => {
    const quantity = Number(newQty.value);
    if (!newSeller.value || !newSku.value.trim() || !Number.isInteger(quantity) || quantity < 1) {
      return;
    }
    const event = await props.api.createOrder(
      [{ sku: newSku.value.trim(), quantity }],
      toSlot(newSlotStart.value, newSlotEnd.value),
      newNote.value.trim() || null,
      now(),
      newSeller.value,
    );
    if (manualSku.value || !sellerCatalog.value.length) newSku.value = '';
    newQty.value = '1';
    newNote.value = '';
    newSlotStart.value = '';
    newSlotEnd.value = '';
    selected.value = event.order_id;
    deliveryReport.value = await props.api.deliverOrder(event.order_id, now());
    await refresh();
  });
}

function accept() {
  return run(async () => {
    await props.api.acceptOrder(
      selected.value,
      now(),
      parseLabels(labelsDraft.value),
      autoReplyDraft.value.trim() || null,
    );
    await refresh();
  });
}

function invoice() {
  return run(async () => {
    await props.api.invoiceOrder(
      selected.value,
      now(),
      toKopecks(invoiceAmount.value),
      current.value.items,
    );
    await refresh();
  });
}

function pay() {
  return run(async () => {
    await props.api.payOrder(selected.value, now(), toKopecks(payAmount.value));
    await refresh();
  });
}

function attachReceipt() {
  return run(async () => {
    await props.api.attachPaymentProof(
      selected.value,
      receiptJson.value,
      providerKey.value.trim() || props.state.paymentProvider || '',
      now(),
    );
    await refresh();
  });
}

function deliver() {
  return run(async () => {
    deliveryReport.value = await props.api.deliverOrder(selected.value, now());
    await refresh();
  });
}

function fulfill() {
  return run(async () => {
    await props.api.fulfillOrder(selected.value, now());
    await refresh();
  });
}

// Частичный возврат не закрывает заказ: возвращаем часть, остаток остаётся
// видимым. Решение «сколько» принимает провайдер, а допустимость — ядро.
async function partialRefund() {
  if (!selected.value) return;
  if (!refundJson.value.trim()) return;
  busy.value = true;
  try {
    await props.api.partialRefundOrder(selected.value, refundJson.value, now());
  } finally {
    busy.value = false;
  }
}

function refund() {
  return run(async () => {
    await props.api.refundOrder(
      selected.value,
      refundJson.value,
      providerKey.value.trim() || props.state.paymentProvider || '',
      now(),
    );
    await refresh();
  });
}

function cancel() {
  return run(async () => {
    await props.api.cancelOrder(selected.value, now(), cancelNote.value.trim() || null);
    await refresh();
  });
}

function showReceipt() {
  return run(() => props.api.loadReceipt(selected.value));
}

function showRefundReceipt() {
  return run(async () => {
    refundReceipt.value = await props.api.loadRefundReceipt(selected.value);
  });
}

function toggleRequireReceipt(event) {
  const enabled = event.target.checked;
  return run(() => props.api.setRequireReceipt(enabled));
}

function saveProvider() {
  return run(async () => {
    await props.api.setPaymentProvider(providerKeySetting.value.trim());
    await props.api.loadOrderSettings();
    providerKeySetting.value = props.state.paymentProvider ?? '';
  });
}

function saveAutoReply() {
  return run(async () => {
    autoReplies.value = await props.api.setAutoReply(
      autoReplyLabel.value.trim(),
      autoReplyText.value.trim(),
    );
    autoReplyLabel.value = '';
    autoReplyText.value = '';
  });
}

// Продавец отправляет свою подписанную карточку контакту. Отчёт приходит
// из Rust: «без адресного материала» здесь не превращается в «отправлено».
// Разослать каталог всем контактам: отчёт о доставке считает ядро, экран
// только показывает результат.
async function shareCardToAll() {
  busy.value = true;
  try {
    cardReport.value = await props.api.deliverBusinessCardToContacts(now());
  } finally {
    busy.value = false;
  }
}

function shareCard() {
  return run(async () => {
    if (!cardRecipient.value) return;
    cardReport.value = await props.api.deliverBusinessCard(cardRecipient.value, now());
  });
}

  return {
    selected,
    filter,
    busy,
    labelsDraft,
    autoReplyDraft,
    invoiceAmount,
    payAmount,
    receiptJson,
    providerKey,
    refundJson,
    cancelNote,
    history,
    deliveryReport,
    refundReceipt,
    providerKeySetting,
    autoReplyLabel,
    autoReplyText,
    autoReplies,
    newSeller,
    newSku,
    newQty,
    newNote,
    newSlotStart,
    newSlotEnd,
    manualSku,
    cardRecipient,
    cardReport,
    statusFilters,
    orders,
    contacts,
    current,
    receipt,
    sellerCatalog,
    can,
    price,
    when,
    invoiceVerdict,
    orderFacts,
    orderHasProblem,
    invoiceVerdictClass,
    contactLabel,
    toKopecks,
    parseLabels,
    resetDrafts,
    openOrder,
    refresh,
    checkMail,
    run,
    now,
    toSlot,
    createRequest,
    accept,
    invoice,
    pay,
    attachReceipt,
    deliver,
    fulfill,
    partialRefund,
    refund,
    cancel,
    showReceipt,
    showRefundReceipt,
    toggleRequireReceipt,
    saveProvider,
    saveAutoReply,
    shareCardToAll,
    shareCard,
    catalogLabel
  };
}
