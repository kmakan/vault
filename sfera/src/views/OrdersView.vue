<script setup>
// Заказы: очередь, шаги и настройки. Какие шаги доступны, решает Rust
// (`allowed` в DTO); здесь только выбор заказа и передача введённых данных.
import { computed, onMounted, ref } from 'vue';

const props = defineProps({ state: Object, api: Object });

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

function price(kopecks) {
  return kopecks == null ? '—' : `${(kopecks / 100).toFixed(2)} ₽`;
}

function when(ts) {
  return ts ? new Date(ts * 1000).toLocaleString() : '—';
}

// Счёт против каталога. Текст считает ядро (`quote`/`invoice_difference_kopecks`
// в DTO), экран только переводит разницу в слова: покупатель должен видеть,
// что счёт выше или ниже каталога, ещё до оплаты.
function invoiceVerdict(order) {
  if (!order?.quote || order.invoice_difference_kopecks == null) return '';
  const diff = order.invoice_difference_kopecks;
  if (diff === 0 && order.invoice_matches_catalog) {
    return props.api.t('orders_invoice_matches');
  }
  if (diff > 0) {
    return props.api.t('orders_invoice_above', { amount: price(diff) });
  }
  if (diff < 0) {
    return props.api.t('orders_invoice_below', { amount: price(-diff) });
  }
  return '';
}

// Короткие факты для очереди: недоплата, счёт ≠ каталог, состав ≠ заявка,
// возврат. Считает ядро — здесь только слова, поэтому JS не решает, «плохо»
// это или нет.
function orderFacts(order) {
  const facts = [];
  const diff = order?.payment_difference_kopecks;
  if (diff != null && diff < 0) {
    facts.push(props.api.t('orders_fact_short', { amount: price(-diff) }));
  }
  const catalogGap = order?.invoice_difference_kopecks;
  if (catalogGap) {
    facts.push(
      props.api.t(
        catalogGap > 0 ? 'orders_fact_catalog_above' : 'orders_fact_catalog_below',
        { amount: price(Math.abs(catalogGap)) },
      ),
    );
  }
  if (order?.invoice_items_changed) facts.push(props.api.t('orders_fact_items'));
  if (order?.refunded_kopecks > 0) {
    facts.push(props.api.t('orders_fact_refunded', { amount: price(order.refunded_kopecks) }));
  }
  return facts;
}

function orderHasProblem(order) {
  const diff = order?.payment_difference_kopecks;
  return Boolean((diff != null && diff < 0) || order?.invoice_difference_kopecks || order?.invoice_items_changed);
}

function invoiceVerdictClass(order) {
  const diff = order?.invoice_difference_kopecks;
  if (diff == null) return 'muted';
  return diff === 0 && order.invoice_matches_catalog ? 'order-ok' : 'order-warn';
}

// Имя второй стороны берём из своей книги контактов; отпечаток остаётся
// запасным вариантом, чтобы заказ не стал безымянным.
function contactLabel(fp) {
  if (!fp) return '';
  const name = props.state.contactProfiles?.[fp]?.profile?.display_name;
  return name ? `${name} (${fp})` : fp;
}

// Ввод цены — граница формы: человек пишет рубли, Rust получает копейки.
// Решение о допустимой сумме принимает ядро (сверка со счётом).
function toKopecks(text) {
  const value = Number(String(text).replace(',', '.').trim());
  if (!Number.isFinite(value) || value < 0) throw new Error('amount required');
  return Math.round(value * 100);
}

function parseLabels(text) {
  return String(text)
    .split(',')
    .map((label) => label.trim())
    .filter(Boolean);
}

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
function toSlot(startText, endText) {
  if (!startText && !endText) return null;
  if (!startText || !endText) return null;
  const start = Math.floor(new Date(startText).getTime() / 1000);
  const end = Math.floor(new Date(endText).getTime() / 1000);
  if (!Number.isFinite(start) || !Number.isFinite(end)) return null;
  return { start, end };
}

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

function catalogLabel(item) {
  const stock = item.in_stock ? '' : ` · ${props.api.t('orders_catalog_out_of_stock')}`;
  return `${item.title} · ${price(item.price_kopecks)} · ${item.sku}${stock}`;
}
</script>

