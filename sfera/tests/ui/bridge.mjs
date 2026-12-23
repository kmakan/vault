#!/usr/bin/env node
// Гейт UI-адаптера: вызовы и DTO, без бизнес-логики в JS.
import { readFileSync, readdirSync } from 'node:fs';
import { createBridge, COMMANDS } from '../../src/ui/bridge.js';

function fail(msg) { console.error(`FAIL: ${msg}`); process.exit(1); }
function check(cond, msg) { if (!cond) fail(msg); }

const calls = [];
const bridge = createBridge(async (name, args) => {
  calls.push({ name, args });
  if (name === COMMANDS.apiVersion) return 1;
  if (name === COMMANDS.linkStatus) return { linked: false, account_fp: null };
  if (name === COMMANDS.identity) return { v: 1, fp: 'aa:bb', pub_key: '00' };
  if (name === COMMANDS.feed) return [{ id: 'p1' }];
  if (name === COMMANDS.contacts) return [{ fp: 'aa:bb' }];
  if (name === COMMANDS.audiences) return [{ id: 'sphere_close' }];
  if (name === COMMANDS.publishPost) return { v: 1, id: 'p2' };
  if (name === COMMANDS.profile) return { v: 1 };
  if (name === COMMANDS.storeCaps) return { kind: 'Local' };
  if (name === COMMANDS.companion) return { install: false, target: 'vault://open' };
  if (name === COMMANDS.plans) return [{ months: 1, kopecks: 14900 }];
  if (name === COMMANDS.planFor) return { months: 12, kopecks: 149000 };
  if (name === COMMANDS.mediaKind) return 'Video';
  if (name === COMMANDS.orgAllowsMedia) return false;
  if (name === COMMANDS.uploadAvatar) {
    return { v: 1, avatar: { blob_id: 'aa', mime: 'image/png', size: 3 } };
  }
  if (name === COMMANDS.libraryOpen) {
    return { v: 1, blob_id: 'aa', mime: 'image/png', kind: 'Image', size: 3, data_base64: 'AAA' };
  }
  if (name === COMMANDS.libraryStream) {
    return { v: 1, blob_id: 'aa', mime: 'video/mp4', size: 9, url: 'sfera-media://localhost/aa' };
  }
  if (name === COMMANDS.libraryThumb) {
    return { v: 1, blob_id: 'aa', mime: 'image/jpeg', kind: 'Image', size: 3, data_base64: 'AAA' };
  }
  if (name === COMMANDS.audienceMembers) {
    return { v: 1, id: 'sphere_close', epoch: 2, members: ['aa:bb'] };
  }
  if (name === COMMANDS.setAudienceMembers) return { v: 1, changed: true };
  if (name === COMMANDS.setMyProfile) return { v: 1, outcome: 'inserted' };
  if (name === COMMANDS.receiveProfile) return { v: 1, outcome: 'updated' };
  if (name === COMMANDS.receiveInbox) return {
    scanned: 2, candidates: 1, accepted: 1, duplicates: 0, rejected: 0,
    profiles: 0, comments: 1, reactions: 0, business_cards: 1,
  };
  if (name === COMMANDS.deliverBusinessCard) {
    return { id: 'card:peer:fp', kind: 'business_card', ts: 1000, sealed: 1, skipped: 0, failed: 0, recipients: [] };
  }
  if (name === COMMANDS.peerBusinessCards) {
    return [{
      card: {
        author: { fp: 'peer:fp' },
        catalog: [{ sku: 'coffee-1', title: 'Coffee', price_kopecks: 29900, in_stock: true }],
      },
      sig: 'x',
    }];
  }
  if (name === COMMANDS.openReceivedAvatar) {
    return { v: 1, blob_id: 'aa', mime: 'image/png', kind: 'Image', size: 3, data_base64: 'AAA' };
  }
  if (name === COMMANDS.syncOutbox) return { v: 1, inserted: 1, duplicates: 0, rejected: 0 };
  if (name === COMMANDS.syncStatus) return { v: 1, pending: 2, failed: 0, sent: 3, due: 0, has_transport: false };
  if (name === COMMANDS.roleOptions) {
    return [{ value: 'friend', can_view_media: true, can_react: true, can_view_history: false, can_request_chat: true, profile: 'full' }];
  }
  if (name === COMMANDS.setContactRole) return null;
  if (name === COMMANDS.channelPurchaseOrders) return [{ order_id: 'order-1', status: 'Paid' }];
  if (name === COMMANDS.orderRequireReceipt) return true;
  if (name === COMMANDS.orderPaymentProvider) return 'ab'.repeat(32);
  if (name === COMMANDS.videoResolve) return { v: 1, blob_id: 'aa', content_type: 'video/mp4', rendition: '720p', part: 'segment' };
  if (name === COMMANDS.videoManifestId) return { v: 1, video_id: 'vid1' };
  if (name === COMMANDS.videoPolicyEvaluate) return { v: 1, granted: true, role: 'viewer', capabilities: { view: true }, deny: null };
  if (name === COMMANDS.videoMediaUrl) return { v: 1, url: 'sfera-media://localhost/video/v/b' };
  if (name === COMMANDS.videoPublish) return { v: 1, video_id: 'vid', title: 'T', renditions: [] };
  if (name === COMMANDS.videoIssuePublic || name === COMMANDS.videoIssuePassword) return { v: 1, grant: { grant: { grant_id: 'g' }, sig: 's' } };
  if (name === COMMANDS.videoIssueLink) return { v: 1, grant: { grant: { grant_id: 'g' }, sig: 's' }, link_secret_hex: 'sec', link_id: 'lid' };
  if (name === COMMANDS.videoIssueAudience) return { v: 1, video_id: 'v', issued: [], skipped: [] };
  if (name === COMMANDS.videoSendGrant) return { v: 1, video_id: 'v', grant_id: 'g', delivery: 'queued', delivery_id: 'd' };
  if (name === COMMANDS.videoInbox) return [{ video_id: 'v', grant_id: 'g', title: 'T' }];
  if (name === COMMANDS.videoList) return [{ video_id: 'v', title: 'T', progressive_blob_id: 'b' }];
  if (name === COMMANDS.videoPlay) return { v: 1, video_id: 'v', url: 'sfera-media://localhost/video/v/b' };
  if (name === COMMANDS.videoPublishLibrary) return { v: 1, video_id: 'vid', title: 'T', renditions: [] };
  if (name === COMMANDS.videoGrants) return [{ grant_id: 'g1', subject_kind: 'public', subject: '' }];
  if (name === COMMANDS.videoInboxPlay) return { v: 1, video_id: 'v', url: 'sfera-media://localhost/video/v/b' };
  if (name === COMMANDS.videoExportPackage) return { v: 1, package_json: '{}' };
  if (name === COMMANDS.videoImportPackage) return { v: 1, video_id: 'v', grant_id: 'g', title: 'T', outcome: 'inserted' };
  if (name === COMMANDS.videoUpload) return { v: 1, video_id: 'v', uploaded: 3 };
  if (name === COMMANDS.videoRevokeGrant) return { v: 1, video_id: 'v', grant_id: 'g', revoked: true };
  if (name === COMMANDS.videoDelete) return { v: 1, video_id: 'v', deleted: true };
  if (name === COMMANDS.videoPositionGet) return { v: 1, video_id: 'v', position_ms: 1200 };
  if (name === COMMANDS.videoPositionSet) return { v: 1, video_id: 'v', position_ms: 4200 };
  if (name === COMMANDS.videoViewComplete) return { v: 1, video_id: 'v', completions: 1 };
  if (name === COMMANDS.videoStats) return { v: 1, videos: 2, views: 7, completions: 1 };
  return null;
});

