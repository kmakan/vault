#!/usr/bin/env node
// Гейт контроллера раздела видео Sfera: список/плеер/inbox только через api.
import { createVideoSectionController } from '../../src/ui/video-section.js';

function fail(msg) { console.error('FAIL: ' + msg); process.exit(1); }
function check(cond, msg) { if (!cond) fail(msg); }

const calls = [];
const api = {
  t: (key) => key,
  videoList: async () => {
    calls.push('list');
    return [{ video_id: 'v1', title: 'Clip', duration_ms: 1500, width: 640, height: 360, visibility: 'public', grants_count: 2, active_grants: 1 }];
  },
  videoInbox: async () => {
    calls.push('inbox');
    return [{ grant_id: 'g1', title: 'Gift', duration_ms: 2500, visibility: 'selected', video_id: 'v1', owner_fp: 'aa:bb' }];
  },
  videoPlay: async (id) => {
    calls.push('play:' + id);
    return { video_id: id, title: 'Clip', url: 'sfera-media://localhost/video/v1/b1' };
  },
};

let published = null;
api.videoPublishFromLibrary = async (blobId, title, visibility, options) => {
  calls.push('publish');
  published = { blobId, title, visibility, ...options };
  return { v: 1, video_id: 'v2', title };
};
api.videoOffers = async () => [{ v: 1, video_id: 'v-offer', title: 'Offer', price_kopecks: 14900, currency: 'RUB', period_days: 30, link: 'sfera://video/v-offer', offer_link: 'sfera://video/v-offer?offer=31aa:14900:30' }];
api.videoBackupExport = async () => JSON.stringify({ v: 1, type: 'vault_video_metadata_backup', skus: [], replicas: [], blocklist: { authors: [], videos: [] } });
api.videoBackupImport = async () => ({ skus: 1, replicas: 1, blocked_authors: 1, blocked_videos: 1 });
api.videoBlockedAuthors = async () => [];
api.videoBlockedVideos = async () => [];
api.videoBlockVideo = async (vid) => { calls.push('blockVideo:' + vid); return [vid]; };
api.videoUnblockVideo = async (vid) => { calls.push('unblockVideo:' + vid); return []; };
api.videoUnblockAuthor = async (fp) => { calls.push('unblock:' + fp); return []; };
api.videoReports = async () => [];
api.videoReport = async (req) => { calls.push('report:' + req.video_id); return { v: 1, video_id: req.video_id, reason: req.reason, sig: 's' }; };
api.videoReportModerate = async (sig, action) => { calls.push('moderate:' + action); return { v: 1, video_id: 'v1', deleted: action === 'delete', reports: [] }; };
api.videoReportImport = async (json) => { calls.push('reportImport'); return [{ v: 1, video_id: 'v1', reason: 'spam', sig: 's' }]; };
api.videoBlockAuthor = async (fp) => { calls.push('block:' + fp); return [fp]; };
api.videoReplicaGet = async () => null;
api.videoReplicaOffers = async () => [{ v: 1, video_id: 'v-rep', title: 'Rep', owner_fp: 'aa', allowed: ['bb'], locators_count: 2, created_at: 1 }];
api.videoReplicaRefresh = async (vid, now) => { calls.push('replicaRefresh:' + vid); return { v: 1, video_id: vid, delivered: 1, locators: 2 }; };
api.videoReplicaFetch = async (vid) => { calls.push('replicaFetch:' + vid); return { v: 1, video_id: vid, fetched: 2, total: 2 }; };
api.videoReplicaSet = async (vid, allowed, now) => { calls.push('replica:' + allowed.join('|')); return { v: 1, video_id: vid, allowed, active: allowed.length > 0, created_at: now }; };
api.videoOrders = async () => [{ v: 1, order_id: 'o-v', video_id: 'v1', days: 30, status: 'Invoiced', amount_kopecks: 14900, role: 'buyer', ts: 1 }];
api.videoRevokeOrder = async (oid) => { calls.push('revokeOrder:' + oid); return { v: 1, order_id: oid, revoked: 1 }; };
api.videoOrderAttachReceipt = async (oid, json, prov, now) => { calls.push('receipt:' + oid); return { v: 1, order_id: oid, status: 'Paid' }; };
api.videoOrderInvoice = async (oid, now) => { calls.push('invoice:' + oid); return { v: 1, order_id: oid, amount_kopecks: 14900, status: 'Invoiced' }; };
api.videoOrderFromOffer = async (link, now) => { calls.push('offerOrder:' + link); return { v: 1, order_id: 'o-offer', status: 'Requested' }; };
const state = { library: [{ blob_id: 'b-video', kind: 'Video' }, { blob_id: 'b-image', kind: 'Image' }] };
const ctrl = createVideoSectionController({ api, state });
await ctrl.loadAll();
check(calls.includes('list') && calls.includes('inbox'), 'loadAll вызывает оба списка');
check(ctrl.offers.value.length === 1 && ctrl.offers.value[0].price_kopecks === 14900, 'витрина SKU загружена');
check(ctrl.videoOrders.value.length === 1 && ctrl.videoOrders.value[0].role === 'buyer', 'видео-заказы загружены');
check(ctrl.replicaOffers.value.length === 1 && ctrl.replicaOffers.value[0].locators_count === 2, 'офферы реплик загружены');
check(ctrl.summary.value.videos === 1 && ctrl.summary.value.activeGrants === 1, 'сводка видео');
check(ctrl.videos.value.length === 1 && ctrl.videos.value[0].video_id === 'v1', 'видео из Rust в списке');
check(ctrl.inbox.value.length === 1 && ctrl.inbox.value[0].grant_id === 'g1', 'inbox из Rust в списке');
check(ctrl.visibilityKey('public') === 'video_visibility_public', 'ключ локали видимости');
check(ctrl.seconds(1500) === 2, 'секунды из миллисекунд');

