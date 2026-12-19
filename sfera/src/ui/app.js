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

  return {
    state,
    ...ordersApi,
    ...channelsApi,
    ...businessApi,
    ...profileApi,
    ...socialApi,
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