check((await bridge.apiVersion()) === 1, 'api version passed through');
check((await bridge.linkStatus()).linked === false, 'link status passed through');
check((await bridge.identity()).fp === 'aa:bb', 'identity DTO');
check((await bridge.feed()).length === 1, 'feed DTO');
check((await bridge.contacts()).length === 1, 'contacts DTO');
check((await bridge.audiences())[0].id === 'sphere_close', 'audiences DTO');
const req = { v: 1, ts: 1, body: 'hi', audience: { id: 'a' }, media: [], now: 1 };
check((await bridge.publishPost(req)).id === 'p2', 'publish DTO');
check((await bridge.profile('aa:bb')).v === 1, 'profile DTO');
check((await bridge.storeCaps()).kind === 'Local', 'caps DTO');

const companion = await bridge.companionAction(true);
check(companion.install === false, 'companion install flag');
check(companion.target === 'vault://open', 'companion target');
check(companion.labelKey === 'companion_open', 'companion label comes from UI keys');

const plans = await bridge.plans({ plans: [] });
check(plans.length === 1, 'plans DTO passed through');
const plan = await bridge.planFor({ plans: [] }, 12);
check(plan.months === 12, 'plan_for passed through');
check((await bridge.mediaKind('video/mp4')) === 'Video', 'media kind from Rust');
check((await bridge.orgAllowsMedia('viewer')) === false, 'org rights from Rust');
const avatar = await bridge.uploadAvatar('image/png', 'AAA');
check(avatar.avatar.blob_id === 'aa', 'avatar ref from Rust');
const content = await bridge.libraryOpen('aa');
check(content.kind === 'Image' && content.data_base64 === 'AAA', 'library content from Rust');
const thumb = await bridge.libraryThumb('aa');
check(thumb.mime === 'image/jpeg', 'thumbnail from Rust');
const stream = await bridge.libraryStream('aa');
check(stream.url === 'sfera-media://localhost/aa' && stream.size === 9, 'stream URL from Rust');
const members = await bridge.audienceMembers('sphere_close');
check(members.epoch === 2 && members.members.length === 1, 'audience members from Rust');
const changed = await bridge.setAudienceMembers({ v: 1, id: 'sphere_close', members: ['aa:bb'] });
check(changed.changed === true, 'membership change from Rust');
const saved = await bridge.setMyProfile({
  v: 1, ts: 1, display_name: 'Ann', bio: '', avatar: null, links: [], now: 1,
});
check(saved.outcome === 'inserted', 'profile save outcome');
const envelope = { v: 1, from_x25519: 'aa' };
check((await bridge.receiveProfile(envelope)).outcome === 'updated', 'received profile outcome');
check((await bridge.receiveInbox()).comments === 1, 'IMAP comment notification count');
const received = await bridge.openReceivedAvatar('profile-author');
check(received.data_base64 === 'AAA', 'received avatar from manifest');
check((await bridge.syncOutbox(1000)).inserted === 1, 'delivery report from Rust');
const sync = await bridge.syncStatus(1000);
check(sync.pending === 2 && sync.sent === 3 && sync.has_transport === false, 'outbox status from Rust');
const roles = await bridge.roleOptions();
check(roles[0].value === 'friend' && roles[0].profile === 'full', 'role presets from Rust');
await bridge.setContactRole({ v: 1, fp: 'aa:bb', role: 'friend' });
const offers = await bridge.channelPurchaseOrders('paid-news');
check(offers.length === 1 && offers[0].order_id === 'order-1', 'channel purchase orders passed through');
const requireReceipt = await bridge.orderRequireReceipt();
check(requireReceipt === true, 'require-receipt setting comes from Rust');
const provider = await bridge.orderPaymentProvider();
check(provider === 'ab'.repeat(32), 'trusted provider key comes from Rust');
const cardReport = await bridge.deliverBusinessCard('peer:fp', 1000);
check(cardReport.kind === 'business_card' && cardReport.sealed === 1, 'business-card delivery report from Rust');
const peerCards = await bridge.peerBusinessCards();
check(
  peerCards.length === 1 && peerCards[0].card.catalog[0].sku === 'coffee-1',
  'signed peer catalog read from Rust',
);