await ctrl.play('v1');
check(calls.includes('play:v1'), 'play вызывает videoPlay');
check(ctrl.playing.value?.url === 'sfera-media://localhost/video/v1/b1', 'URL плеера от Rust');
check(ctrl.busy.value === false, 'busy сбрасывается');

ctrl.closePlayer();
check(ctrl.playing.value === null, 'closePlayer закрывает плеер');

check(ctrl.libraryVideos.value.length === 1 && ctrl.libraryVideos.value[0].blob_id === 'b-video', 'в форме только видео из библиотеки');
ctrl.selectedBlobId.value = 'b-video';
ctrl.title.value = 'Новый ролик';
ctrl.visibility.value = 'public';
ctrl.passwordRequired.value = true;
const pub = await ctrl.publishFromLibrary();
check(pub?.video_id === 'v2', 'publishFromLibrary возвращает DTO');
check(published.blobId === 'b-video' && published.title === 'Новый ролик' && published.visibility === 'public' && published.passwordRequired === true, 'аргументы публикации переданы');
ctrl.visibility.value = 'selected';
ctrl.selectedBlobId.value = 'b-video';
ctrl.title.value = 'Для контакта';
ctrl.selectedFps.value = ['bob:fp'];
const pubSel = await ctrl.publishFromLibrary();
check(pubSel?.video_id === 'v2' && published.visibility === 'selected' && published.selectedFps[0] === 'bob:fp', 'публикация для выбранных контактов');
check(calls.filter((x) => x === 'list').length >= 2, 'список видео перезагружен после публикации');
ctrl.selectedBlobId.value = '';
await ctrl.publishFromLibrary();
check(ctrl.status.value.includes('video_publish_fail'), 'без файла публикация не уходит');

