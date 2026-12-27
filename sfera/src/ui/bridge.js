// Sfera UI: адаптер к Tauri-командам. Только вызовы и разбор DTO —
// никаких правил, цен, MIME-классификации или прав (ADR-006 §9.3).
// В тестах подставляется fake invoke, поэтому слой проверяем без GUI.

import { companionLabelKey } from './shell.js';

// Имена команд совпадают с #[tauri::command] в social-ffi / social-ffi-extra.
export const COMMANDS = Object.freeze({
  apiVersion: 'social_api_version',
  // Жалоба на контент: текст письма собирается в Rust (src/complaint.rs).
  reportContent: 'sfera_report_content',
  blockAuthor: 'social_block_author',
  unblockAuthor: 'social_unblock_author',
  linkStatus: 'social_link_status',
  linkAccept: 'social_link_accept',
  identity: 'social_identity',
  feed: 'social_feed',
  publicChannels: 'social_public_channels',
  publicChannel: 'social_public_channel',
  createPublicChannel: 'social_create_public_channel',
  updatePublicChannel: 'social_update_public_channel',
  paidChannels: 'social_paid_channels',
  paidChannel: 'social_paid_channel',
  createPaidChannel: 'social_create_paid_channel',
  addPaidSubscriber: 'social_add_paid_subscriber',
  removePaidSubscriber: 'social_remove_paid_subscriber',
  publishPaidPost: 'social_publish_paid_post',
  paidOwnPosts: 'social_paid_own_posts',
  grantPaidAccess: 'social_grant_paid_access',
  importPaidBundle: 'social_import_paid_bundle',
  paidInbox: 'social_paid_inbox',
  openPaidInboxPost: 'social_open_paid_inbox_post',
  setCreatorCatalog: 'social_set_creator_catalog',
  clearCreatorCatalog: 'social_clear_creator_catalog',
  publishPublicPost: 'social_publish_public_post',
  syncPublicChannel: 'social_sync_public_channel',
  uploadPublicMedia: 'social_upload_public_media',
  submitPublicComment: 'social_submit_public_comment',
  publicComments: 'social_public_comments',
  licenseRequest: 'social_license_request',
  licenseGrant: 'social_license_grant',
  licenseActive: 'social_license_active',
  license: 'social_license',
  fetchLicense: 'social_fetch_license',
  businessCard: 'social_business_card',
  setBusinessCard: 'social_set_business_card',
  businessExpectedTxt: 'social_business_expected_txt',
  businessVerifyDomain: 'social_business_verify_domain',
  businessStorefront: 'social_business_storefront',
  businessStorefrontHtml: 'social_business_storefront_html',
  deliverBusinessCard: 'social_deliver_business_card',
  deliverBusinessCardToContacts: 'social_deliver_business_card_to_contacts',
  peerBusinessCards: 'social_peer_business_cards',
  orderCreate: 'social_order_create',
  orderAccept: 'social_order_accept',
  orderInvoice: 'social_order_invoice',
  orderPay: 'social_order_pay',
  orderAttachReceipt: 'social_order_attach_receipt',
  orderSetRequireReceipt: 'social_order_set_require_receipt',
  orderRequireReceipt: 'social_order_require_receipt',
  orderPaymentProvider: 'social_order_payment_provider',
  orderReceipt: 'social_order_receipt',
  deliveryReports: 'social_delivery_reports',
  deliveryReport: 'social_delivery_report',
  deliverySetDetailed: 'social_delivery_set_detailed',
  deliveryEnabled: 'social_delivery_enabled',
  orderDeliver: 'social_order_deliver',
  orderReceive: 'social_order_receive',
  orderSetPaymentProvider: 'social_order_set_payment_provider',
  orderRefund: 'social_order_refund',
  orderPartialRefund: 'social_order_partial_refund',
  orderRefundReceipt: 'social_order_refund_receipt',
  orderGrantChannelAccess: 'social_grant_channel_access_for_order',
  orderAutoReplySet: 'social_order_auto_reply_set',
  orderAutoReplies: 'social_order_auto_replies',
  orderFulfill: 'social_order_fulfill',
  orderCancel: 'social_order_cancel',
  orderList: 'social_order_list',
  orderHistory: 'social_order_history',
  channelPurchaseOrders: 'social_channel_purchase_orders',
  staffGrant: 'social_staff_grant',
  staffRevoke: 'social_staff_revoke',
  staffList: 'social_staff_list',
  staffRole: 'social_staff_role',
  auditLog: 'social_audit_log',
  contacts: 'social_contacts',
  setContactRole: 'social_set_contact_role',
  roleOptions: 'social_role_options',
  audiences: 'social_audiences',
  createAudience: 'social_create_audience',
  setAudienceMembers: 'social_set_audience_members',
  audienceMembers: 'social_audience_members',
  acceptInvite: 'social_accept_signed_request',
  buildRequest: 'social_build_contact_request',
  createInvite: 'social_create_invite',
  publishPost: 'social_publish_post',
  commentOnPost: 'social_comment_on_post',
  receiveComment: 'social_receive_comment',
  reactToPost: 'social_react_to_post',
  receiveReaction: 'social_receive_reaction',
  discussion: 'social_discussion',
  profile: 'social_profile',
  setMyProfile: 'social_set_my_profile',
  publishPresence: 'social_publish_presence',
  receivePresence: 'social_receive_presence',
  presence: 'social_presence',
  publishPresenceContacts: 'social_publish_presence_contacts',
  publishStory: 'social_publish_story',
  stories: 'social_stories',
  storiesAll: 'social_stories_all',
  publishRoom: 'social_publish_room',
  publishStickerPack: 'social_publish_sticker_pack',
  stickerPacks: 'social_sticker_packs',
  issueStickerEntitlement: 'social_issue_sticker_entitlement',
  receiveStickerEntitlement: 'social_receive_sticker_entitlement',
  hasStickerEntitlement: 'social_has_sticker_entitlement',
  stickerOrderCreate: 'social_sticker_order_create',
  savePost: 'social_save_post',
  unsavePost: 'social_unsave_post',
  savedPosts: 'social_saved_posts',
  rooms: 'social_rooms',
  roomSignal: 'social_room_signal',
  roomPlanJoin: 'social_room_plan_join',
  issueRoomTicket: 'social_issue_room_ticket',
  issueRoomKey: 'social_issue_room_key',
  roomAudioSeal: 'social_room_audio_seal',
  roomAudioOpen: 'social_room_audio_open',
  roomVideoSeal: 'social_room_video_seal',
  roomVideoOpen: 'social_room_video_open',
  roomVideoPlan: 'social_room_video_plan',
  accountKind: 'social_account_kind',
  setAccountKind: 'social_set_account_kind',
  publicAccounts: 'social_public_accounts',
  importAccountSeed: 'sfera_import_account_seed',
  receiveProfile: 'social_receive_profile',
  receiveInbox: 'social_receive_inbox',
  openReceivedAvatar: 'social_open_received_avatar',
  storeCaps: 'social_store_caps',
  companion: 'social_companion_action',
  plans: 'social_plans_from_server',
  planFor: 'social_plan_for',
  mediaKind: 'social_media_kind',
  orgAllowsMedia: 'social_organization_role_allows_media',
  uploadMedia: 'social_upload_media',
  uploadAvatar: 'social_upload_avatar',
  publishWithMedia: 'social_publish_with_media',
  libraryItems: 'social_library_items',
  libraryForget: 'social_library_forget',
  libraryOpen: 'social_library_open',
  libraryStream: 'social_library_stream',
  libraryThumb: 'social_library_thumb',
  syncStatus: 'social_sync_status',
  syncOutbox: 'social_sync_outbox',
  videoResolve: 'social_video_resolve',
  videoManifestId: 'social_video_manifest_id',
  videoPolicyEvaluate: 'social_video_policy_evaluate',
  videoMediaUrl: 'social_video_media_url',
  videoPublish: 'social_video_publish',
  videoIssuePublic: 'social_video_issue_public',
  videoIssueLink: 'social_video_issue_link',
  videoIssuePassword: 'social_video_issue_password',
  videoIssueAudience: 'social_video_issue_audience',
  videoSendGrant: 'social_video_send_grant',
  videoInbox: 'social_video_inbox',
  videoList: 'social_video_list',
  videoPlay: 'social_video_play',
  videoPublishLibrary: 'social_video_publish_library',
  videoGrants: 'social_video_grants',
  videoInboxPlay: 'social_video_inbox_play',
  videoExportPackage: 'social_video_export_package',
  videoImportPackage: 'social_video_import_package',
  videoUpload: 'social_video_upload',
  videoRevokeGrant: 'social_video_revoke_grant',
  videoDelete: 'social_video_delete',
  videoPositionGet: 'social_video_position_get',
  videoPositionSet: 'social_video_position_set',
  videoViewComplete: 'social_video_view_complete',
  videoStats: 'social_video_stats',
  videoLiveStart: 'social_video_live_start',
  videoLiveStop: 'social_video_live_stop',
  videoLiveState: 'social_video_live_state',
  videoLiveManifest: 'social_video_live_manifest',
  videoLiveGrant: 'social_video_live_grant',
  videoLiveJoin: 'social_video_live_join',
  videoLiveList: 'social_video_live_list',
  videoLiveBlock: 'social_video_live_block',
  videoLiveWatch: 'social_video_live_watch',
  videoLiveGrantAddressed: 'social_video_live_grant_addressed',
  videoLiveGrantAudience: 'social_video_live_grant_audience',
  videoLivePublish: 'social_video_live_publish',
  videoLivePublishToVod: 'social_video_live_publish_to_vod',
  videoLiveReport: 'social_video_live_report',
  videoLiveReportImport: 'social_video_live_report_import',
  videoLiveReportModerate: 'social_video_live_report_moderate',
  videoLiveReports: 'social_video_live_reports',
  videoLiveReplicaGet: 'social_video_live_replica_get',
  videoLiveReplicaPut: 'social_video_live_replica_put',
  videoLiveBridgeStart: 'social_video_live_bridge_start',
  videoLiveBridgeStop: 'social_video_live_bridge_stop',
  videoLiveBridgeStatus: 'social_video_live_bridge_status',
  videoLivePeerAdd: 'social_video_live_peer_add',
  videoLivePeerList: 'social_video_live_peer_list',
  videoLivePeerRemove: 'social_video_live_peer_remove',
  videoOffers: 'social_video_offers',
  videoOrders: 'social_video_orders',
  videoOrderInvoice: 'social_video_order_invoice',
  videoOrderFromOffer: 'social_video_order_from_offer',
  videoGrantForOrder: 'social_video_grant_for_order',
  videoGrantPaidOrders: 'social_video_grant_paid_orders',
  videoRevokeOrder: 'social_video_revoke_order',
  videoSkuSet: 'social_video_sku_set',
  videoSkuGet: 'social_video_sku_get',
  videoSkuClear: 'social_video_sku_clear',
  videoIssueEntitlement: 'social_video_issue_entitlement',
  videoStorageGet: 'social_video_storage_get',
  videoStorageSet: 'social_video_storage_set',
  videoCatalog: 'social_video_catalog',
  videoUpdateVisibility: 'social_video_update_visibility',
  videoReplicaSet: 'social_video_replica_set',
  videoReplicaGet: 'social_video_replica_get',
  videoReplicaFetch: 'social_video_replica_fetch',
  videoReplicaOffers: 'social_video_replica_offers',
  videoReplicaRefresh: 'social_video_replica_refresh',
  videoBackupExport: 'social_video_backup_export',
  videoBackupImport: 'social_video_backup_import',
  videoBlockedVideos: 'social_video_blocked_videos',
  videoBlockVideo: 'social_video_block_video',
  videoUnblockVideo: 'social_video_unblock_video',
  videoBlockedAuthors: 'social_video_blocked_authors',
  videoBlockAuthor: 'social_video_block_author',
  videoUnblockAuthor: 'social_video_unblock_author',
  videoReport: 'social_video_report',
  videoReportImport: 'social_video_report_import',
  videoReportModerate: 'social_video_report_moderate',
  videoReports: 'social_video_reports',
});

