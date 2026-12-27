// Sfera UI: состояние экранов. Только оркестрация вызовов Rust —
// правила, форматы, права и цены остаются в Rust (ADR-006 §9.3).
// Модуль не трогает DOM, поэтому проверяется в node без GUI.

import { reactive } from 'vue';
import { createShell } from './shell.js';
import { THEMES } from '../themes/index.js';
import { hasLocale, localeFromPreferences, DEFAULT_LOCALE } from '../locales/index.js';
import { createLoaders } from './loaders.js';
import { createOrdersApi } from './orders.js';
import { createChannelsApi } from './channels.js';
import { createBusinessApi } from './business.js';
import { createProfileApi } from './profile.js';
import { createSocialApi } from './social.js';
import { createMediaApi } from './media.js';
import { createStaffApi } from './staff.js';
import { createPublishingApi } from './publishing.js';
import { createModerationApi } from './moderation.js';
import { createShellApi, DRAFT_KEY, LOCALE_KEY } from './shell-api.js';

// Язык запуска: язык системы, если он есть среди локалей приложения, иначе
// английский. Явный выбор человека (sfera.locale) и переданный аргумент
// сильнее системы; язык системы в хранилище не пишем.
function systemPreferences() {
  try {
    if (typeof navigator === 'undefined' || !navigator) return [];
    return Array.isArray(navigator.languages) && navigator.languages.length
      ? navigator.languages
      : [navigator.language];
  } catch {
    return [];
  }
}

function initialLocale(explicit) {
  if (explicit && hasLocale(explicit)) return explicit;
  try {
    const saved = typeof localStorage !== 'undefined' ? localStorage.getItem(LOCALE_KEY) : null;
    if (saved && hasLocale(saved)) return saved;
  } catch {
    /* хранилища нет — решает язык системы */
  }
  return localeFromPreferences(systemPreferences()) || DEFAULT_LOCALE;
}