let lastGrants = [{ grant_id: 'g1', subject_kind: 'public', subject: '' }];
let issued = [];
api.videoGrants = async (id) => { calls.push('grants:' + id); return lastGrants; };
api.videoIssuePublic = async (id) => { issued.push('pub'); lastGrants = [...lastGrants, { grant_id: 'g2', subject_kind: 'public', subject: '' }]; return { v: 1, grant: { grant: { grant_id: 'g2' } } }; };
api.videoIssueLink = async (id) => { issued.push('link'); return { v: 1, link_id: 'lid', link_secret_hex: 'sec', url: 'sfera://video/v1#sec' }; };
api.videoIssuePassword = async (id, pw) => { issued.push('pw:' + pw); return { v: 1, grant: { grant: { grant_id: 'g3' } } }; };
api.videoIssueAudience = async (id) => { issued.push('aud'); return { v: 1, issued: [{ fingerprint: 'bob:fp' }], skipped: [{ fingerprint: 'carol:fp', reason: 'no_keys' }] }; };
api.videoInboxPlay = async (id, pw, link) => { issued.push('inbox:' + id + ':' + pw + ':' + link); return { video_id: id, url: 'sfera-media://localhost/video/v1/b' }; };
api.videoImportPackage = async (json, pw, link) => { issued.push('import:' + pw + ':' + link); return { video_id: 'v9', title: 'Package' }; };
api.videoUpload = async (id) => { issued.push('upload:' + id); return { v: 1, video_id: id, uploaded: 4, total: 4 }; };
api.videoRevokeGrant = async (vid, gid) => { issued.push('revoke:' + gid); return { v: 1, revoked: true }; };
api.videoGrantPaidOrders = async () => ({ v: 1, invoiced: 1, granted: 1, revoked: 1, already: 2, failed: 0 });
api.videoGrantForOrder = async (oid, now) => { issued.push('order:' + oid); return { v: 1, order_id: oid, grant_id: 'og', delivery: 'queued' }; };
api.videoSkuGet = async () => null;
api.videoSkuClear = async (vid) => { calls.push('skuClear:' + vid); return true; };
api.videoSkuSet = async (vid, kop, days, now) => { issued.push('sku:' + kop + ':' + days); return { v: 1, video_id: vid, price_kopecks: kop, currency: 'RUB', period_days: days, active: true }; };
api.videoIssueEntitlement = async (vid, fp, eid, token, now) => { issued.push('ent:' + eid + ':' + fp); return { v: 1, grant: { sig: 's', grant: { grant_id: 'ent-g' } } }; };
api.videoSendGrant = async (vid, gid) => { issued.push('send:' + gid); return { v: 1, video_id: vid, grant_id: gid, delivery: 'queued', delivery_id: 'd' }; };
api.videoExportPackage = async (vid, gid) => { issued.push('export:' + gid); return { v: 1, package_json: '{"pkg":1}' }; };
api.videoDelete = async (id) => { issued.push('delete:' + id); return { v: 1, video_id: id, deleted: true }; };
api.videoStorageGet = async () => ({ v: 1, preset: 'device', has_secret: false, videos_count: 1, total_bytes: 1024, device_count: 1, partial_count: 0, remote_count: 0, presets: [{ id: 'device', label: 'Device', hint: 'local', needs_url: false, needs_login: false, needs_secret: false, needs_bucket: false, needs_region: false }, { id: 'webdav', label: 'WebDAV', hint: 'dav', needs_url: true, needs_login: true, needs_secret: true, needs_bucket: false, needs_region: false }] });
api.videoStorageSet = async (payload) => { issued.push('storage:' + payload.preset); return { v: 1, preset: payload.preset, has_secret: !!payload.secret, presets: (await api.videoStorageGet()).presets }; };
api.videoCatalog = async (query, source, visibility, sort) => { issued.push('catalog:' + query + ':' + source + ':' + visibility + ':' + sort); return { v: 1, items: [{ video_id: 'v1', title: 'Test', description: '', duration_ms: 1000, width: 320, height: 240, visibility: 'public', source: 'own' }] }; };
api.videoPositionGet = async (id) => ({ v: 1, video_id: id, position_ms: 1200 });
api.videoPositionSet = async (id, ms) => { issued.push('pos:' + id + ':' + ms); return { v: 1, video_id: id, position_ms: ms }; };
api.videoViewComplete = async (id) => ({ v: 1, video_id: id, completions: 1 });
api.videoStats = async () => ({ v: 1, videos: 1, views: 5, completions: 2 });
api.videoUpdateVisibility = async (id, vis, pw, secs) => { issued.push('vis:' + id + ':' + vis + ':' + pw + ':' + secs); return { v: 1, old_video_id: id, video_id: 'v2', visibility: vis, policy_hash: 'h' }; };

await ctrl.loadStats();
check(ctrl.stats?.value?.views === 5 && ctrl.stats.value.completions === 2 && ctrl.stats.value.videos === 1, 'сводка аналитики из Rust');
await ctrl.openAccess('v1');
check(ctrl.accessVideoId.value === 'v1' && ctrl.grants.value.length === 1, 'openAccess загружает гранты');
await ctrl.issuePublic();
check(issued.includes('pub') && ctrl.grantStatus.value.includes('video_grant_issued'), 'публичный грант');
await ctrl.issueLink();
check(ctrl.linkUrl.value === 'sfera://video/v1#sec', 'ссылка от Rust показана');
ctrl.password.value = '';
await ctrl.issuePassword();
check(ctrl.grantStatus.value.includes('video_grant_need_password'), 'пустой пароль не уходит');
ctrl.password.value = 'secret';
await ctrl.issuePassword();
check(issued.includes('pw:secret') && ctrl.password.value === '', 'парольный грант и очистка поля');
await ctrl.issueAudience();
check(ctrl.grantStatus.value.includes('video_grant_audience_issued'), 'итог аудитории issued/skipped');
ctrl.closeAccess();
check(ctrl.accessVideoId.value === '' && ctrl.grants.value.length === 0, 'closeAccess очищает панель');

