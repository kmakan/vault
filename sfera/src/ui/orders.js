// Заказы, брони и настройки заказов Sfera: тонкие вызовы Rust-команд.
// Правила шагов/сумм/квитанций остаются в Rust; здесь только вызов и обновление state.
export function createOrdersApi({ state, bridge, clock, load }) {
  return {
    // ── Заявки / заказы / брони ──────────────────────────────────────────
    // `to` — отпечаток продавца: без него заказ остаётся локальным черновиком
    // и `deliverOrder` не найдёт вторую сторону.
    async createOrder(items, slot, note, ts, to = null) {
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const event = await bridge.orderCreate({ v: state.apiVersion, ts, items, slot, note, to });
      await load('orders', () => bridge.orderList(null, null));
      return event;
    },

    async acceptOrder(orderId, ts, labels, autoReply) {
      const event = await bridge.orderAccept(orderId, ts, labels, autoReply);
      await load('orders', () => bridge.orderList(null, null));
      return event;
    },

    async invoiceOrder(orderId, ts, amountKopecks, items) {
      const event = await bridge.orderInvoice(orderId, ts, amountKopecks, items);
      await load('orders', () => bridge.orderList(null, null));
      return event;
    },

    async payOrder(orderId, ts, amountKopecks) {
      const event = await bridge.orderPay(orderId, ts, amountKopecks);
      await load('orders', () => bridge.orderList(null, null));
      return event;
    },

    /** Принять квитанцию провайдера: сумму и ключ сверяет Rust. */
    async attachPaymentProof(orderId, receiptJson, providerPubKeyHex, ts) {
      const event = await bridge.orderAttachReceipt(
        orderId,
        receiptJson,
        providerPubKeyHex,
        ts,
      );
      await load('orders', () => bridge.orderList(null, null));
      return event;
    },

    async setRequireReceipt(enabled) {
      state.requireReceipt = await bridge.orderSetRequireReceipt(enabled);
      return state.requireReceipt;
    },

    // Текущее состояние настроек заказов: экран показывает факт из Rust,
    // а не своё представление о том, «как должно быть».
    async loadOrderSettings() {
      state.requireReceipt = await bridge.orderRequireReceipt();
      state.paymentProvider = await bridge.orderPaymentProvider();
      return { requireReceipt: state.requireReceipt, paymentProvider: state.paymentProvider };
    },

    async loadReceipt(orderId) {
      const receipt = await bridge.orderReceipt(orderId);
      state.receipts = { ...(state.receipts || {}), [orderId]: receipt };
      return receipt;
    },

    // --- Доставка постов: только знание отправителя, без подтверждений прочтения ---

    async loadDeliveryReports() {
      state.delivery = await bridge.deliveryReports();
      state.deliveryEnabled = await bridge.deliveryEnabled();
      return state.delivery;
    },

    async loadDeliveryReport(id) {
      return bridge.deliveryReport(id);
    },

    // Отправить последнее событие заказа второй стороне. Возвращает отчёт
    // о доставке: контакт без адресного материала — заказ не ушёл.
    async deliverOrder(orderId, ts) {
      const report = await bridge.orderDeliver(orderId, ts);
      await load('orders', () => bridge.orderList(null, null));
      return report;
    },

    // Покупка подписки на канал: право выдаётся по оплаченному заказу
    // (Paid + принятая квитанция + позиция channel:<id>:<months>).
    async grantChannelAccessForOrder(orderId, now) {
      const result = await bridge.orderGrantChannelAccess(orderId, now);
      await load('orders', () => bridge.orderList(null, null));
      return result;
    },

    // Что можно выдать по каналу: только оплаченные и ещё не выданные заказы,
    // отобранные ядром. UI рисует список, не проверяя ни SKU, ни квитанцию.
    async loadChannelPurchaseOrders(channelId) {
      const orders = await bridge.channelPurchaseOrders(channelId);
      state.channelOrders = { ...state.channelOrders, [channelId]: orders };
      return orders;
    },

    // Возврат по оплаченному заказу: квитанция возврата проверяется ядром,
    // UI передаёт документ провайдера и обновляет очередь.
    async refundOrder(orderId, refundJson, providerPubKeyHex, ts) {
      const event = await bridge.orderRefund(
        orderId,
        refundJson,
        providerPubKeyHex,
        ts,
      );
      await load('orders', () => bridge.orderList(null, null));
      // Возврат мог отозвать доступ к каналу: список каналов перезагружаем
      // сразу, иначе человек видит старый состав до переключения вкладки.
      await load('paidChannels', () => bridge.paidChannels());
      return event;
    },

    async loadRefundReceipt(orderId) {
      return bridge.orderRefundReceipt(orderId);
    },

    // Частичный возврат: сумма меньше оплаты, заказ остаётся оплаченным.
    // Ядро проверяет остаток, UI показывает, сколько ещё можно вернуть.
    async partialRefundOrder(orderId, refundJson, ts) {
      const left = await bridge.orderPartialRefund(orderId, refundJson, ts);
      await load('orders', () => bridge.orderList(null, null));
      return left;
    },

    // Доверенный ключ платёжного провайдера: без него квитанции в конверте
    // события «оплачено» не принимаются, хотя само событие принимается.
    async setPaymentProvider(providerPubKeyHex) {
      const provider = await bridge.orderSetPaymentProvider(providerPubKeyHex);
      state.paymentProvider = provider;
      return provider;
    },

    // Шаблон автоответа CRM. Текст выбирает ядро: явный текст человека
    // побеждает шаблон, иначе берётся шаблон метки, иначе — без меток.
    // Готовая страница витрины для статического хостинга: экранирование и
    // запрет не-https ссылок делает ядро, UI только отдаёт файл.
    async storefrontHtml(exportedAt, avatar = null) {
      return bridge.storefrontHtml(exportedAt, avatar);
    },

    async setAutoReply(label, text) {
      const rules = await bridge.orderAutoReplySet(label, text);
      this.autoReplies = rules;
      return rules;
    },

    async loadAutoReplies() {
      this.autoReplies = await bridge.orderAutoReplies();
      return this.autoReplies;
    },

    // Принять событие заказа из конверта: подпись и место в цепочке проверяет
    // ядро, JS передаёт только конверт и адресные ключи получателя.
    async receiveOrder(envelopeJson, recipientX25519PrivateHex, recipientPqSeedHex) {
      const status = await bridge.orderReceive(
        envelopeJson,
        recipientX25519PrivateHex,
        recipientPqSeedHex,
      );
      await load('orders', () => bridge.orderList(null, null));
      return status;
    },

    // Согласие на поимённый разбор. Отзыв стирает уже собранные имена —
    // это делает ядро, а не UI.
    async setDeliveryDetailed(enabled) {
      state.deliveryEnabled = await bridge.deliverySetDetailed(enabled);
      state.delivery = await bridge.deliveryReports();
      return state.deliveryEnabled;
    },

    async fulfillOrder(orderId, ts) {
      const event = await bridge.orderFulfill(orderId, ts);
      await load('orders', () => bridge.orderList(null, null));
      return event;
    },

    async cancelOrder(orderId, ts, note) {
      const event = await bridge.orderCancel(orderId, ts, note);
      await load('orders', () => bridge.orderList(null, null));
      return event;
    },

    async loadOrders(status, label) {
      state.orders = await bridge.orderList(status, label);
      return state.orders;
    },

    async loadOrderHistory(orderId) {
      return bridge.orderHistory(orderId);
    },
  };
}