<template>
  <section class="view orders-view">
    <h2>{{ api.t('orders_title') }}</h2>
    <p class="muted">{{ api.t('orders_hint') }}</p>
    <p v-if="state.error" class="error" role="alert">{{ state.error }}</p>

    <div class="order-layout">
      <div class="order-queue">
        <div class="order-toolbar">
          <select v-model="filter" @change="refresh">
            <option value="">{{ api.t('orders_filter_all') }}</option>
            <option v-for="status in statusFilters" :key="status" :value="status">
              {{ api.t(`order_status_${status.toLowerCase()}`) }}
            </option>
          </select>
          <button type="button" class="secondary" :disabled="busy" @click="refresh">
            {{ api.t('orders_refresh') }}
          </button>
          <button type="button" class="secondary" :disabled="busy" @click="checkMail">
            {{ api.t('orders_check_mail') }}
          </button>
        </div>
        <form class="card order-form" @submit.prevent="createRequest">
          <h4>{{ api.t('orders_create_title') }}</h4>
          <p class="muted">{{ api.t('orders_create_hint') }}</p>
          <p v-if="!contacts.length" class="muted">{{ api.t('orders_create_no_contacts') }}</p>
          <p v-if="newSeller && !sellerCatalog.length" class="muted">
            {{ api.t('orders_catalog_empty') }}
          </p>
          <select v-model="newSeller" :disabled="!contacts.length">
            <option value="">{{ api.t('orders_create_seller') }}</option>
            <option v-for="contact in contacts" :key="contact.fp" :value="contact.fp">
              {{ contactLabel(contact.fp) }}
            </option>
          </select>
          <template v-if="sellerCatalog.length && !manualSku">
            <span class="muted">{{ api.t('orders_catalog') }}</span>
            <select v-model="newSku">
              <option value="">{{ api.t('orders_catalog_select') }}</option>
              <option v-for="item in sellerCatalog" :key="item.sku" :value="item.sku">
                {{ catalogLabel(item) }}
              </option>
            </select>
            <button type="button" class="link-button" @click="manualSku = true">
              {{ api.t('orders_catalog_manual') }}
            </button>
          </template>
          <template v-else>
            <input v-model="newSku" :placeholder="api.t('orders_create_sku')" />
            <button
              v-if="sellerCatalog.length"
              type="button"
              class="link-button"
              @click="manualSku = false"
            >
              {{ api.t('orders_catalog_select') }}
            </button>
          </template>
          <input v-model="newQty" type="number" min="1" :placeholder="api.t('orders_create_qty')" />
          <input v-model="newNote" :placeholder="api.t('orders_create_note')" />
          <label class="order-slot">
            <span class="muted">{{ api.t('orders_create_slot_start') }}</span>
            <input v-model="newSlotStart" type="datetime-local" />
          </label>
          <label class="order-slot">
            <span class="muted">{{ api.t('orders_create_slot_end') }}</span>
            <input v-model="newSlotEnd" type="datetime-local" />
          </label>
          <button
            type="submit"
            class="primary"
            :disabled="busy || !newSeller || !newSku.trim() || Number(newQty) < 1
              || (!!newSlotStart !== !!newSlotEnd)"
          >
            {{ api.t('orders_create_action') }}
          </button>
        </form>
        <p v-if="!orders.length" class="muted">{{ api.t('orders_empty') }}</p>
        <button
          v-for="order in orders"
          :key="order.order_id"
          type="button"
          class="card order-card"
          :class="{ active: selected === order.order_id }"
          @click="openOrder(order)"
        >
          <strong>{{ api.t(`order_status_${order.status.toLowerCase()}`) }}</strong>
          <span v-if="order.counterparty" class="muted">{{ contactLabel(order.counterparty) }}</span>
          <span class="muted">{{ order.order_id }}</span>
          <span class="muted">{{ price(order.amount_kopecks) }} · {{ when(order.ts) }}</span>
          <!-- Что не так с заказом, видно в очереди, а не только в карточке:
               иначе недоплату замечают, лишь открыв каждый заказ подряд. -->
          <span
            v-if="orderFacts(order).length"
            class="order-facts"
            :class="orderHasProblem(order) ? 'order-warn' : 'muted'"
          >
            {{ orderFacts(order).join(' · ') }}
          </span>
        </button>
      </div>

      <div v-if="current" class="order-detail">
        <h3>{{ current.order_id }}</h3>
        <p class="muted">
          {{ api.t('order_status') }}: {{ api.t(`order_status_${current.status.toLowerCase()}`) }}
          · {{ price(current.amount_kopecks) }} · {{ when(current.ts) }}
        </p>
        <p v-if="current.counterparty" class="muted">
          {{ api.t('orders_counterparty') }}: {{ contactLabel(current.counterparty) }}
        </p>
        <p v-if="current.invoice_kopecks != null" class="muted">
          {{ api.t('orders_invoice_sum') }}: {{ price(current.invoice_kopecks) }}
          <template v-if="current.paid_kopecks != null">
            · {{ api.t('orders_paid_sum') }}: {{ price(current.paid_kopecks) }}
          </template>
        </p>
        <p v-if="current.refunded_kopecks > 0" class="muted">
          {{ api.t('order_refunded') }}: {{ price(current.refunded_kopecks) }}
        </p>
        <p v-if="current.payment_difference_kopecks < 0" class="order-warn">
          {{ api.t('orders_payment_short', { amount: price(-current.payment_difference_kopecks) }) }}
        </p>
        <ul class="order-items">
          <li v-for="(item, index) in current.items" :key="index">
            <code>{{ item.sku }}</code> × {{ item.quantity }}
          </li>
        </ul>
        <p v-if="current.invoice_items_changed" class="order-warn">
          {{ api.t('orders_items_changed') }}
          <template v-if="current.requested_items?.length">
            · {{ api.t('orders_requested_items') }}:
            <code v-for="(item, index) in current.requested_items" :key="index">
              {{ item.sku }} × {{ item.quantity }}
            </code>
          </template>
        </p>
        <p v-if="current.quote" class="muted">
          {{ api.t('orders_catalog_total') }}: {{ price(current.quote.total_kopecks) }}
          <template v-if="!current.quote.complete">
            · {{ api.t('orders_catalog_incomplete') }}
          </template>
        </p>
        <p v-if="current.quote?.unknown?.length" class="muted">
          {{ api.t('orders_catalog_unknown') }}:
          <code v-for="sku in current.quote.unknown" :key="sku">{{ sku }}</code>
        </p>
        <p v-if="current.quote?.out_of_stock?.length" class="muted">
          {{ api.t('orders_catalog_out_of_stock') }}:
          <code v-for="sku in current.quote.out_of_stock" :key="sku">{{ sku }}</code>
        </p>
        <p v-if="invoiceVerdict(current)" :class="invoiceVerdictClass(current)">
          {{ invoiceVerdict(current) }}
        </p>
        <p v-if="current.labels?.length" class="muted">
          {{ api.t('order_labels') }}: {{ current.labels.join(', ') }}
        </p>
        <p v-if="current.note" class="muted">{{ api.t('order_note') }}: {{ current.note }}</p>
        <p v-if="current.auto_reply" class="muted">
          {{ api.t('order_auto_reply') }}: {{ current.auto_reply }}
        </p>
        <p v-if="current.slot" class="muted">
          {{ api.t('order_slot') }}: {{ when(current.slot.start) }} — {{ when(current.slot.end) }}
        </p>

        <section v-if="can('accept')" class="card order-form">
          <h4>{{ api.t('order_accept') }}</h4>
          <p class="muted">{{ api.t('order_accept_hint') }}</p>
          <input v-model="labelsDraft" :placeholder="api.t('order_accept_labels')" />
          <textarea v-model="autoReplyDraft" :placeholder="api.t('order_accept_auto_reply')" rows="2" />
          <button type="button" class="primary" :disabled="busy" @click="accept">
            {{ api.t('order_accept_action') }}
          </button>
        </section>

        <section v-if="can('invoice')" class="card order-form">
          <h4>{{ api.t('order_invoice') }}</h4>
          <p class="muted">{{ api.t('order_invoice_hint') }}</p>
          <input v-model="invoiceAmount" inputmode="decimal" :placeholder="api.t('order_invoice_amount')" />
          <button type="button" class="primary" :disabled="busy" @click="invoice">
            {{ api.t('order_invoice_action') }}
          </button>
        </section>

        <section v-if="can('pay')" class="card order-form">
          <h4>{{ api.t('order_pay') }}</h4>
          <p class="muted">{{ api.t('order_pay_hint') }}</p>
          <input v-model="payAmount" inputmode="decimal" :placeholder="api.t('order_pay_amount')" />
          <button type="button" class="primary" :disabled="busy" @click="pay">
            {{ api.t('order_pay_action') }}
          </button>
        </section>

        <section v-if="can('attach_receipt')" class="card order-form">
          <h4>{{ api.t('order_attach') }}</h4>
          <p class="muted">{{ api.t('order_attach_hint') }}</p>
          <textarea v-model="receiptJson" :placeholder="api.t('order_attach_json')" rows="3" />
          <input v-model="providerKey" :placeholder="api.t('order_attach_provider')" />
          <button type="button" class="primary" :disabled="busy" @click="attachReceipt">
            {{ api.t('order_attach_action') }}
          </button>
        </section>

        <section class="card order-form">
          <h4>{{ api.t('order_history') }}</h4>
          <p v-if="!history.length" class="muted">{{ api.t('order_history_empty') }}</p>
          <ol v-else class="order-history">
            <li v-for="event in history" :key="`${event.ts}:${event.status}`">
              {{ when(event.ts) }} · {{ api.t(`order_status_${event.status.toLowerCase()}`) }}
            </li>
          </ol>
        </section>

        <section class="card order-form">
          <button type="button" class="secondary" :disabled="busy" @click="showReceipt">
            {{ api.t('order_receipt_show') }}
          </button>
          <pre v-if="receipt" class="order-json">{{ JSON.stringify(receipt, null, 2) }}</pre>
          <p v-else class="muted">{{ api.t('order_receipt_empty') }}</p>
        </section>

        <section v-if="can('deliver')" class="card order-form">
          <h4>{{ api.t('order_deliver') }}</h4>
          <button type="button" class="secondary" :disabled="busy" @click="deliver">
            {{ api.t('order_deliver_action') }}
          </button>
          <p v-if="deliveryReport" class="muted">
            {{ api.t('order_deliver_report', {
              sealed: deliveryReport.sealed,
              skipped: deliveryReport.skipped,
              failed: deliveryReport.failed,
            }) }}
          </p>
        </section>

        <section v-if="can('fulfill')" class="card order-form">
          <h4>{{ api.t('order_fulfill') }}</h4>
          <button type="button" class="primary" :disabled="busy" @click="fulfill">
            {{ api.t('order_fulfill_action') }}
          </button>
        </section>

        <section v-if="can('refund')" class="card order-form">
          <h4>{{ api.t('order_refund') }}</h4>
          <p class="muted">{{ api.t('order_refund_hint') }}</p>
          <textarea v-model="refundJson" :placeholder="api.t('order_refund_json')" rows="3" />
          <input v-model="providerKey" :placeholder="api.t('order_attach_provider')" />
          <button type="button" class="primary" :disabled="busy" @click="refund">
            {{ api.t('order_refund_action') }}
          </button>
          <button
            type="button"
            :disabled="busy"
            @click="partialRefund"
          >
            {{ api.t('order_partial_refund_action') }}
          </button>
          <p v-if="current.refund_revokes_access" class="order-warn">
            {{ api.t('order_refund_revokes_access') }}
          </p>
          <p v-if="current.refundable_kopecks != null" class="muted">
            {{ api.t('order_refund_left') }}: {{ price(current.refundable_kopecks) }}
          </p>
          <button type="button" class="secondary" :disabled="busy" @click="showRefundReceipt">
            {{ api.t('order_refund_receipt_show') }}
          </button>
          <pre v-if="refundReceipt" class="order-json">{{ JSON.stringify(refundReceipt, null, 2) }}</pre>
        </section>

        <section v-if="can('cancel')" class="card order-form">
          <h4>{{ api.t('order_cancel') }}</h4>
          <input v-model="cancelNote" :placeholder="api.t('order_cancel_note')" />
          <button type="button" class="secondary" :disabled="busy" @click="cancel">
            {{ api.t('order_cancel_action') }}
          </button>
        </section>
      </div>
      <p v-else class="muted order-select-hint">{{ api.t('orders_select_hint') }}</p>
    </div>

    <section class="card order-form order-settings">
      <h3>{{ api.t('orders_settings') }}</h3>
      <p class="muted">{{ api.t('orders_settings_hint') }}</p>
      <label class="order-check">
        <input
          type="checkbox"
          :checked="state.requireReceipt"
          :disabled="busy"
          @change="toggleRequireReceipt"
        />
        {{ api.t('orders_require_receipt') }}
      </label>
      <input v-model="providerKeySetting" :placeholder="api.t('orders_provider_key')" />
      <p class="muted">
        {{ state.paymentProvider ? api.t('orders_provider_set') : api.t('orders_provider_none') }}
      </p>
      <button type="button" class="secondary" :disabled="busy" @click="saveProvider">
        {{ api.t('orders_provider_save') }}
      </button>

      <h4>{{ api.t('orders_share_card') }}</h4>
      <p class="muted">{{ api.t('orders_share_card_hint') }}</p>
      <p v-if="!state.businessCard" class="muted">{{ api.t('orders_share_card_none') }}</p>
      <select v-model="cardRecipient" :disabled="!contacts.length || !state.businessCard">
        <option value="">{{ api.t('orders_create_seller') }}</option>
        <option v-for="contact in contacts" :key="contact.fp" :value="contact.fp">
          {{ contactLabel(contact.fp) }}
        </option>
      </select>
      <button
        type="button"
        class="secondary"
        :disabled="busy || !cardRecipient || !state.businessCard"
        @click="shareCard"
      >
        {{ api.t('orders_share_card_action') }}
      </button>
      <button
        type="button"
        class="secondary"
        :disabled="busy || !state.businessCard || !contacts.length"
        @click="shareCardToAll"
      >
        {{ api.t('orders_share_card_all_action') }}
      </button>
      <p v-if="cardReport" class="muted">
        {{ api.t('orders_share_card_report', {
          sealed: cardReport.sealed,
          skipped: cardReport.skipped,
          failed: cardReport.failed,
        }) }}
      </p>

      <h4>{{ api.t('orders_auto_reply') }}</h4>
      <p v-if="!autoReplies.length" class="muted">{{ api.t('orders_auto_reply_empty') }}</p>
      <ul v-else class="order-items">
        <li v-for="rule in autoReplies" :key="rule.label ?? ''">
          <code>{{ rule.label ?? '—' }}</code>: {{ rule.text }}
        </li>
      </ul>
      <input v-model="autoReplyLabel" :placeholder="api.t('orders_auto_reply_label')" />
      <textarea v-model="autoReplyText" :placeholder="api.t('orders_auto_reply_text')" rows="2" />
      <button type="button" class="secondary" :disabled="busy" @click="saveAutoReply">
        {{ api.t('orders_auto_reply_save') }}
      </button>
    </section>
  </section>
