<script setup>
// Заказы: очередь, шаги и настройки. Контроллер — в ui/orders-view.js.
import { createOrdersViewController } from '../ui/orders-view.js';

const props = defineProps({ state: Object, api: Object });
const {
  selected, filter, busy, labelsDraft, autoReplyDraft, invoiceAmount, payAmount,
  receiptJson, providerKey, refundJson, cancelNote, history, deliveryReport,
  refundReceipt, providerKeySetting, autoReplyLabel, autoReplyText, autoReplies,
  newSeller, newSku, newQty, newNote, newSlotStart, newSlotEnd, manualSku,
  cardRecipient, cardReport, statusFilters, orders, contacts, current, receipt,
  sellerCatalog, can, price, when, invoiceVerdict, orderFacts, orderHasProblem,
  invoiceVerdictClass, contactLabel, toKopecks, parseLabels, resetDrafts,
  openOrder, refresh, checkMail, run, now, toSlot, createRequest, accept,
  invoice, pay, attachReceipt, deliver, fulfill, partialRefund, refund, cancel,
  showReceipt, showRefundReceipt, toggleRequireReceipt, saveProvider,
  saveAutoReply, shareCardToAll, shareCard, catalogLabel,
} = createOrdersViewController(props);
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