check(calls.length === 33, `expected 33 invoke calls, got ${calls.length}`);
check(calls.every((c) => typeof c.name === 'string'), 'command names');
check(calls[9].args.deepLinkHandled === true, 'companion arg');
check(calls[13].args.role === 'viewer', 'org role arg');
check(calls[14].args.dataBase64 === 'AAA', 'avatar bytes passed to Rust');
check(calls[15].args.blobId === 'aa', 'library open arg');
check(calls[16].args.blobId === 'aa', 'library thumb arg');
check(calls[17].args.blobId === 'aa', 'library stream arg');
check(calls[18].args.id === 'sphere_close', 'audience members arg');
check(calls[19].args.req.id === 'sphere_close', 'set members arg');
check(calls[20].args.req.display_name === 'Ann', 'profile request passed unchanged');
check(calls[21].args.envelope === envelope, 'sealed envelope passed unchanged');
check(calls[22].name === COMMANDS.receiveInbox && calls[22].args === undefined, 'explicit IMAP cycle');
check(calls[23].name === COMMANDS.openReceivedAvatar && calls[23].args.profileId === 'profile-author', 'only profile id is passed for received avatar');
check(calls[24].args.now === 1000, 'sync outbox time passed through');
check(calls[25].args.now === 1000, 'sync status time passed through');
check(calls[26].name === COMMANDS.roleOptions, 'role options command');
check(calls[27].args.req.role === 'friend' && calls[27].args.req.fp === 'aa:bb', 'role request passed unchanged');
check(calls[28].name === COMMANDS.channelPurchaseOrders && calls[28].args.channelId === 'paid-news', 'channel orders arg');
check(calls[29].name === COMMANDS.orderRequireReceipt && calls[29].args === undefined, 'require-receipt command has no args');
check(calls[30].name === COMMANDS.orderPaymentProvider && calls[30].args === undefined, 'provider command has no args');
check(
  calls[31].name === COMMANDS.deliverBusinessCard
    && calls[31].args.peer === 'peer:fp' && calls[31].args.ts === 1000,
  'business-card delivery passes peer and clock',
);
check(
  calls[32].name === COMMANDS.peerBusinessCards && calls[32].args === undefined,
  'peer catalog command has no args',
);
check(calls[6].args.req === req, 'publish request passed unchanged');

