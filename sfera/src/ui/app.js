// Sfera UI: состояние экранов. Только оркестрация вызовов Rust —
// правила, форматы, права и цены остаются в Rust (ADR-006 §9.3).
// Модуль не трогает DOM, поэтому проверяется в node без GUI.

import { reactive } from 'vue';
import { createShell } from './shell.js';
import { hasLocale, translate } from '../locales/index.js';
import { THEMES } from '../themes/index.js';
import { createLoaders } from './loaders.js';
import { createOrdersApi } from './orders.js';
import { createChannelsApi } from './channels.js';
import { createBusinessApi } from './business.js';
import { createProfileApi } from './profile.js';
import { createSocialApi } from './social.js';
import { createMediaApi } from './media.js';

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

  const loaders = createLoaders({ state, bridge, clock });
  const {
    load, loadThumbs, loadSync, readBase64, loadContactProfile,
    loadDiscussion, loadAllDiscussions, fetchAudienceMembers,
  } = loaders;
  const ordersApi = createOrdersApi({ state, bridge, clock, load });
  const channelsApi = createChannelsApi({ state, bridge, clock, load, loadThumbs, loadSync, loadContactProfile, loadAllDiscussions, loadDiscussion });
  const businessApi = createBusinessApi({ state, bridge, clock, load });
  const profileApi = createProfileApi({ state, bridge, clock, load, fetchAudienceMembers });
  const socialApi = createSocialApi({ state, bridge });
  const mediaApi = createMediaApi({ state, bridge, clock, load, readBase64, loadThumbs, loadSync });

  return {
    state,
    ...ordersApi,
    ...channelsApi,
    ...businessApi,
    ...profileApi,
    ...socialApi,
    ...mediaApi,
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

    loadPaidChannels: () => load('paidChannels', () => bridge.paidChannels()),
    loadPaidInbox: () => load('paidInbox', () => bridge.paidInbox(clock())),
    loadLicense: () => load('license', () => bridge.license()),
    loadLicenseActive: () => load('licenseActive', () => bridge.licenseActive(clock())),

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

    // Роль меняется только у принятого контакта: состояние проверяет Rust.
    // fp и role приходят из формы, версию протокола UI не изобретает.
    loadCaps: () => load('caps', () => bridge.storeCaps()),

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