export function createAppState({
  bridge,
  locale,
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
    locale: initialLocale(locale),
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
  const staffApi = createStaffApi({ state, bridge, load });
  const publishingApi = createPublishingApi({ state, bridge, clock, load, loadSync });
  const moderationApi = createModerationApi({ state, bridge });
  const shellApi = createShellApi({ state, shell });

  return {
    state,
    ...ordersApi,
    ...channelsApi,
    ...businessApi,
    ...profileApi,
    ...socialApi,
    ...mediaApi,
    ...staffApi,
    ...publishingApi,
    ...moderationApi,
    ...shellApi,
    loadThumbs,
    loadAudienceMembers: fetchAudienceMembers,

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

    videoList: () => bridge.videoList(),
    videoInbox: () => bridge.videoInbox(),
    videoPlay: (videoId) => bridge.videoPlay({ v: state.apiVersion, video_id: videoId }),
    videoPublishFromLibrary: (blobId, title, visibility, options = {}) => bridge.videoPublishLibrary({
      v: state.apiVersion,
      blob_id: blobId,
      title,
      description: '',
      visibility,
      password_required: options.passwordRequired === true,
      spheres: options.spheres ?? [],
      selected_fps: options.selectedFps ?? [],
      channel_id: options.channelId || null,
      now: clock(),
    }),
    videoGrants: (videoId) => bridge.videoGrants({ v: state.apiVersion, video_id: videoId }),
    videoIssuePublic: (videoId) => bridge.videoIssuePublic({ v: state.apiVersion, video_id: videoId, now: clock() }),
    videoIssueLink: (videoId) => bridge.videoIssueLink({ v: state.apiVersion, video_id: videoId, now: clock() }),
    videoIssuePassword: (videoId, password) => bridge.videoIssuePassword({
      v: state.apiVersion, video_id: videoId, password, now: clock(),
    }),
    videoIssueAudience: (videoId) => bridge.videoIssueAudience({ v: state.apiVersion, video_id: videoId, now: clock() }),
    videoSendGrant: (videoId, grantId) => bridge.videoSendGrant({
      v: state.apiVersion,
      video_id: videoId,
      grant_id: grantId,
      now: clock(),
    }),
    videoInboxPlay: (videoId, password = '', linkSecret = '') => bridge.videoInboxPlay({
      v: state.apiVersion,
      video_id: videoId,
      password: password || null,
      link_secret: linkSecret || null,
      now: clock(),
    }),
    videoImportPackage: (packageJson, password = '', linkSecret = '') => bridge.videoImportPackage({
      v: state.apiVersion,
      package_json: packageJson,
      password: password || null,
      link_secret: linkSecret || null,
      now: clock(),
    }),
    videoExportPackage: (videoId, grantId) => bridge.videoExportPackage({
      v: state.apiVersion,
      video_id: videoId,
      grant_id: grantId,
    }),
    videoUpload: (videoId) => bridge.videoUpload({ v: state.apiVersion, video_id: videoId }),
    videoRevokeGrant: (videoId, grantId) => bridge.videoRevokeGrant({
      v: state.apiVersion,
      video_id: videoId,
      grant_id: grantId,
    }),
    videoDelete: (videoId) => bridge.videoDelete({ v: state.apiVersion, video_id: videoId }),
    videoGrantForOrder: (orderId, now) => bridge.videoGrantForOrder(orderId, now),
    videoGrantPaidOrders: (now) => bridge.videoGrantPaidOrders(now),
    videoOffers: () => bridge.videoOffers(),
    videoOrderFromOffer: (link, now) => bridge.videoOrderFromOffer({ v: state.apiVersion, link, now }),
    videoOrderAttachReceipt: (orderId, receiptJson, providerPubKeyHex, now) =>
      bridge.orderAttachReceipt(orderId, receiptJson, providerPubKeyHex, now),
    videoOrderInvoice: (orderId, now) => bridge.videoOrderInvoice(orderId, now),
    videoBlockAuthor: (fp) => bridge.videoBlockAuthor(fp),
    videoUnblockAuthor: (fp) => bridge.videoUnblockAuthor(fp),
    videoBlockedAuthors: () => bridge.videoBlockedAuthors(),
    videoBlockVideo: (videoId) => bridge.videoBlockVideo(videoId),
    videoUnblockVideo: (videoId) => bridge.videoUnblockVideo(videoId),
    videoBlockedVideos: () => bridge.videoBlockedVideos(),
    videoReport: (req) => bridge.videoReport({ v: state.apiVersion, ...req }),
    videoReportImport: (json) => bridge.videoReportImport(json),
    videoReports: () => bridge.videoReports(),
    videoReportModerate: (sig, action) => bridge.videoReportModerate(sig, action),
    videoRevokeOrder: (orderId) => bridge.videoRevokeOrder(orderId),
    videoOrders: () => bridge.videoOrders(),
    videoReplicaSet: (videoId, allowed, now) =>
      bridge.videoReplicaSet({ v: state.apiVersion, video_id: videoId, allowed, now }),
    videoReplicaGet: (videoId) => bridge.videoReplicaGet(videoId),
    videoReplicaFetch: (videoId) => bridge.videoReplicaFetch(videoId),
    videoReplicaOffers: () => bridge.videoReplicaOffers(),
    videoReplicaRefresh: (videoId, now) => bridge.videoReplicaRefresh(videoId, now),
    videoBackupExport: (now) => bridge.videoBackupExport(now),
    videoBackupImport: (json) => bridge.videoBackupImport(json),
    videoLiveStart: (req) => bridge.videoLiveStart({ v: state.apiVersion, ...req }),
    videoLiveStop: (req) => bridge.videoLiveStop({ v: state.apiVersion, ...req }),
    videoLiveState: () => bridge.videoLiveState(),
    videoLiveManifest: (liveId) => bridge.videoLiveManifest(liveId),
    videoLiveGrant: (req) => bridge.videoLiveGrant({ v: state.apiVersion, ...req }),
    videoLiveJoin: (req) => bridge.videoLiveJoin({ v: state.apiVersion, ...req }),
    videoLiveList: () => bridge.videoLiveList(),
    videoLiveBlock: (req) => bridge.videoLiveBlock({ v: state.apiVersion, ...req }),
    videoLiveWatch: (req) => bridge.videoLiveWatch({ v: state.apiVersion, ...req }),
    videoLiveGrantAddressed: (req) => bridge.videoLiveGrantAddressed({ v: state.apiVersion, ...req }),
    videoLiveGrantAudience: (req) => bridge.videoLiveGrantAudience({ v: state.apiVersion, ...req }),
    videoLivePublish: (req) => bridge.videoLivePublish({ v: state.apiVersion, ...req }),
    videoLivePublishToVod: (req) => bridge.videoLivePublishToVod({ v: state.apiVersion, ...req }),
    videoLiveReport: (req) => bridge.videoLiveReport({ v: state.apiVersion, ...req }),
    videoLiveReports: () => bridge.videoLiveReports(),
    videoLiveReplicaGet: (req) => bridge.videoLiveReplicaGet({ v: state.apiVersion, ...req }),
    videoLiveReplicaPut: (req) => bridge.videoLiveReplicaPut({ v: state.apiVersion, ...req }),
    videoLiveBridgeStart: (req) => bridge.videoLiveBridgeStart({ v: state.apiVersion, ...req }),
    videoLiveBridgeStop: () => bridge.videoLiveBridgeStop(),
    videoLiveBridgeStatus: () => bridge.videoLiveBridgeStatus(),
    videoLivePeerAdd: (req) => bridge.videoLivePeerAdd({ v: state.apiVersion, ...req }),
    videoLivePeerList: () => bridge.videoLivePeerList(),
    videoLivePeerRemove: (url) => bridge.videoLivePeerRemove(url),
    videoLiveReportImport: (json) => bridge.videoLiveReportImport(json),
    videoLiveReportModerate: (sig, action) => bridge.videoLiveReportModerate(sig, action),
    videoSkuSet: (videoId, priceKopecks, periodDays, now) =>
      bridge.videoSkuSet({ v: state.apiVersion, video_id: videoId, price_kopecks: priceKopecks, period_days: periodDays, now }),
    videoSkuGet: (videoId) => bridge.videoSkuGet({ v: state.apiVersion, video_id: videoId }),
    videoSkuClear: (videoId) => bridge.videoSkuClear(videoId),
    videoIssueEntitlement: (videoId, recipientFp, entitlementId, entitlement, now) =>
      bridge.videoIssueEntitlement({
        v: state.apiVersion,
        video_id: videoId,
        recipient_fp: recipientFp,
        entitlement_id: entitlementId,
        entitlement,
        now,
      }),
    videoStorageGet: () => bridge.videoStorageGet({ v: state.apiVersion }),
    videoStorageSet: (payload) =>
      bridge.videoStorageSet({ v: state.apiVersion, ...payload }),
    videoCatalog: (query, source, visibility, sort) => bridge.videoCatalog({
      v: state.apiVersion,
      query: query ?? '',
      ...(source ? { source } : {}),
      ...(visibility ? { visibility } : {}),
      ...(sort ? { sort } : {}),
    }),
    videoPositionGet: (videoId) =>
      bridge.videoPositionGet({ v: state.apiVersion, video_id: videoId }),
    videoPositionSet: (videoId, positionMs) =>
      bridge.videoPositionSet({
        v: state.apiVersion,
        video_id: videoId,
        position_ms: Math.max(0, Math.floor(Number(positionMs) || 0)),
      }),
    videoViewComplete: (videoId) =>
      bridge.videoViewComplete({ v: state.apiVersion, video_id: videoId }),
    videoStats: () => bridge.videoStats({ v: state.apiVersion }),
    videoUpdateVisibility: (videoId, visibility, passwordRequired, validForSeconds) =>
      bridge.videoUpdateVisibility({
        v: state.apiVersion,
        video_id: videoId,
        visibility,
        ...(typeof passwordRequired === 'boolean' ? { password_required: passwordRequired } : {}),
        ...(typeof validForSeconds === 'number' ? { valid_for_seconds: validForSeconds } : {}),
        now: Math.floor(Date.now() / 1000),
      }),
    loadPaidChannels: () => load('paidChannels', () => bridge.paidChannels()),
    loadPaidInbox: () => load('paidInbox', () => bridge.paidInbox(clock())),
    loadLicense: () => load('license', () => bridge.license()),
    loadLicenseActive: () => load('licenseActive', () => bridge.licenseActive(clock())),

    // Роль меняется только у принятого контакта: состояние проверяет Rust.
    // fp и role приходят из формы, версию протокола UI не изобретает.
    loadCaps: () => load('caps', () => bridge.storeCaps()),

  };
}