let threw = false;
// Жалоба на контент: адаптер только передаёт поля, ничего не решая сам.
calls.length = 0;
await bridge.reportContent({ postId: 'p1', authorFp: 'aa:bb', postTs: 1, body: 'x', reason: null, reporterFp: 'cc:dd' });
check(calls.length === 1, 'reportContent must call Rust once');
check(calls[0].name === COMMANDS.reportContent, 'reportContent command name');
check(calls[0].args?.postId === 'p1', 'postId must be forwarded');
check(calls[0].args?.reporterFp === 'cc:dd', 'reporter fingerprint must be forwarded');
check(COMMANDS.reportContent === 'sfera_report_content', 'command name must match Rust');

calls.length = 0;
const videoReq = { v: 1, manifest: { manifest: {} }, grant: { grant: {} }, policy_hash: 'p', now: 1, part: 'auto' };
const resolved = await bridge.videoResolve(videoReq);
check(resolved.blob_id === 'aa' && resolved.rendition === '720p', 'video resolve DTO from Rust');
check(calls[0].name === COMMANDS.videoResolve && calls[0].args.req === videoReq, 'video resolve request passed unchanged');
const mid = await bridge.videoManifestId({ v: 1, manifest: { manifest: {} } });
check(mid.video_id === 'vid1', 'video manifest id from Rust');
check(calls[1].name === COMMANDS.videoManifestId && calls[1].args.req.v === 1, 'video manifest id arg');
const access = await bridge.videoPolicyEvaluate({ v: 1, policy: {}, viewer: {} });
check(access.granted === true && access.capabilities.view === true, 'video policy access from Rust');
check(calls[2].name === COMMANDS.videoPolicyEvaluate && calls[2].args.req.v === 1, 'video policy arg');
const media = await bridge.videoMediaUrl({ v: 1, video_id: 'v', blob_id: 'b' });
check(media.url === 'sfera-media://localhost/video/v/b', 'video media url from Rust');
check(calls[3].name === COMMANDS.videoMediaUrl && calls[3].args.req.blob_id === 'b', 'video media url arg');
const pubReq = { v: 1, input_path: '/tmp/clip.mp4', title: 'T', now: 1 };
const pub = await bridge.videoPublish(pubReq);
check(pub.video_id === 'vid' && pub.title === 'T', 'video publish DTO from Rust');
check(calls[4].name === COMMANDS.videoPublish && calls[4].args.req === pubReq, 'video publish request passed unchanged');
calls.length = 0;
const grant = await bridge.videoIssuePublic({ v: 1, video_id: 'v', now: 1 });
check(grant.grant.sig === 's' && grant.grant.grant.grant_id === 'g', 'video public grant DTO');
const link = await bridge.videoIssueLink({ v: 1, video_id: 'v', now: 1 });
check(link.link_id === 'lid' && link.link_secret_hex === 'sec', 'video link grant DTO');
const pw = await bridge.videoIssuePassword({ v: 1, video_id: 'v', now: 1, password: 'p' });
check(pw.grant.sig === 's', 'video password grant DTO');
check(calls[0].name === COMMANDS.videoIssuePublic && calls[1].name === COMMANDS.videoIssueLink && calls[2].name === COMMANDS.videoIssuePassword, 'issue command names');
calls.length = 0;
const audience = await bridge.videoIssueAudience({ v: 1, video_id: 'v', now: 1 });
check(audience.video_id === 'v' && audience.issued.length === 0, 'video audience grant DTO');
check(calls.length === 1 && calls[0].name === COMMANDS.videoIssueAudience && calls[0].args.req.v === 1, 'audience issue arg');
calls.length = 0;
const sent = await bridge.videoSendGrant({ v: 1, video_id: 'v', grant_id: 'g', now: 1 });
check(sent.delivery === 'queued' && sent.delivery_id === 'd', 'video send grant DTO');
const inbox = await bridge.videoInbox();
check(inbox.length === 1 && inbox[0].video_id === 'v', 'video inbox DTO');
check(calls.length === 2 && calls[0].name === COMMANDS.videoSendGrant && calls[1].name === COMMANDS.videoInbox, 'send/inbox commands');
calls.length = 0;
const ownerList = await bridge.videoList();
check(ownerList.length === 1 && ownerList[0].video_id === 'v', 'video owner list DTO');
const played = await bridge.videoPlay({ v: 1, video_id: 'v' });
check(played.url.endsWith('/video/v/b'), 'video play URL from Rust');
check(calls.length === 2 && calls[0].name === COMMANDS.videoList && calls[1].name === COMMANDS.videoPlay, 'list/play command names');
calls.length = 0;
const pubLib = await bridge.videoPublishLibrary({ v: 1, blob_id: 'b', title: 'T', now: 1 });
check(pubLib.video_id === 'vid', 'video publish from library DTO');
check(calls.length === 1 && calls[0].name === COMMANDS.videoPublishLibrary && calls[0].args.req.blob_id === 'b', 'publish library arg');
calls.length = 0;
const grants = await bridge.videoGrants({ v: 1, video_id: 'v' });
check(grants.length === 1 && grants[0].grant_id === 'g1', 'video grants DTO');
check(calls[0].name === COMMANDS.videoGrants && calls[0].args.req.video_id === 'v', 'video grants arg');
calls.length = 0;
const inboxPlay = await bridge.videoInboxPlay({ v: 1, video_id: 'v', now: 1 });
check(inboxPlay.url.endsWith('/video/v/b'), 'video inbox play URL');
check(calls[0].name === COMMANDS.videoInboxPlay && calls[0].args.req.video_id === 'v', 'video inbox play arg');
calls.length = 0;
const pkg = await bridge.videoExportPackage({ v: 1, video_id: 'v', grant_id: 'g' });
check(pkg.package_json === '{}', 'video export package DTO');
const imp = await bridge.videoImportPackage({ v: 1, package_json: '{}', now: 1 });
check(imp.outcome === 'inserted', 'video import package DTO');
check(calls.length === 2 && calls[0].name === COMMANDS.videoExportPackage && calls[1].name === COMMANDS.videoImportPackage, 'export/import commands');
calls.length = 0;
const up = await bridge.videoUpload({ v: 1, video_id: 'v' });
check(up.uploaded === 3, 'video upload blobs DTO');
check(calls.length === 1 && calls[0].name === COMMANDS.videoUpload && calls[0].args.req.video_id === 'v', 'video upload arg');
calls.length = 0;
const rev = await bridge.videoRevokeGrant({ v: 1, video_id: 'v', grant_id: 'g' });
check(rev.revoked === true, 'video revoke grant DTO');
check(calls[0].name === COMMANDS.videoRevokeGrant && calls[0].args.req.grant_id === 'g', 'revoke grant arg');
calls.length = 0;
const del = await bridge.videoDelete({ v: 1, video_id: 'v' });
check(del.deleted === true, 'video delete DTO');
check(calls[0].name === COMMANDS.videoDelete && calls[0].args.req.video_id === 'v', 'video delete arg');
calls.length = 0;
const posGet = await bridge.videoPositionGet({ v: 1, video_id: 'v' });
check(posGet.position_ms === 1200, 'video position get DTO');
check(calls[0].name === COMMANDS.videoPositionGet && calls[0].args.req.video_id === 'v', 'position get arg');
calls.length = 0;
const posSet = await bridge.videoPositionSet({ v: 1, video_id: 'v', position_ms: 4200 });
check(posSet.position_ms === 4200, 'video position set DTO');
check(calls[0].name === COMMANDS.videoPositionSet && calls[0].args.req.position_ms === 4200, 'position set arg');
calls.length = 0;
const comp = await bridge.videoViewComplete({ v: 1, video_id: 'v' });
check(comp.completions === 1, 'video completion DTO');
check(calls[0].name === COMMANDS.videoViewComplete && calls[0].args.req.video_id === 'v', 'view complete arg');
calls.length = 0;
const vstats = await bridge.videoStats({ v: 1 });
check(vstats.views === 7 && vstats.videos === 2 && vstats.completions === 1, 'video stats DTO');
check(calls[0].name === COMMANDS.videoStats && calls[0].args.req.v === 1, 'video stats arg');
calls.length = 0;
await bridge.videoOrderInvoice('o1', 99);
check(calls[0].name === COMMANDS.videoOrderInvoice
  && calls[0].args.orderId === 'o1' && calls[0].args.now === 99, 'video order invoice arg');