</template>

<style scoped>
.order-layout {
  display: grid;
  grid-template-columns: minmax(220px, 320px) 1fr;
  gap: 16px;
}
.order-queue { display: flex; flex-direction: column; gap: 8px; }
.order-toolbar { display: flex; gap: 8px; }
.order-card {
  text-align: left;
  cursor: pointer;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.order-card.active { border-color: var(--accent-primary); }
.order-facts { font-size: .8125rem; }
.order-detail { display: flex; flex-direction: column; gap: 10px; }
.order-form { display: flex; flex-direction: column; gap: 8px; }
.order-form input, .order-form textarea { width: 100%; box-sizing: border-box; }
.order-items { margin: 0; padding-left: 18px; display: grid; gap: 4px; }
/* Счёт против каталога: расхождение должно бросаться в глаза, совпадение —
   успокаивать, а не сливаться с подписями. */
.order-warn { color: var(--accent-warn, #e0a347); margin: 0; }
.order-ok { color: var(--accent-ok, #4caf7d); margin: 0; }
.order-history { margin: 0; padding-left: 18px; display: grid; gap: 4px; }
.order-check { display: flex; align-items: center; gap: 8px; }
.order-check input { width: auto; }
.order-slot { display: flex; flex-direction: column; gap: 4px; }
.link-button {
  align-self: flex-start;
  background: none;
  border: 0;
  padding: 0;
  color: var(--accent-primary);
  cursor: pointer;
  font-size: .875rem;
  text-decoration: underline;
}
.order-json {
  max-height: 260px;
  overflow: auto;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}
.order-settings { margin-top: 16px; }
.order-select-hint { align-self: start; }
@media (max-width: 720px) {
  .order-layout { grid-template-columns: 1fr; }
}
</style>