ctrl.inboxPassword.value = 'pw';
ctrl.inboxLink.value = '';
await ctrl.playInbox('v1');
check(issued.includes('inbox:v1:pw:'), 'полученное видео открывается с паролем');
check(ctrl.playing.value?.url === 'sfera-media://localhost/video/v1/b', 'плеер получил URL из inbox');

ctrl.inboxPassword.value = 'pw';
ctrl.packageJson.value = '{"v":1}';
const imported = await ctrl.importPackage();
check(imported?.video_id === 'v9', 'импорт пакета возвращает DTO');
check(issued.includes('import:pw:'), 'секрет передан в импорт');
check(ctrl.packageJson.value === '', 'поле пакета очищено');
const uploaded = await ctrl.uploadBlobs('v1');
check(uploaded?.uploaded === 4 && issued.includes('upload:v1'), 'загрузка блобов в хранилище');

await ctrl.openAccess('v1');
ctrl.grants.value = [{ grant_id: 'g1' }];
await ctrl.clearSku();
check(calls.includes('skuClear:v1') || calls.some((c) => c.startsWith('skuClear:')), 'цена убрана');
ctrl.skuPriceRub.value = '149'; ctrl.skuPeriodDays.value = '30';
const sku = await ctrl.saveSku();
check(sku?.price_kopecks === 14900 && issued.includes('sku:14900:30'), 'цена SKU сохранена');
check(ctrl.skuStatus.value.includes('video_sku_saved'), 'статус цены');
await ctrl.blockVideo('v1');
check(calls.includes('blockVideo:v1') && ctrl.blockedVideos.value.includes('v1'), 'видео скрыто');
await ctrl.unblockVideo('v1');
check(calls.includes('unblockVideo:v1'), 'видео показано');
await ctrl.unblockAuthor('aa:bb');
check(calls.includes('unblock:aa:bb') && ctrl.blockStatus.value.includes('video_author_unblocked'), 'разблокировка автора');
const mod = await ctrl.moderateReport('sig-1', 'dismiss');
check(mod?.reports?.length === 0 && calls.includes('moderate:dismiss') && ctrl.moderationStatus.value.includes('video_moderated'), 'действие по жалобе');
ctrl.reportReason.value = 'copyright'; ctrl.reportDetail.value = 'my clip';
const rep = await ctrl.reportVideo('v1');
check(rep?.video_id === 'v1' && calls.includes('report:v1') && ctrl.reportStatus.value.includes('video_report_created'), 'жалоба на видео подписана');
check(ctrl.lastReportJson.value.includes('"video_id":"v1"'), 'JSON жалобы для ручной передачи');
await ctrl.blockAuthor('aa:bb');
check(calls.includes('block:aa:bb') && ctrl.blockStatus.value.includes('video_author_blocked'), 'блокировка автора');
const rr = await ctrl.refreshReplica();
check(calls.some((c) => c.startsWith('replicaRefresh:')), 'оффер реплики обновлён');
const bj = await ctrl.exportBackup();
check(bj.includes('vault_video_metadata_backup') && ctrl.backupStatus.value.includes('video_backup_exported'), 'экспорт метаданных');
const bi = await ctrl.importBackup();
check(bi?.skus === 1 && ctrl.backupStatus.value.includes('1/1/1/1'), 'импорт метаданных');
ctrl.replicaFetchId.value = 'v-rep';
const rf = await ctrl.fetchReplica();
check(rf?.fetched === 2 && calls.includes('replicaFetch:v-rep') && ctrl.replicaFetchStatus.value.includes('2/2'), 'шифроблобы реплики загружены');
ctrl.replicaFps.value = 'aa:bb, sfera-storage';
const rp = await ctrl.saveReplica();
check(rp?.allowed?.length === 2 && calls.includes('replica:aa:bb|sfera-storage') && ctrl.replicaStatus.value.includes('video_replica_saved'), 'реплики сохранены');
ctrl.revokeOrderId.value = 'ord-v1';
const rv = await ctrl.revokeOrder();
check(rv?.revoked === 1 && calls.includes('revokeOrder:ord-v1') && ctrl.revokeStatus.value.includes('1'), 'отзыв доступа по заказу');
ctrl.receiptOrderId.value = 'ord-v1'; ctrl.receiptJson.value = '{}'; ctrl.receiptProvider.value = 'aa';
const rc = await ctrl.attachReceipt();
check(rc?.status === 'Paid' && calls.includes('receipt:ord-v1') && ctrl.receiptStatus.value.includes('video_receipt_attached'), 'прикрепление квитанции');
ctrl.invoiceOrderId.value = 'ord-v1';
const inv = await ctrl.invoiceVideoOrder();
check(inv?.amount_kopecks === 14900 && calls.includes('invoice:ord-v1'), 'выставление счёта по видео-заказу');
check(ctrl.invoiceStatus.value.includes('149'), 'статус счёта');
ctrl.offerOrderLink.value = 'sfera://video/v-offer?offer=31aa:14900:30';
const oo = await ctrl.orderFromOffer();
check(oo?.order_id === 'o-offer' && calls.includes('offerOrder:sfera://video/v-offer?offer=31aa:14900:30'), 'заказ по ссылке оффера');
check(ctrl.offerOrderStatus.value.includes('video_offer_order_created'), 'статус заказа по офферу');
const ag = await ctrl.autoGrantOrders();
check(ag?.granted === 1 && ctrl.autoGrantStatus.value.includes('1 / 1 / 1 / 2 / 0'), 'автовыдача оплаченных заказов');
ctrl.grantOrderId.value = 'ord-1';
const og = await ctrl.grantForOrder();
check(og?.grant_id === 'og' && issued.includes('order:ord-1'), 'выдача гранта по заказу');
check(ctrl.grantStatus.value.includes('video_order_granted'), 'статус заказа');
ctrl.entitlementRecipient.value = 'aa:bb';
ctrl.entitlementId.value = 'ent-1';
ctrl.entitlementJson.value = '{"v":1}';
const ent = await ctrl.issueEntitlement();
check(ent?.grant?.grant?.grant_id === 'ent-g' && issued.includes('ent:ent-1:aa:bb'), 'выдача гранта по праву');
check(ctrl.grantStatus.value.includes('video_entitlement_issued'), 'статус выдачи по праву');
const sent = await ctrl.sendGrant('g1');
check(sent?.delivery === 'queued' && issued.includes('send:g1'), 'отправка гранта в очередь');
check(ctrl.grantStatus.value.includes('video_grant_sent'), 'статус отправки гранта');
const exported = await ctrl.exportPackage('g1');
check(exported?.package_json?.includes('pkg') === true && issued.includes('export:g1'), 'экспорт пакета гранта');
check(ctrl.exportedPackage.value.includes('pkg'), 'JSON пакета показан');
const revoked = await ctrl.revokeGrant('g1');
check(revoked?.revoked === true && issued.includes('revoke:g1'), 'отзыв гранта');
check(ctrl.grantStatus.value.includes('video_grant_revoked'), 'статус отзыва');
const upd = await ctrl.updateVisibility('v1', 'unlisted', true, '604800');
check(upd?.video_id === 'v2' && issued.includes('vis:v1:unlisted:true:604800'), 'смена видимости, пароля и срока');
check(ctrl.status.value.includes('video_policy_updated'), 'статус смены видимости');
await ctrl.deleteVideo('v1');
check(issued.includes('delete:v1'), 'удаление видео вызвано');
check(ctrl.accessVideoId.value === '', 'панель доступа закрыта после удаления');
check(ctrl.status.value.includes('video_deleted'), 'статус удаления');
ctrl.catalogQuery.value = 'test';
ctrl.catalogSource.value = 'own';
ctrl.catalogVisibility.value = 'public';
ctrl.catalogSort.value = 'newest';
await ctrl.searchCatalog();
check(ctrl.catalogItems.value.length === 1 && ctrl.catalogItems.value[0].source === 'own', 'каталог находит своё видео');
check(issued.includes('catalog:test:own:public:newest'), 'фильтры каталога переданы');
ctrl.storagePreset.value = 'webdav';
ctrl.storageUrl.value = 'https://dav.example';
ctrl.storageLogin.value = 'u';
ctrl.storageSecret.value = 's';
await ctrl.saveStorage();
check(issued.includes('storage:webdav') && ctrl.status.value.includes('video_storage_saved'), 'настройки хранилища сохраняются');
await ctrl.deleteVideo('v2');
check(issued.includes('delete:v2'), 'удаление полученного видео');

const bad = createVideoSectionController({
  api: {
    t: (k) => k,
    videoList: async () => { throw new Error('down'); },
    videoInbox: async () => [],
    videoPlay: async () => { throw new Error('nope'); },
  },
});
await bad.loadAll();
check(bad.status.value.includes('video_load_fail'), 'ошибка списка показывается через локаль');
await bad.play('v1');
check(bad.status.value.includes('video_play_fail'), 'ошибка плеера показывается через локаль');

console.log('video: ok');