calls.length = 0;
await bridge.videoCatalog({ v: 1, query: 'q' });
check(calls[0].name === COMMANDS.videoCatalog && calls[0].args.req.query === 'q', 'video catalog arg');
calls.length = 0;
await bridge.videoReportModerate('sig', 'dismiss');
check(calls[0].name === COMMANDS.videoReportModerate
  && calls[0].args.sig === 'sig' && calls[0].args.action === 'dismiss', 'video report moderate arg');
calls.length = 0;
await bridge.videoSkuClear('vid');
check(calls[0].name === COMMANDS.videoSkuClear && calls[0].args.videoId === 'vid', 'video sku clear arg');
calls.length = 0;
await bridge.videoReports();
check(calls[0].name === COMMANDS.videoReports && calls[0].args === undefined, 'video reports no-arg');
calls.length = 0;
await bridge.videoBackupImport('{"v":1}');
check(calls[0].name === COMMANDS.videoBackupImport && calls[0].args.json === '{"v":1}', 'video backup import arg');


// Каждый bridge.* из src/ui/*.js обязан существовать в мосте: иначе вызов
// падает TypeError в рантайме, а UI-тесты с моками этого не видят (так были
// потеряны videoPositionGet/Set и 32 видео-команды в декабре).
const probe = createBridge(async () => null);
const missingMethods = new Set();
for (const file of readdirSync(new URL('../../src/ui/', import.meta.url))) {
  if (!file.endsWith('.js')) continue;
  const text = readFileSync(new URL('../../src/ui/' + file, import.meta.url), 'utf8');
  for (const m of text.matchAll(/bridge\.([A-Za-z0-9_]+)\s*\(/g)) {
    if (typeof probe[m[1]] !== 'function') missingMethods.add(m[1] + ' (' + file + ')');
  }
}
check(missingMethods.size === 0, 'все bridge.* из UI есть в мосте: ' + [...missingMethods].join(', '));

// И каждая команда из COMMANDS обязана существовать в Rust (#[tauri::command]):
// иначе invoke упадёт «command not found», хотя в JS всё выглядит зелёным.
const rustRoot = new URL('../../', import.meta.url);
const rustFiles = [
  'crates/social-ffi/src/lib.rs',
  'crates/social-ffi-extra/src/lib.rs',
  ...readdirSync(new URL('src-tauri/src/', rustRoot)).filter((f) => f.endsWith('.rs')).map((f) => 'src-tauri/src/' + f),
];
const rustSrc = rustFiles.map((f) => readFileSync(new URL(f, rustRoot), 'utf8')).join('\n');
const missingCommands = Object.values(COMMANDS).filter((cmd) => !new RegExp('fn ' + cmd + '\\s*[<(]').test(rustSrc));
check(missingCommands.length === 0, 'все команды COMMANDS есть в Rust: ' + missingCommands.join(', '));

try { createBridge(null); } catch { threw = true; }
check(threw, 'missing invoke must fail early');

console.log('OK: Sfera UI adapter — вызовы Rust-команд без логики в JS');