export function createBridge(invoke) {
  if (typeof invoke !== 'function') throw new Error('invoke required');

  return {
    apiVersion() {
      return invoke(COMMANDS.apiVersion);
    },

    reportContent(fields) {
      return invoke(COMMANDS.reportContent, fields);
    },

    blockAuthor(fp) {
      return invoke(COMMANDS.blockAuthor, { fp });
    },

    unblockAuthor(fp) {
      return invoke(COMMANDS.unblockAuthor, { fp });
    },

    linkStatus() {
      return invoke(COMMANDS.linkStatus);
    },

    linkAccept(uri) {
      return invoke(COMMANDS.linkAccept, { uri });
    },

    identity() {
      return invoke(COMMANDS.identity);
    },

    feed() {
      return invoke(COMMANDS.feed);
    },

    publicChannels() {
      return invoke(COMMANDS.publicChannels);
    },

    publicChannel(id) {
      return invoke(COMMANDS.publicChannel, { id });
    },

    createPublicChannel(req) {
      return invoke(COMMANDS.createPublicChannel, { req });
    },

    updatePublicChannel(req) {
      return invoke(COMMANDS.updatePublicChannel, { req });
    },

    // Подпись и перевод цены в копейки — в Rust; UI передаёт строки формы.
    setCreatorCatalog(req) {
      return invoke(COMMANDS.setCreatorCatalog, { req });
    },

    clearCreatorCatalog(req) {
      return invoke(COMMANDS.clearCreatorCatalog, { req });
    },

    publishPublicPost(req) {
      return invoke(COMMANDS.publishPublicPost, { req });
    },

    syncPublicChannel(req) {
      return invoke(COMMANDS.syncPublicChannel, { req });
    },

    // Платные каналы: ключи и расшифровка остаются в Rust, здесь — только
    // вызовы и готовые DTO.
    paidChannels() {
      return invoke(COMMANDS.paidChannels);
    },

    paidChannel(id) {
      return invoke(COMMANDS.paidChannel, { id });
    },

    createPaidChannel(req) {
      return invoke(COMMANDS.createPaidChannel, { req });
    },

    addPaidSubscriber(req) {
      return invoke(COMMANDS.addPaidSubscriber, { req });
    },

    removePaidSubscriber(req) {
      return invoke(COMMANDS.removePaidSubscriber, { req });
    },

    publishPaidPost(req) {
      return invoke(COMMANDS.publishPaidPost, { req });
    },

    paidOwnPosts(channelId) {
      return invoke(COMMANDS.paidOwnPosts, { channelId });
    },

    grantPaidAccess(req) {
      return invoke(COMMANDS.grantPaidAccess, { req });
    },

    importPaidBundle(req) {
      return invoke(COMMANDS.importPaidBundle, { req });
    },

    paidInbox(now) {
      return invoke(COMMANDS.paidInbox, { now });
    },

    openPaidInboxPost(req) {
      return invoke(COMMANDS.openPaidInboxPost, { req });
    },

    uploadPublicMedia(req) {
      return invoke(COMMANDS.uploadPublicMedia, { req });
    },

    submitPublicComment(req) {
      return invoke(COMMANDS.submitPublicComment, { req });
    },

    publicComments(channelId, postId, baseUrl) {
      return invoke(COMMANDS.publicComments, { channelId, postId, baseUrl });
    },

    licenseRequest(req) {
      return invoke(COMMANDS.licenseRequest, { req });
    },

    licenseGrant(status, body) {
      return invoke(COMMANDS.licenseGrant, { status, body });
    },

    licenseActive(now) {
      return invoke(COMMANDS.licenseActive, { now });
    },

    license() {
      return invoke(COMMANDS.license);
    },

    fetchLicense(req) {
      return invoke(COMMANDS.fetchLicense, { req });
    },

    businessCard() {
      return invoke(COMMANDS.businessCard);
    },

    setBusinessCard(req) {
      return invoke(COMMANDS.setBusinessCard, { req });
    },

    businessExpectedTxt() {
      return invoke(COMMANDS.businessExpectedTxt);
    },

    businessVerifyDomain(response) {
      return invoke(COMMANDS.businessVerifyDomain, { response });
    },

    businessStorefront(exportedAt) {
      return invoke(COMMANDS.businessStorefront, { exportedAt });
    },

    storefrontHtml(exportedAt, avatar) {
      return invoke(COMMANDS.businessStorefrontHtml, {
        exportedAt,
        avatarMime: avatar?.mime ?? null,
        avatarBase64: avatar?.base64 ?? null,
      });
    },

    // Подписанная карточка уходит контакту; отчёт о доставке приходит из
    // Rust, JS не решает, «дошло» или нет.
    // Рассылка каталога всей книге контактов: отчёт считает Rust.
    deliverBusinessCardToContacts(ts) {
      return invoke(COMMANDS.deliverBusinessCardToContacts, { ts });
    },
    deliverBusinessCard(peer, ts) {
      return invoke(COMMANDS.deliverBusinessCard, { peer, ts });
    },

    // Принятые карточки: чьи каталоги уже лежат в книге устройства.
    peerBusinessCards() {
      return invoke(COMMANDS.peerBusinessCards);
    },

    orderCreate(req) {
      return invoke(COMMANDS.orderCreate, { req });
    },

    orderAccept(orderId, ts, labels, autoReply) {
      return invoke(COMMANDS.orderAccept, { orderId, ts, labels, autoReply });
    },

    orderInvoice(orderId, ts, amountKopecks, items) {
      return invoke(COMMANDS.orderInvoice, { orderId, ts, amountKopecks, items });
    },

    orderPay(orderId, ts, amountKopecks) {
      return invoke(COMMANDS.orderPay, { orderId, ts, amountKopecks });
    },

    // Квитанция провайдера: принимает её Rust, сверяя ключ провайдера
    // и сумму со счётом. JS передаёт только то, что получил от провайдера.
    orderAttachReceipt(orderId, receiptJson, providerPubKeyHex, ts) {
      return invoke(COMMANDS.orderAttachReceipt, {
        orderId,
        receiptJson,
        providerPubKeyHex,
        ts,
      });
    },

    orderSetRequireReceipt(enabled) {
      return invoke(COMMANDS.orderSetRequireReceipt, { enabled });
    },

    orderRequireReceipt() {
      return invoke(COMMANDS.orderRequireReceipt);
    },

    orderPaymentProvider() {
      return invoke(COMMANDS.orderPaymentProvider);
    },

    orderReceipt(orderId) {
      return invoke(COMMANDS.orderReceipt, { orderId });
    },

    deliveryReports() {
      return invoke(COMMANDS.deliveryReports);
    },

    deliveryReport(id) {
      return invoke(COMMANDS.deliveryReport, { id });
    },

    deliverySetDetailed(enabled) {
      return invoke(COMMANDS.deliverySetDetailed, { enabled });
    },

    deliveryEnabled() {
      return invoke(COMMANDS.deliveryEnabled);
    },

    orderDeliver(orderId, ts) {
      return invoke(COMMANDS.orderDeliver, { orderId, ts });
    },

    orderReceive(envelopeJson, recipientX25519PrivateHex, recipientPqSeedHex) {
      return invoke(COMMANDS.orderReceive, {
        envelopeJson,
        recipientX25519PrivateHex,
        recipientPqSeedHex,
      });
    },

    orderRefund(orderId, refundJson, providerPubKeyHex, ts) {
      return invoke(COMMANDS.orderRefund, {
        orderId,
        refundJson,
        providerPubKeyHex,
        ts,
      });
    },

    orderGrantChannelAccess(orderId, now) {
      return invoke(COMMANDS.orderGrantChannelAccess, { orderId, now });
    },

    // Частичный возврат: сумма меньше оплаты, заказ не закрывается.
    orderPartialRefund(orderId, refundJson, ts) {
      return invoke(COMMANDS.orderPartialRefund, { orderId, refundJson, ts });
    },
    orderRefundReceipt(orderId) {
      return invoke(COMMANDS.orderRefundReceipt, { orderId });
    },

    orderSetPaymentProvider(providerPubKeyHex) {
      return invoke(COMMANDS.orderSetPaymentProvider, { providerPubKeyHex });
    },

    orderAutoReplySet(label, text) {
      return invoke(COMMANDS.orderAutoReplySet, { label, text });
    },

    orderAutoReplies() {
      return invoke(COMMANDS.orderAutoReplies);
    },

    orderFulfill(orderId, ts) {
      return invoke(COMMANDS.orderFulfill, { orderId, ts });
    },

    orderCancel(orderId, ts, note) {
      return invoke(COMMANDS.orderCancel, { orderId, ts, note });
    },

    orderList(status, label) {
      return invoke(COMMANDS.orderList, { status, label });
    },

    orderHistory(orderId) {
      return invoke(COMMANDS.orderHistory, { orderId });
    },

    channelPurchaseOrders(channelId) {
      return invoke(COMMANDS.channelPurchaseOrders, { channelId });
    },

    staffGrant(staffFp, role, label, ts) {
      return invoke(COMMANDS.staffGrant, { staffFp, role, label, ts });
    },

    staffRevoke(staffFp, ts) {
      return invoke(COMMANDS.staffRevoke, { staffFp, ts });
    },

    staffList() {
      return invoke(COMMANDS.staffList);
    },

    staffRole() {
      return invoke(COMMANDS.staffRole);
    },

    auditLog() {
      return invoke(COMMANDS.auditLog);
    },

    contacts() {
      return invoke(COMMANDS.contacts);
    },

    // fp и роль приходят из формы; проверку состояния делает Rust.
    setContactRole(req) {
      return invoke(COMMANDS.setContactRole, { req });
    },

    // Пресеты прав по ролям — подпись под селектором, значения из Rust.
    roleOptions() {
      return invoke(COMMANDS.roleOptions);
    },

    audiences() {
      return invoke(COMMANDS.audiences);
    },

    // id и members приходят из формы; версию и форму Rust не подменяем.
    createAudience(req) {
      return invoke(COMMANDS.createAudience, { req });
    },

    setAudienceMembers(req) {
      return invoke(COMMANDS.setAudienceMembers, { req });
    },

    audienceMembers(id) {
      return invoke(COMMANDS.audienceMembers, { id });
    },

    acceptInvite(req) {
      return invoke(COMMANDS.acceptInvite, { req });
    },

    // Заявка по чужому приглашению: сборка и подпись — в Rust, JS приносит
    // только приглашение, nonce и текст (ADR-008).
    buildRequest(req) {
      return invoke(COMMANDS.buildRequest, { req });
    },

    // Приглашение создаёт Rust: код = SHA-256(seed), отпечаток и ключ берутся
    // из собственной Identity. JS приносит только entropy и срок.
    createInvite(req) {
      return invoke(COMMANDS.createInvite, { req });
    },

    publishPost(req) {
      return invoke(COMMANDS.publishPost, { req });
    },

    // Исходную аудиторию и права вычисляет Rust; UI передаёт только действие.
    commentOnPost(req) {
      return invoke(COMMANDS.commentOnPost, { req });
    },

    receiveComment(postId, comment) {
      return invoke(COMMANDS.receiveComment, { postId, comment });
    },

    reactToPost(req) {
      return invoke(COMMANDS.reactToPost, { req });
    },

    receiveReaction(postId, reaction) {
      return invoke(COMMANDS.receiveReaction, { postId, reaction });
    },

    discussion(postId) {
      return invoke(COMMANDS.discussion, { postId });
    },

    profile(fp) {
      return invoke(COMMANDS.profile, { fp });
    },

    // Форму профиля собирает UI, подпись и «новее побеждает» — в Rust.
    setMyProfile(req) {
      return invoke(COMMANDS.setMyProfile, { req });
    },

    // Presence: подписанный heartbeat владельца и статус узла (TTL считает Rust).
    publishPresence(ts, ttlMs) {
      return invoke(COMMANDS.publishPresence, { ts, ttlMs });
    },
    receivePresence(json) {
      return invoke(COMMANDS.receivePresence, { json });
    },
    presence(fp, nowMs) {
      return invoke(COMMANDS.presence, { fp, nowMs });
    },
    // Разослать heartbeat контактам (та же упаковка конверта, что у профиля).
    publishPresenceContacts(ts, ttlMs, now) {
      return invoke(COMMANDS.publishPresenceContacts, { ts, ttlMs, now });
    },
    // История 24ч: подпись в Rust, текст ≤ 300, срок жёстко 24ч.
    publishStory(ts, text, now) {
      return invoke(COMMANDS.publishStory, { ts, text, now });
    },
    stories(fp, nowMs) {
      return invoke(COMMANDS.stories, { fp, nowMs });
    },
    storiesAll(nowMs) {
      return invoke(COMMANDS.storiesAll, { nowMs });
    },
    // Голосовые комнаты: подпись и правила mesh/sfu — в Rust.
    publishRoom(ts, roomId, title, mode, maxPeers, now) {
      return invoke(COMMANDS.publishRoom, { ts, roomId, title, mode, maxPeers, now });
    },
    publishStickerPack(ts, packId, title, priceKopecks, stickers) {
      return invoke(COMMANDS.publishStickerPack, { ts, packId, title, priceKopecks, stickers });
    },
    stickerPacks() {
      return invoke(COMMANDS.stickerPacks);
    },
    issueStickerEntitlement(packId, buyerPubHex, ts, priceKopecks) {
      return invoke(COMMANDS.issueStickerEntitlement, { packId, buyerPubHex, ts, priceKopecks });
    },
    receiveStickerEntitlement(json, packId) {
      return invoke(COMMANDS.receiveStickerEntitlement, { json, packId });
    },
    hasStickerEntitlement(packId, sellerFp) {
      return invoke(COMMANDS.hasStickerEntitlement, { packId, sellerFp });
    },
    stickerOrderCreate(packJson, ts, note) {
      return invoke(COMMANDS.stickerOrderCreate, { packJson, ts, note });
    },
    savePost(postId) {
      return invoke(COMMANDS.savePost, { postId });
    },
    unsavePost(postId) {
      return invoke(COMMANDS.unsavePost, { postId });
    },
    savedPosts() {
      return invoke(COMMANDS.savedPosts);
    },
    rooms(nowMs) {
      return invoke(COMMANDS.rooms, { nowMs });
    },
    // Решение о входе в комнату (открыта/билет/участник/транспорт) — в Rust.
    roomSignal(text) {
      return invoke(COMMANDS.roomSignal, { text });
    },
    roomPlanJoin(roomJson, ticketJson, peerFp, nowMs) {
      return invoke(COMMANDS.roomPlanJoin, { roomJson, ticketJson, peerFp, nowMs });
    },
    issueRoomTicket(roomId, peerPubHex, ts) {
      return invoke(COMMANDS.issueRoomTicket, { roomId, peerPubHex, ts });
    },
    issueRoomKey(roomId, keyHex, ts) {
      return invoke(COMMANDS.issueRoomKey, { roomId, keyHex, ts });
    },
    roomAudioSeal(keyHex, roomId, seq, dataBase64) {
      return invoke(COMMANDS.roomAudioSeal, { keyHex, roomId, seq, dataBase64 });
    },
    roomAudioOpen(keyHex, roomId, frameBase64) {
      return invoke(COMMANDS.roomAudioOpen, { keyHex, roomId, frameBase64 });
    },

    roomVideoSeal(req) {
      return invoke(COMMANDS.roomVideoSeal, { req });
    },

    roomVideoOpen(req) {
      return invoke(COMMANDS.roomVideoOpen, { req });
    },

    roomVideoPlan(req) {
      return invoke(COMMANDS.roomVideoPlan, { req });
    },
    // Вид аккаунта: person | organization (Organization ⇒ public + бизнес-карточка).
    accountKind() {
      return invoke(COMMANDS.accountKind);
    },
    setAccountKind(kind) {
      return invoke(COMMANDS.setAccountKind, { kind });
    },
    // Список открытых аккаунтов с локальной витрины (публичные представления).
    publicAccounts() {
      return invoke(COMMANDS.publicAccounts);
    },
    // Войти в аккаунт Vault: seed (64 hex) → identity.json → перезапуск Sfera.
    importAccountSeed(seedHex) {
      return invoke(COMMANDS.importAccountSeed, { seedHex });
    },

    // Входной E2E-конверт и ключи разбирает только Rust.
    receiveProfile(envelope) {
      return invoke(COMMANDS.receiveProfile, { envelope });
    },

    // Явный PEEK-цикл; фонового монитора ящика UI не создаёт.
    receiveInbox() {
      return invoke(COMMANDS.receiveInbox);
    },

    // Чужой аватар открывается по profile_id; ключ не покидает Rust.
    openReceivedAvatar(profileId) {
      return invoke(COMMANDS.openReceivedAvatar, { profileId });
    },

    storeCaps() {
      return invoke(COMMANDS.storeCaps);
    },

    async companionAction(deepLinkHandled) {
      const dto = await invoke(COMMANDS.companion, { deepLinkHandled });
      return {
        install: Boolean(dto.install),
        target: dto.target,
        labelKey: companionLabelKey(!dto.install),
      };
    },

    async plans(response) {
      // Вся валидация витрины уже сделана в Rust: social_plans_from_server
      // возвращает DTO или ошибку. Здесь только передача.
      return invoke(COMMANDS.plans, { response });
    },

    async planFor(response, months) {
      return invoke(COMMANDS.planFor, { response, months });
    },

    async mediaKind(mime) {
      return invoke(COMMANDS.mediaKind, { mime });
    },

    async orgAllowsMedia(role) {
      return Boolean(await invoke(COMMANDS.orgAllowsMedia, { role }));
    },

    // Файл читается в base64 на границе UI; шифрование и тип — в Rust.
    uploadMedia(mime, dataBase64) {
      return invoke(COMMANDS.uploadMedia, { mime, dataBase64 });
    },

    // Аватар возвращает только ссылку на блоб; ключ остаётся в Rust.
    uploadAvatar(mime, dataBase64) {
      return invoke(COMMANDS.uploadAvatar, { mime, dataBase64 });
    },

    publishWithMedia(req, uploaded) {
      return invoke(COMMANDS.publishWithMedia, { req, uploaded });
    },

    libraryItems() {
      return invoke(COMMANDS.libraryItems);
    },

    libraryForget(blobId) {
      return invoke(COMMANDS.libraryForget, { blobId });
    },

    // Расшифрованный файл приходит из Rust; ключ и формат UI не видит.
    libraryOpen(blobId) {
      return invoke(COMMANDS.libraryOpen, { blobId });
    },

    // Адрес потокового просмотра: схему, origin и MIME выбирает Rust.
    libraryStream(blobId) {
      return invoke(COMMANDS.libraryStream, { blobId });
    },

    // Маленький JPEG для плитки; None — миниатюры нет.
    libraryThumb(blobId) {
      return invoke(COMMANDS.libraryThumb, { blobId });
    },

    // Видео: выбор блоба/проверка манифеста/оценка политики — правила в Rust.
    videoResolve(req) {
      return invoke(COMMANDS.videoResolve, { req });
    },

    videoManifestId(req) {
      return invoke(COMMANDS.videoManifestId, { req });
    },

    videoPolicyEvaluate(req) {
      return invoke(COMMANDS.videoPolicyEvaluate, { req });
    },

    videoMediaUrl(req) {
      return invoke(COMMANDS.videoMediaUrl, { req });
    },

    videoPublish(req) {
      return invoke(COMMANDS.videoPublish, { req });
    },

    videoIssuePublic(req) {
      return invoke(COMMANDS.videoIssuePublic, { req });
    },

    videoIssueLink(req) {
      return invoke(COMMANDS.videoIssueLink, { req });
    },

    videoIssuePassword(req) {
      return invoke(COMMANDS.videoIssuePassword, { req });
    },

    videoIssueAudience(req) {
      return invoke(COMMANDS.videoIssueAudience, { req });
    },

    videoSendGrant(req) {
      return invoke(COMMANDS.videoSendGrant, { req });
    },

    videoInbox() {
      return invoke(COMMANDS.videoInbox);
    },

    videoList() {
      return invoke(COMMANDS.videoList);
    },

    videoPlay(req) {
      return invoke(COMMANDS.videoPlay, { req });
    },

    videoPublishLibrary(req) {
      return invoke(COMMANDS.videoPublishLibrary, { req });
    },

    videoGrants(req) {
      return invoke(COMMANDS.videoGrants, { req });
    },

    videoInboxPlay(req) {
      return invoke(COMMANDS.videoInboxPlay, { req });
    },

    videoExportPackage(req) {
      return invoke(COMMANDS.videoExportPackage, { req });
    },

    videoImportPackage(req) {
      return invoke(COMMANDS.videoImportPackage, { req });
    },

    videoUpload(req) {
      return invoke(COMMANDS.videoUpload, { req });
    },

    videoRevokeGrant(req) {
      return invoke(COMMANDS.videoRevokeGrant, { req });
    },

    videoDelete(req) {
      return invoke(COMMANDS.videoDelete, { req });
    },

    videoPositionGet(req) {
      return invoke(COMMANDS.videoPositionGet, { req });
    },

    videoPositionSet(req) {
      return invoke(COMMANDS.videoPositionSet, { req });
    },

    videoViewComplete(req) {
      return invoke(COMMANDS.videoViewComplete, { req });
    },

    videoStats(req) {
      return invoke(COMMANDS.videoStats, { req });
    },

    videoOffers() {
      return invoke(COMMANDS.videoOffers);
    },

    videoOrders() {
      return invoke(COMMANDS.videoOrders);
    },

    videoOrderInvoice(orderId, now) {
      return invoke(COMMANDS.videoOrderInvoice, { orderId, now });
    },

    videoOrderFromOffer(req) {
      return invoke(COMMANDS.videoOrderFromOffer, { req });
    },

    videoGrantForOrder(orderId, now) {
      return invoke(COMMANDS.videoGrantForOrder, { orderId, now });
    },

    videoGrantPaidOrders(now) {
      return invoke(COMMANDS.videoGrantPaidOrders, { now });
    },

    videoRevokeOrder(orderId) {
      return invoke(COMMANDS.videoRevokeOrder, { orderId });
    },

    videoSkuSet(req) {
      return invoke(COMMANDS.videoSkuSet, { req });
    },

    videoSkuGet(req) {
      return invoke(COMMANDS.videoSkuGet, { req });
    },

    videoSkuClear(videoId) {
      return invoke(COMMANDS.videoSkuClear, { videoId });
    },

    videoIssueEntitlement(req) {
      return invoke(COMMANDS.videoIssueEntitlement, { req });
    },

    videoStorageGet(req) {
      return invoke(COMMANDS.videoStorageGet, { req });
    },

    videoStorageSet(req) {
      return invoke(COMMANDS.videoStorageSet, { req });
    },

    videoCatalog(req) {
      return invoke(COMMANDS.videoCatalog, { req });
    },

    videoUpdateVisibility(req) {
      return invoke(COMMANDS.videoUpdateVisibility, { req });
    },

    videoReplicaSet(req) {
      return invoke(COMMANDS.videoReplicaSet, { req });
    },

    videoReplicaGet(videoId) {
      return invoke(COMMANDS.videoReplicaGet, { videoId });
    },

    videoReplicaFetch(videoId) {
      return invoke(COMMANDS.videoReplicaFetch, { videoId });
    },

    videoReplicaOffers() {
      return invoke(COMMANDS.videoReplicaOffers);
    },

    videoReplicaRefresh(videoId, now) {
      return invoke(COMMANDS.videoReplicaRefresh, { videoId, now });
    },

    videoBackupExport(now) {
      return invoke(COMMANDS.videoBackupExport, { now });
    },

    videoBackupImport(json) {
      return invoke(COMMANDS.videoBackupImport, { json });
    },

    videoBlockedVideos() {
      return invoke(COMMANDS.videoBlockedVideos);
    },

    videoBlockVideo(videoId) {
      return invoke(COMMANDS.videoBlockVideo, { videoId });
    },

    videoUnblockVideo(videoId) {
      return invoke(COMMANDS.videoUnblockVideo, { videoId });
    },

    videoBlockedAuthors() {
      return invoke(COMMANDS.videoBlockedAuthors);
    },

    videoBlockAuthor(fp) {
      return invoke(COMMANDS.videoBlockAuthor, { fp });
    },

    videoUnblockAuthor(fp) {
      return invoke(COMMANDS.videoUnblockAuthor, { fp });
    },

    videoReport(req) {
      return invoke(COMMANDS.videoReport, { req });
    },

    videoReportImport(json) {
      return invoke(COMMANDS.videoReportImport, { json });
    },

    videoReportModerate(sig, action) {
      return invoke(COMMANDS.videoReportModerate, { sig, action });
    },

    videoReports() {
      return invoke(COMMANDS.videoReports);
    },

    // Очередь и факт подключения транспорта — только числа от Rust.
    syncStatus(now) {
      return invoke(COMMANDS.syncStatus, { now });
    },

    // Запуск отправки явный: факт ответа сервера фиксирует outbox в Rust.
    syncOutbox(now) {
      return invoke(COMMANDS.syncOutbox, { now });
    },

    videoLiveStart(req) {
      return invoke(COMMANDS.videoLiveStart, { req });
    },

    videoLiveStop(req) {
      return invoke(COMMANDS.videoLiveStop, { req });
    },

    videoLiveState() {
      return invoke(COMMANDS.videoLiveState);
    },

    videoLiveManifest(liveId) {
      return invoke(COMMANDS.videoLiveManifest, { liveId });
    },

    videoLiveGrant(req) {
      return invoke(COMMANDS.videoLiveGrant, { req });
    },

    videoLiveJoin(req) {
      return invoke(COMMANDS.videoLiveJoin, { req });
    },

    videoLiveList() {
      return invoke(COMMANDS.videoLiveList);
    },

    videoLiveBlock(req) {
      return invoke(COMMANDS.videoLiveBlock, { req });
    },

    videoLiveWatch(req) {
      return invoke(COMMANDS.videoLiveWatch, { req });
    },

    videoLiveGrantAddressed(req) {
      return invoke(COMMANDS.videoLiveGrantAddressed, { req });
    },

    videoLiveGrantAudience(req) {
      return invoke(COMMANDS.videoLiveGrantAudience, { req });
    },

    videoLivePublish(req) {
      return invoke(COMMANDS.videoLivePublish, { req });
    },

    videoLivePublishToVod(req) {
      return invoke(COMMANDS.videoLivePublishToVod, { req });
    },

    videoLiveReport(req) {
      return invoke(COMMANDS.videoLiveReport, { req });
    },

    videoLiveReports() {
      return invoke(COMMANDS.videoLiveReports);
    },

    videoLiveReplicaGet(req) {
      return invoke(COMMANDS.videoLiveReplicaGet, { req });
    },

    videoLiveReplicaPut(req) {
      return invoke(COMMANDS.videoLiveReplicaPut, { req });
    },

    videoLiveBridgeStart(req) {
      return invoke(COMMANDS.videoLiveBridgeStart, { req });
    },

    videoLiveBridgeStop() {
      return invoke(COMMANDS.videoLiveBridgeStop);
    },

    videoLiveBridgeStatus() {
      return invoke(COMMANDS.videoLiveBridgeStatus);
    },

    videoLivePeerAdd(req) {
      return invoke(COMMANDS.videoLivePeerAdd, { req });
    },

    videoLivePeerList() {
      return invoke(COMMANDS.videoLivePeerList);
    },

    videoLivePeerRemove(url) {
      return invoke(COMMANDS.videoLivePeerRemove, { url });
    },

    videoLiveReportImport(json) {
      return invoke(COMMANDS.videoLiveReportImport, { json });
    },

    videoLiveReportModerate(sig, action) {
      return invoke(COMMANDS.videoLiveReportModerate, { sig, action });
    },
  };
}
