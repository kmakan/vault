// Sfera UI: состояние экранов. Только оркестрация вызовов Rust —
// правила, форматы, права и цены остаются в Rust (ADR-006 §9.3).
// Модуль не трогает DOM, поэтому проверяется в node без GUI.

import { reactive } from 'vue';
import { createShell } from './shell.js';
import { hasLocale, translate } from '../locales/index.js';
import { THEMES } from '../themes/index.js';

const DRAFT_KEY = 'sfera.draft';

export function createAppState({
  bridge,
  locale = 'ru',
  theme = 'dark',
  clock = () => Math.floor(Date.now() / 1000),
} = {}) {
  if (!bridge) throw new Error('bridge required');

  // Таймер presence-сердцебиения (мс-время, см. social-presence).
  let heartbeatTimer = null;

  const shell = createShell();
  // Реактивный объект создаётся здесь: все методы замыкаются на него же.
  // Если обернуть state снаружи в main.js, появится Proxy рядом с обычным
  // объектом и вкладки не будут переключаться (GUI-приёмка 21.11).
  const state = reactive({
    locale: hasLocale(locale) ? locale : 'en',
    theme: THEMES[theme] ? theme : 'dark',
    tab: shell.active(),
    apiVersion: null,
    // Черновик композера живёт в состоянии приложения: вкладки монтируются
    // заново, а набранный текст терять нельзя (продукт §3.3).
    draft: '',
    link: null,
    identity: null,
    // Свой профиль (подписанный конверт). Форма редактирует его, подпись
    // и порядок «новее побеждает» остаются в Rust.
    myProfile: null,
    // Выбранный, но ещё не сохранённый аватар: ссылка на блоб без ключа.
    avatarDraft: null,
    feed: [],
    // Публичные каналы: DTO из Rust, подписи и проверки не в JS.
    publicChannels: [],
    publicChannelViews: {},
    publicComments: {},
    publicSyncReports: {},
    license: null,
    licenseActive: false,
    businessCard: null,
    businessDomainVerified: false,
    // Подписанные карточки контактов: покупатель выбирает SKU из каталога
    // продавца, а не вводит его руками. Список целиком приходит из Rust.
    peerCards: [],
    orders: [],
    // Настройки заказов приходят из Rust: «требовать квитанцию» и доверенный
    // ключ провайдера — состояние книги, а не догадка интерфейса.
    requireReceipt: false,
    paymentProvider: null,
    receipts: {},
    // Оплаченные заказы, по которым доступ к каналу ещё не выдан. Список
    // считает Rust: форму SKU и признаки покупки JS не разбирает.
    channelOrders: {},
    staff: [],
    staffRole: null,
    auditLog: [],
    // Отчёты о доставке: счётчики всегда, имена — только при согласии.
    delivery: [],
    deliveryEnabled: false,
    // Платные каналы: ключи, права и расшифровка остаются в Rust. Пакет
    // доступа — только транспорт для передачи подписчику, открытого ключа
    // в нём нет.
    paidChannels: [],
    paidChannelViews: {},
    paidOwnPosts: {},
    paidBundles: {},
    paidInbox: [],
    paidInboxPosts: {},
    // Обсуждение по id поста: готовые подписанные события из Rust.
    discussions: {},
    contacts: [],
    // Принятые по IMAP профили по fingerprint; avatar — только data URL
    // из Rust, ключ и манифест в состоянии JS не появляются.
    contactProfiles: {},
    contactAvatars: {},
    // Пресеты прав по ролям приходят из social-rights через FFI.
    roleOptions: [],
    audiences: [],
    // Состав сфер по id: отпечатки и эпоха. Ключи остаются в Rust.
    audienceMembers: {},
    caps: null,
    // Честное состояние очереди: чисел и флага транспорта достаточно, чтобы
    // не выдавать локальную публикацию за доставку.
    sync: null,
    lastSyncAt: null,
    receiveReport: null,
    // Результаты загрузки: ключ файла живёт здесь только до публикации,
    // затем уходит в E2E-манифест и очищается.
    uploads: [],
    library: [],
    // Миниатюры по blob_id: маленький data URL для плитки/ленты. Полный
    // файл по-прежнему открывается отдельным вызовом.
    thumbs: {},
    // Открытый файл: содержимое уже расшифровано в Rust. `previewUrl` —
    // только способ показать картинку; для остальных типов он пуст.
    preview: null,
    previewUrl: null,
    error: null,
  });

  async function load(key, fn) {
    try {
      state[key] = await fn();
      return state[key];
    } catch (e) {
      state.error = String(e?.message ?? e);
      return null;
    }
  }

  // Миниатюры не критичны: ошибка одного превью не должна ронять экран.
  async function loadThumbs() {
    const ids = new Set();
    for (const item of state.library ?? []) {
      if (item.thumb_blob_id) ids.add(item.blob_id);
    }
    for (const entry of state.feed ?? []) {
      for (const m of entry.post?.post?.media ?? []) {
        if (m.thumb_blob_id) ids.add(m.blob_id);
      }
    }
    for (const id of ids) {
      if (state.thumbs[id]) continue;
      try {
        const content = await bridge.libraryThumb(id);
        if (content) {
          state.thumbs[id] = `data:${content.mime};base64,${content.data_base64}`;
        }
      } catch {
        // Превью не обязательно: файл всё равно откроется по клику.
      }
    }
  }

  // Плашка синхронизации не критична: при отказе команды лента остаётся
  // рабочей, а время обновления показывают локальные часы.
  async function loadSync() {
    try {
      state.sync = await bridge.syncStatus(clock());
    } catch {
      state.sync = null;
    }
    state.lastSyncAt = clock();
  }

  // Чтение файла и base64 — граница UI: байты дальше шифрует Rust.
  function readBase64(file) {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result).split(',')[1] ?? '');
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(file);
    });
  }

  // Принятый профиль — именно по fingerprint из подписанного конверта,
  // не по адресу письма. AvatarRef сам не содержит profile_id, поэтому его
  // вычисляет Rust в DTO (UI не повторяет хеш).
  async function loadContactProfile(fp) {
    try {
      const profile = await bridge.profile(fp);
      state.contactProfiles[fp] = profile;
      if (profile?.profile?.avatar) {
        const content = await bridge.openReceivedAvatar(profile.profile.avatar.profile_id);
        state.contactAvatars[fp] = `data:${content.mime};base64,${content.data_base64}`;
      } else {
        delete state.contactAvatars[fp];
      }
      return profile;
    } catch (e) {
      state.error = String(e?.message ?? e);
      return null;
    }
  }

  async function loadDiscussion(postId) {
    if (!postId) return null;
    try {
      const dto = await bridge.discussion(postId);
      state.discussions[postId] = dto;
      return dto;
    } catch (e) {
      state.error = String(e?.message ?? e);
      return null;
    }
  }

  async function loadAllDiscussions() {
    await Promise.all((state.feed ?? []).map((entry) => loadDiscussion(entry.id)));
  }

  // Состав сферы: отпечатки и эпоха приходят из Rust, ключи не покидают ядро.
  async function fetchAudienceMembers(id) {
    try {
      const dto = await bridge.audienceMembers(id);
      state.audienceMembers[id] = dto;
      return dto;
    } catch (e) {
      state.error = String(e?.message ?? e);
      return null;
    }
  }

  return {
    state,
    loadThumbs,
    loadAudienceMembers: fetchAudienceMembers,

    t(key, params) {
      return translate(state.locale, key, params);
    },

    setLocale(code) {
      if (!hasLocale(code)) return false;
      state.locale = code;
      return true;
    },

    setTheme(id) {
      if (!THEMES[id]) return false;
      state.theme = id;
      return true;
    },

    themeVars() {
      return THEMES[state.theme].vars;
    },

    /// Жалоба на контент (RuStore §3.5).
    ///
    /// Текст письма собирает Rust: форма того, что увидит оператор, — контракт,
    /// а не деталь вёрстки. Здесь только сбор полей из DTO и вызов.
    async blockAuthor(fp) {
      return bridge.blockAuthor(fp);
    },

    async unblockAuthor(fp) {
      return bridge.unblockAuthor(fp);
    },

    async reportContent(entry, reason = null) {
      state.error = null;
      const post = entry?.post?.post ?? {};
      const author = post.author ?? {};
      try {
        await bridge.reportContent({
          postId: post.id ?? entry?.id ?? null,
          authorFp: author.fp ?? null,
          postTs: post.ts ?? null,
          body: post.body ?? null,
          reason: reason ?? null,
          reporterFp: state.identity?.fp ?? null,
        });
        return true;
      } catch (e) {
        state.error = String(e?.message ?? e);
        return false;
      }
    },

    openTab(id) {
      const ok = shell.select(id);
      if (ok) state.tab = shell.active();
      return ok;
    },

    // Сохранение черновика — состояние UI, а не протокол: текст не подписы-
    // вается и в Rust не уходит до публикации.
    setDraft(text) {
      state.draft = String(text ?? '');
      if (typeof localStorage !== 'undefined') {
        try {
          localStorage.setItem(DRAFT_KEY, state.draft);
        } catch {
          // Приватный режим или квота: черновик живёт до конца сессии.
        }
      }
    },

    tabs() {
      return shell.tabs();
    },

    async init() {
      state.error = null;
      if (typeof localStorage !== 'undefined') {
        try {
          state.draft = localStorage.getItem(DRAFT_KEY) ?? '';
        } catch {
          // Черновик необязателен: без хранилища начинаем с пустой формы.
        }
      }
      state.apiVersion = await bridge.apiVersion();
      await Promise.all([
        load('link', () => bridge.linkStatus()),
        load('identity', () => bridge.identity()),
        load('feed', () => bridge.feed()),
        load('publicChannels', () => bridge.publicChannels()),
        load('paidChannels', () => bridge.paidChannels()),
        load('paidInbox', () => bridge.paidInbox(clock())),
        load('contacts', () => bridge.contacts()),
        load('roleOptions', () => bridge.roleOptions()),
        load('audiences', () => bridge.audiences()),
        load('caps', () => bridge.storeCaps()),
        load('library', () => bridge.libraryItems()),
        load('license', () => bridge.license()),
        load('licenseActive', () => bridge.licenseActive(clock())),
        load('accountKind', () => bridge.accountKind()),
        load('publicAccounts', () => bridge.publicAccounts()),
      ]);
      await loadThumbs();
      await loadSync();
      if (state.identity?.fp) {
        await load('myProfile', () => bridge.profile(state.identity.fp));
        state.avatarDraft = state.myProfile?.profile?.avatar ?? null;
        // Heartbeat presence: сразу и каждые 60 с (TTL 180 с — три пропуска = офлайн).
        this.publishPresence();
        if (typeof setInterval === 'function' && !heartbeatTimer) {
          heartbeatTimer = setInterval(() => { this.publishPresence(); }, 60000);
          if (heartbeatTimer.unref) heartbeatTimer.unref();
        }
      }
      await Promise.all((state.audiences ?? []).map((a) => fetchAudienceMembers(a.id)));
      await Promise.all((state.contacts ?? []).map((c) => loadContactProfile(c.fp)));
      await loadAllDiscussions();
      return state;
    },

    loadFeed: async () => {
      const feed = await load('feed', () => bridge.feed());
      await loadThumbs();
      await loadSync();
      await loadAllDiscussions();
      return feed;
    },
    loadContacts: () => load('contacts', () => bridge.contacts()),
    loadContactProfile,
    loadDiscussion,

    loadPublicChannels: () => load('publicChannels', () => bridge.publicChannels()),

    async loadPublicChannel(id) {
      const view = await bridge.publicChannel(id);
      state.publicChannelViews[id] = view;
      return view;
    },

    async createPublicChannel(id, title, description = '') {
      if (!id || !title) throw new Error('channel id and title required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const created = await bridge.createPublicChannel({
        v: state.apiVersion, id, title, description, now: clock(),
      });
      await load('publicChannels', () => bridge.publicChannels());
      return created;
    },

    async updatePublicChannel(id, title, description = '') {
      if (!id || !title) throw new Error('channel id and title required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const updated = await bridge.updatePublicChannel({ v: state.apiVersion, id, title, description });
      state.publicChannels = state.publicChannels.map((channel) => channel.id === id ? updated : channel);
      if (state.publicChannelViews[id]) state.publicChannelViews[id].channel = updated;
      return updated;
    },

    async setCreatorCatalog(channelId, plans) {
      if (!channelId || !plans?.length || state.apiVersion == null) {
        throw new Error('channel and plans required');
      }
      const catalog = await bridge.setCreatorCatalog({
        v: state.apiVersion, channel_id: channelId, plans,
      });
      if (state.publicChannelViews[channelId]) state.publicChannelViews[channelId].catalog = catalog;
      return catalog;
    },

    async clearCreatorCatalog(channelId) {
      if (!channelId || state.apiVersion == null) throw new Error('bridge not initialized');
      const updated = await bridge.clearCreatorCatalog({ v: state.apiVersion, channel_id: channelId });
      state.publicChannels = state.publicChannels.map((channel) => channel.id === channelId ? updated : channel);
      if (state.publicChannelViews[channelId]) {
        state.publicChannelViews[channelId].catalog = null;
        state.publicChannelViews[channelId].channel = updated;
      }
      return updated;
    },

    loadPaidChannels: () => load('paidChannels', () => bridge.paidChannels()),
    loadPaidInbox: () => load('paidInbox', () => bridge.paidInbox(clock())),
    loadLicense: () => load('license', () => bridge.license()),
    loadLicenseActive: () => load('licenseActive', () => bridge.licenseActive(clock())),

    async requestLicense(deviceSeed, deviceFp, ts, nonce, deviceCert) {
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      return bridge.licenseRequest({
        v: state.apiVersion,
        device_seed: deviceSeed,
        device_fp: deviceFp,
        ts,
        nonce,
        device_cert: deviceCert,
      });
    },

    async grantLicense(status, body) {
      const grant = await bridge.licenseGrant(status, body);
      state.license = grant;
      state.licenseActive = await bridge.licenseActive(clock());
      return grant;
    },

    async fetchLicense(baseUrl, ts, nonce) {
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const grant = await bridge.fetchLicense({
        v: state.apiVersion,
        base_url: baseUrl,
        ts,
        nonce,
      });
      state.license = grant;
      state.licenseActive = await bridge.licenseActive(clock());
      return grant;
    },

    async setBusinessCard(category, hours, contacts, catalog, links, domain, ts) {
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const card = await bridge.setBusinessCard({
        v: state.apiVersion,
        category,
        hours,
        contacts,
        catalog,
        links,
        domain,
        ts,
      });
      state.businessCard = card;
      return card;
    },

    async loadBusinessCard() {
      state.businessCard = await bridge.businessCard();
      return state.businessCard;
    },

    async businessExpectedTxt() {
      return bridge.businessExpectedTxt();
    },

    async verifyBusinessDomain(response) {
      const verified = await bridge.businessVerifyDomain(response);
      state.businessDomainVerified = verified;
      return verified;
    },

    async exportStorefront(exportedAt) {
      return bridge.businessStorefront(exportedAt);
    },

    // Отправить свою подписанную карточку контакту: каталог доедет тому, кто
    // будет оформлять заявку. Отчёт о доставке — знание отправителя из Rust.
    // Рассылка каталога всей книге контактов: продавец меняет цены — и должен
    // видеть, кому материал не ушёл, а не догадываться.
    async deliverBusinessCardToContacts(ts) {
      const report = await bridge.deliverBusinessCardToContacts(ts);
      await load('deliveryReports', () => bridge.deliveryReports());
      return report;
    },

    async deliverBusinessCard(peer, ts) {
      const report = await bridge.deliverBusinessCard(peer, ts);
      return report;
    },

    // Каталоги продавцов после приёма почты. Индексацию по автору и выбор
    // «какую карточку показать» делает экран по данным из Rust, без правил
    // о цене и наличии: это просто список подписанных карточек.
    async loadPeerBusinessCards() {
      state.peerCards = await bridge.peerBusinessCards();
      return state.peerCards;
    },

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

    // ── Сотрудники и аудит ───────────────────────────────────────────────
    async grantStaff(staffFp, role, label, ts) {
      const member = await bridge.staffGrant(staffFp, role, label, ts);
      await load('staff', () => bridge.staffList());
      return member;
    },

    async revokeStaff(staffFp, ts) {
      await bridge.staffRevoke(staffFp, ts);
      await load('staff', () => bridge.staffList());
    },

    async loadStaff() {
      state.staff = await bridge.staffList();
      state.staffRole = await bridge.staffRole();
      return state.staff;
    },

    async loadAuditLog() {
      state.auditLog = await bridge.auditLog();
      return state.auditLog;
    },

    async loadPaidChannel(id) {
      const view = await bridge.paidChannel(id);
      state.paidChannelViews[id] = view;
      return view;
    },

    async createPaidChannel(id, title) {
      if (!id || !title) throw new Error('paid channel id and title required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const created = await bridge.createPaidChannel({ v: state.apiVersion, id, title });
      await load('paidChannels', () => bridge.paidChannels());
      state.paidChannelViews[id] = await bridge.paidChannel(id);
      return created;
    },

    async addPaidSubscriber(channelId, fp) {
      if (!channelId || !fp) throw new Error('channel and fingerprint required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const view = await bridge.addPaidSubscriber({
        v: state.apiVersion, channel_id: channelId, fp, ts: clock(),
      });
      state.paidChannelViews[channelId] = view;
      await load('paidChannels', () => bridge.paidChannels());
      return view;
    },

    async removePaidSubscriber(channelId, fp) {
      if (!channelId || !fp) throw new Error('channel and fingerprint required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const view = await bridge.removePaidSubscriber({
        v: state.apiVersion, channel_id: channelId, fp, ts: clock(),
      });
      state.paidChannelViews[channelId] = view;
      await load('paidChannels', () => bridge.paidChannels());
      return view;
    },

    async loadPaidOwnPosts(channelId) {
      if (!channelId) throw new Error('channel required');
      const posts = await bridge.paidOwnPosts(channelId);
      state.paidOwnPosts[channelId] = posts;
      return posts;
    },

    async publishPaidPost(channelId, body) {
      if (!channelId || !body) throw new Error('channel and body required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const ts = clock();
      const post = await bridge.publishPaidPost({
        v: state.apiVersion, channel_id: channelId, body, ts, now: ts,
      });
      state.paidOwnPosts[channelId] = await bridge.paidOwnPosts(channelId);
      await load('paidChannels', () => bridge.paidChannels());
      return post;
    },

    async grantPaidAccess(channelId, subject, plan, months) {
      if (!channelId || !subject || !plan || !months) {
        throw new Error('channel, subscriber, plan and months required');
      }
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const granted = await bridge.grantPaidAccess({
        v: state.apiVersion,
        channel_id: channelId,
        subject,
        plan,
        months: Number(months),
        now: clock(),
      });
      state.paidBundles[channelId] = granted.bundle;
      // Срок права виден в списке подписчиков — обновляем вид канала.
      state.paidChannelViews[channelId] = await bridge.paidChannel(channelId);
      return granted;
    },

    async importPaidBundle(bundle) {
      if (!bundle || state.apiVersion == null) {
        throw new Error('bundle and initialized bridge required');
      }
      const summary = await bridge.importPaidBundle({
        v: state.apiVersion, bundle, now: clock(),
      });
      await load('paidInbox', () => bridge.paidInbox(clock()));
      return summary;
    },

    async openPaidInboxPost(channelId, postId) {
      if (!channelId || !postId) throw new Error('channel and post required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const post = await bridge.openPaidInboxPost({
        v: state.apiVersion, channel_id: channelId, post_id: postId, now: clock(),
      });
      state.paidInboxPosts[`${channelId}/${postId}`] = post;
      return post;
    },

    async publishPublicPost(channelId, body, media = []) {
      if (!channelId || !body) throw new Error('channel and body required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const ts = clock();
      const post = await bridge.publishPublicPost({
        v: state.apiVersion, channel_id: channelId, ts, body, media, now: ts,
      });
      await load('publicChannels', () => bridge.publicChannels());
      await load('feed', () => bridge.feed());
      state.publicChannelViews[channelId] = await bridge.publicChannel(channelId);
      return post;
    },

    async uploadPublicMedia(blobId, baseUrl, uploadToken) {
      if (!blobId || state.apiVersion == null) throw new Error('library blob and bridge required');
      return bridge.uploadPublicMedia({
        v: state.apiVersion, blob_id: blobId, base_url: baseUrl, upload_token: uploadToken,
      });
    },

    async submitPublicComment(channelId, post, body, baseUrl, parentId = null) {
      if (!channelId || !post || !body.trim() || state.apiVersion == null) throw new Error('comment target and text required');
      const comment = await bridge.submitPublicComment({
        v: state.apiVersion, channel_id: channelId, post: post.signed, parent_id: parentId, ts: clock(), body, base_url: baseUrl,
      });
      const key = `${channelId}/${comment.comment.target.post_id.to_hex()}`;
      state.publicComments[key] = await bridge.publicComments(channelId, comment.comment.target.post_id.to_hex(), baseUrl);
      return comment;
    },

    async loadPublicComments(channelId, postId, baseUrl) {
      const comments = await bridge.publicComments(channelId, postId, baseUrl);
      state.publicComments[`${channelId}/${postId}`] = comments;
      return comments;
    },

    async syncPublicChannel(channelId, baseUrl, uploadToken) {
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const report = await bridge.syncPublicChannel({
        v: state.apiVersion, channel_id: channelId, base_url: baseUrl, upload_token: uploadToken,
      });
      state.publicSyncReports[channelId] = report;
      return report;
    },

    async commentOnPost(postId, body, parentId = null) {
      const now = clock();
      // ID и версию события назначает Rust: UI не вычисляет протокол.
      const signed = await bridge.commentOnPost({
        v: state.apiVersion, post_id: postId,
        parent_id: parentId, ts: now, body, media: [], now,
      });
      await loadDiscussion(postId);
      return signed;
    },

    async reactToPost(postId, emoji, removed = false) {
      const now = clock();
      const signed = await bridge.reactToPost({
        v: state.apiVersion, post_id: postId, emoji, removed, now,
      });
      await loadDiscussion(postId);
      return signed;
    },

    // Явный запрос пользователя, не фоновый цикл. Отчёт и профили читаются
    // только из Rust; внешняя доставка по-прежнему подтверждается отдельно.
    async receiveInbox() {
      const report = await bridge.receiveInbox();
      state.receiveReport = report;
      await Promise.all((state.contacts ?? []).map((c) => loadContactProfile(c.fp)));
      await load('feed', () => bridge.feed());
      await loadThumbs();
      await loadSync();
      await load('paidInbox', () => bridge.paidInbox(clock()));
      await loadAllDiscussions();
      // Каталоги продавцов приходят теми же письмами: после приёма inbox
      // форма заявки обязана увидеть свежий каталог без перезапуска.
      await load('peerCards', () => bridge.peerBusinessCards());
      return report;
    },

    // Роль меняется только у принятого контакта: состояние проверяет Rust.
    // fp и role приходят из формы, версию протокола UI не изобретает.
    async setContactRole(fp, role) {
      if (!fp || !role) throw new Error('fp and role required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      await bridge.setContactRole({ v: state.apiVersion, fp, role });
      state.contacts = await bridge.contacts();
      return state.contacts;
    },

    // Тип медиа решает Rust: UI только показывает готовую подпись.
    mediaKind(mime) {
      return bridge.mediaKind(mime);
    },

    loadProfile: async () => {
      if (!state.identity?.fp) return null;
      const profile = await load('myProfile', () => bridge.profile(state.identity.fp));
      state.avatarDraft = profile?.profile?.avatar ?? null;
      return profile;
    },

    // Имя, био и ссылки приходят из формы; подпись и валидация — в Rust.
    async saveProfile({ displayName, bio = '', links = [], extra = {} }) {
      if (!displayName || !displayName.trim()) throw new Error('display name required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const now = clock();
      const result = await bridge.setMyProfile({
        v: state.apiVersion,
        ts: now,
        display_name: displayName.trim(),
        bio,
        // Ссылка на аватар, а не его ключ: ключ остаётся в каталоге Rust.
        avatar: state.avatarDraft ?? null,
        links,
        now,
        // Широкий профиль v2 (все поля необязательные): Rust собирает v2,
        // если заполнено хоть одно; иначе идёт прежний путь v1.
        ...extra,
      });
      if (state.identity?.fp) {
        state.myProfile = await bridge.profile(state.identity.fp);
        state.avatarDraft = state.myProfile?.profile?.avatar ?? null;
      }
      return result;
    },

    // Войти в аккаунт Vault по seed (64 hex). Rust запишет identity.json и
    // перезапустит приложение — дальше Sfera работает под тем же отпечатком.
    async importAccountSeed(seedHex) {
      return bridge.importAccountSeed(String(seedHex ?? '').trim());
    },

    // Вид аккаунта: person | organization. Правило «Organization ⇒ public +
    // бизнес-карточка» проверяет Rust при сохранении профиля v2.
    async setAccountKind(kind) {
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      state.accountKind = await bridge.setAccountKind(kind);
      return state.accountKind;
    },

    // Presence: подписать «я в сети» (Rust: домен sfera-presence:v1, TTL
    // ограничен). Ошибки не роняют UI — heartbeat фоновый.
    // Опубликовать историю 24ч (текст). Время в мс (как presence), now — сек.
    async publishStory(text) {
      const now = Date.now();
      return bridge.publishStory(now, String(text ?? ''), Math.floor(now / 1000));
    },
    async myStories() {
      const fp = state.identity?.fp;
      if (!fp) return [];
      return bridge.stories(fp, Date.now());
    },
    // Лента историй: все живые (свои и контактов) на текущий момент.
    async storiesFeed() {
      return bridge.storiesAll(Date.now());
    },
    // Стикер-паки: подпись/цена/каталог — в Rust.
    async publishStickerPack(title, priceKopecks = 0, stickers = []) {
      const now = Date.now();
      const packId = [...crypto.getRandomValues(new Uint8Array(8))].map((b) => b.toString(16).padStart(2, '0')).join('');
      return bridge.publishStickerPack(now, packId, String(title ?? ''), Number(priceKopecks) || 0, stickers.map(String));
    },
    async stickerPacks() {
      return bridge.stickerPacks();
    },
    // Права на платные паки: проверка/приём/выдача — в Rust (подпись продавца).
    async issueStickerEntitlement(packId, buyerPubHex, priceKopecks) {
      return bridge.issueStickerEntitlement(String(packId ?? ''), String(buyerPubHex ?? ''), Date.now(), Number(priceKopecks) || 0);
    },
    async receiveStickerEntitlement(signedJson, packId) {
      return bridge.receiveStickerEntitlement(String(signedJson ?? ''), String(packId ?? ''));
    },
    async hasStickerEntitlement(packId, sellerFp) {
      return bridge.hasStickerEntitlement(String(packId ?? ''), String(sellerFp ?? ''));
    },
    // Избранное: локальные закладки, хранение на диске в Rust.
    async savePost(postId) {
      return bridge.savePost(String(postId ?? ''));
    },
    async unsavePost(postId) {
      return bridge.unsavePost(String(postId ?? ''));
    },
    async savedPosts() {
      return bridge.savedPosts();
    },
    // Начать покупку платного пака: заказ-конвейер Sfera (SKU/продавец — в Rust).
    async stickerOrderCreate(pack) {
      return bridge.stickerOrderCreate(JSON.stringify(pack), Date.now(), null);
    },
    // Голосовые комнаты: анонс (mesh≤4 бесплатно, sfu платно) и список открытых.
    async publishRoom(title, mode = 'mesh', maxPeers = 4) {
      const now = Date.now();
      const roomId = [...crypto.getRandomValues(new Uint8Array(8))].map((b) => b.toString(16).padStart(2, '0')).join('');
      return bridge.publishRoom(now, roomId, String(title ?? ''), mode, maxPeers, Math.floor(now / 1000));
    },
    async openRooms() {
      return bridge.rooms(Date.now());
    },
    // Управляющий кадр комнаты (из /relay/room-ws): null — это медиа-данные.
    async roomSignal(text) {
      return bridge.roomSignal(String(text ?? ''));
    },
    // План входа: { ok, mode, max_peers } или { ok: false, reason }.
    // Ключ комнаты (32 байта hex) — подпись хоста, TTL 6 ч; шифр кадров в Rust.
    async issueRoomKey(roomId, keyHex) {
      return bridge.issueRoomKey(String(roomId ?? ''), String(keyHex ?? ''), Date.now());
    },
    async roomAudioSeal(keyHex, roomId, seq, dataBase64) {
      return bridge.roomAudioSeal(String(keyHex ?? ''), String(roomId ?? ''), Number(seq) || 0, String(dataBase64 ?? ''));
    },
    async roomAudioOpen(keyHex, roomId, frameBase64) {
      return bridge.roomAudioOpen(String(keyHex ?? ''), String(roomId ?? ''), String(frameBase64 ?? ''));
    },
    // Билет на вход для участника (подписывает хост комнаты, TTL 5 мин).
    async issueRoomTicket(roomId, peerPubHex) {
      return bridge.issueRoomTicket(String(roomId ?? ''), String(peerPubHex ?? ''), Date.now());
    },
    async roomPlanJoin(room, ticket, peerFp) {
      return bridge.roomPlanJoin(JSON.stringify(room), JSON.stringify(ticket), String(peerFp ?? ''), Date.now());
    },

    async publishPresence(ttlMs = 180000) {
      if (state.apiVersion == null || !state.identity?.fp) return null;
      try {
        // presence живёт в миллисекундах Unix (clock() — секунды).
        const now = Date.now();
        const signed = await bridge.publishPresence(now, ttlMs);
        // Плюс рассылка контактам: у кого есть ключи — получат heartbeat.
        try {
          await bridge.publishPresenceContacts(now, ttlMs, Math.floor(now / 1000));
        } catch {
          // Рассылка необязательна: локальный статус уже подписан.
        }
        return signed;
      } catch {
        return null;
      }
    },

    async receivePresence(json) {
      if (state.apiVersion == null) return false;
      return bridge.receivePresence(String(json));
    },

    async presenceOf(fp, nowMs) {
      if (state.apiVersion == null || !fp) return { online: false, presence: null };
      return bridge.presence(fp, nowMs ?? Date.now());
    },

    // Заявка приходит готовой (QR/файл): ts и nonce уже в ней. UI не
    // изобретает идентичность и не обходит дедуп в social-contacts.
    // Принимаем только подписанный конверт (ADR-008): подпись закрывает подмену
    // отправителя, а привязка к приглашению — приём заявки «по чужому коду».
    async acceptInvite(signed) {
      if (!signed) throw new Error('invite required');
      const result = await bridge.acceptInvite({
        v: state.apiVersion,
        signed,
        json: '',
      });
      state.contacts = await bridge.contacts();
      return Boolean(result?.accepted);
    },
    // Заявка по чужому приглашению: seed и подпись — в Rust, наружу уходит
    // готовый конверт, который человек передаёт владельцу приглашения.
    async buildContactRequest({ invite, toFp, message = '', address = '' }) {
      if (!invite || !toFp) throw new Error('invite and to_fp required');
      const seed = new Uint8Array(16);
      crypto.getRandomValues(seed);
      const nonce = [...seed].map((b) => b.toString(16).padStart(2, '0')).join('');
      return bridge.buildRequest({
        v: state.apiVersion,
        invite,
        to_fp: toFp,
        nonce,
        message,
        address,
      });
    },
    // Приглашение в контакты: entropy генерирует платформа (ядро случайность
    // само не создаёт), срок и код считает Rust.
    async createInvite({ expiresAt = 0 } = {}) {
      const seed = new Uint8Array(32);
      crypto.getRandomValues(seed);
      const seedHex = [...seed].map((b) => b.toString(16).padStart(2, '0')).join('');
      return bridge.createInvite({
        v: state.apiVersion,
        seed_hex: seedHex,
        expires_at: expiresAt,
      });
    },
    loadAudiences: () => load('audiences', () => bridge.audiences()),

    // Сфера создаётся на устройстве: id и состав контактов приходят из формы,
    // версию протокола и правилоepoch решает Rust.
    async createAudience({ id, members = [] }) {
      if (!id || !id.trim()) throw new Error('audience id required');
      await bridge.createAudience({
        v: state.apiVersion,
        id: id.trim(),
        members,
      });
      state.audiences = await bridge.audiences();
      await fetchAudienceMembers(id.trim());
      return state.audiences;
    },

    // Состав меняется целиком: ротацию эпохи и ключа решает social-audience.
    async setAudienceMembers({ id, members = [] }) {
      if (!id) throw new Error('audience id required');
      const result = await bridge.setAudienceMembers({
        v: state.apiVersion,
        id,
        members,
      });
      state.audiences = await bridge.audiences();
      await fetchAudienceMembers(id);
      return result;
    },
    loadCaps: () => load('caps', () => bridge.storeCaps()),

    // Чтение файла и base64 — граница UI. Ключ шифрования возвращается Rust
    // и должен уйти в E2E-конверт, а не сохраняться в состоянии экрана.
    async uploadFile(file) {
      if (!file) throw new Error('file required');
      const dataBase64 = await readBase64(file);
      const result = await bridge.uploadMedia(file.type || 'application/octet-stream', dataBase64);
      state.uploads.push(result);
      state.library = await bridge.libraryItems();
      await loadThumbs();
      return result;
    },

    // Аватар — такой же шифрованный блоб, но в очередь вложений поста не
    // попадает. Ключ остаётся в каталоге Rust, поэтому превью работает и
    // после перезапуска, без повторной загрузки.
    async uploadAvatar(file) {
      if (!file) throw new Error('file required');
      if (!String(file.type || '').startsWith('image/')) {
        throw new Error('avatar must be an image');
      }
      const dataBase64 = await readBase64(file);
      const result = await bridge.uploadAvatar(file.type, dataBase64);
      state.avatarDraft = result.avatar;
      state.library = await bridge.libraryItems();
      await loadThumbs();
      return result;
    },

    clearAvatar() {
      state.avatarDraft = null;
    },

    clearUploads() {
      state.uploads = [];
    },

    loadLibrary: async () => {
      const library = await load('library', () => bridge.libraryItems());
      await loadThumbs();
      return library;
    },

    // Просмотр своего файла: расшифровка и ключ — в Rust, здесь только
    // показ уже готовых байтов. Аудио/видео не читаем целиком: WebView сам
    // запросит Range у адреса, который отдал Rust.
    async openFile(blobId) {
      const item = state.library.find((i) => i.blob_id === blobId);
      if (item && (item.kind === 'Audio' || item.kind === 'Video')) {
        const stream = await bridge.libraryStream(blobId);
        if (!stream) throw new Error('file not found');
        state.preview = {
          blob_id: stream.blob_id,
          mime: stream.mime,
          size: stream.size,
          kind: item.kind,
        };
        state.previewUrl = stream.url;
        return state.preview;
      }
      const content = await bridge.libraryOpen(blobId);
      if (!content) throw new Error('file not found');
      state.preview = content;
      // Картинка, звук и видео играются прямо в окне; для документов
      // честно говорим, что встроенного просмотра нет.
      const inline = content.kind === 'Image' || content.kind === 'Audio' || content.kind === 'Video';
      state.previewUrl = inline
        ? `data:${content.mime};base64,${content.data_base64}`
        : null;
      return content;
    },

    closePreview() {
      state.preview = null;
      state.previewUrl = null;
    },

    async forgetFile(blobId) {
      await bridge.libraryForget(blobId);
      if (state.preview?.blob_id === blobId) {
        state.preview = null;
        state.previewUrl = null;
      }
      delete state.thumbs[blobId];
      // Забытый блоб нельзя расшифровать: висячая ссылка на аватар не нужна.
      if (state.avatarDraft?.blob_id === blobId) state.avatarDraft = null;
      state.library = await bridge.libraryItems();
    },

    // Публикация с медиа: Rust сам строит MediaRef и E2E-манифест.
    async publishWithMedia({ body, audience }) {
      if (!body || !body.trim()) throw new Error('empty post');
      if (!audience) throw new Error('audience required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const req = {
        v: state.apiVersion,
        ts: clock(),
        body,
        audience,
        media: [],
        now: clock(),
      };
      const post = await bridge.publishWithMedia(req, state.uploads);
      state.uploads = [];
      state.feed = await bridge.feed();
      await loadThumbs();
      await loadSync();
      return post;
    },

    // QR из мессенджера: проверка цепочки — в Rust, UI только передаёт URI.
    async acceptLink(uri) {
      state.link = await load('link', () => bridge.linkAccept(uri));
      return state.link;
    },

    // Тело, адресат и медиа приходят из формы; форма аудитории — из Rust.
    // UI не собирает `PostAudience` и не подставляет версию протокола.
    async publish({ body, audience, media = [] }) {
      if (!body || !body.trim()) throw new Error('empty post');
      if (!audience) throw new Error('audience required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const now = clock();
      const post = await bridge.publishPost({
        v: state.apiVersion,
        ts: now,
        body,
        audience,
        media,
        now,
      });
      state.feed = await bridge.feed();
      await loadSync();
      return post;
    },

    companion(deepLinkHandled) {
      return bridge.companionAction(deepLinkHandled);
    },
  };
}
