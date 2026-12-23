#!/usr/bin/env node
// Гейт состояния UI: оркестрация вызовов Rust, без правил в JS.
import { readFileSync, readdirSync } from 'node:fs';
import { createAppState } from '../../src/ui/app.js';

function fail(msg) { console.error(`FAIL: ${msg}`); process.exit(1); }
function check(cond, msg) { if (!cond) fail(msg); }

const audience = { id: 'sphere_close', epoch: 1, spec: { Sphere: { id: 'sphere_close' } } };
const calls = [];
let paidInboxNow;
let failFeed = false;
let sphereMembers = ['aa:bb'];
let myProfile = { profile: { display_name: 'Ann', bio: '', links: [] }, sig: 'x' };
let contactRole = 'friend';
let roleRequest = null;
let streamCalls = [];
let openCalls = [];
let receivedProfile = null;
let avatarCalls = [];
let inboxCalls = 0;
let cardDeliveryCalls = [];
let peerCardCalls = 0;

const bridge = {
  apiVersion: async () => 7,
  linkStatus: async () => ({ linked: false, account_fp: null }),
  identity: async () => ({ v: 7, fp: 'aa:bb', pub_key: '00' }),
  feed: async () => {
    if (failFeed) throw new Error('feed down');
    return [{ id: 'p1' }];
  },
  contacts: async () => [{ fp: 'peer:fp', role: contactRole }, { fp: 'aa:bb', role: contactRole }],
  roleOptions: async () => [
    { value: 'friend', can_view_media: true, can_react: true, can_view_history: false, can_request_chat: true, profile: 'full' },
    { value: 'restricted', can_view_media: false, can_react: false, can_view_history: false, can_request_chat: false, profile: 'none' },
  ],
  setContactRole: async (req) => {
    roleRequest = req;
    contactRole = req.role;
    return null;
  },
  audiences: async () => [audience],
  audienceMembers: async (id) => ({ v: 7, id, epoch: 1, members: [...sphereMembers] }),
  setAudienceMembers: async (req) => {
    sphereMembers = [...req.members];
    return { v: 7, changed: true };
  },
  storeCaps: async () => ({ kind: 'Local', range: true }),
  profile: async (fp) => fp === 'peer:fp' ? receivedProfile : myProfile,
  receiveInbox: async () => {
    inboxCalls += 1;
    return { scanned: 2, candidates: 1, accepted: 1, duplicates: 0, rejected: 0 };
  },
  openReceivedAvatar: async (id) => {
    avatarCalls.push(id);
    return { v: 7, blob_id: 'remote-avatar', mime: 'image/png', kind: 'Image', size: 3, data_base64: 'REMOTE' };
  },
  setMyProfile: async (req) => {
    myProfile = {
      profile: {
        display_name: req.display_name,
        bio: req.bio,
        avatar: req.avatar ?? null,
        links: req.links,
      },
      sig: 'x',
    };
    return { v: 7, outcome: 'inserted' };
  },
  uploadAvatar: async (mime) => ({
    v: 7, avatar: { blob_id: 'av1', mime, size: 12 },
  }),
  libraryItems: async () => [],
  libraryForget: async () => true,
  libraryOpen: async (blobId) => {
    openCalls.push(blobId);
    return {
      v: 7, blob_id: blobId, mime: 'image/png', kind: 'Image', size: 3, data_base64: 'AAA',
    };
  },
  libraryStream: async (blobId) => {
    streamCalls.push(blobId);
    const mime = blobId === 'blob-3' ? 'video/mp4' : 'audio/ogg';
    return {
      v: 7, blob_id: blobId, mime, size: 9,
      url: `sfera-media://localhost/${blobId}`,
    };
  },
  libraryThumb: async (blobId) => ({
    v: 7, blob_id: blobId, mime: 'image/jpeg', kind: 'Image', size: 3, data_base64: 'AAA',
  }),
  mediaKind: async (mime) => (mime.startsWith('image/') ? 'Image' : 'Document'),
  syncStatus: async () => ({ v: 7, pending: 2, failed: 0, due: 0, has_transport: false }),
  publishPost: async (req) => { calls.push(req); return { v: 7, id: 'p2', ts: req.ts }; },
  discussion: async (postId) => ({
    v: 7, post_id: postId, comments: [], reactions: [{ emoji: '❤️', count: 1, authors: [] }],
  }),
  commentOnPost: async (req) => { calls.push({ command: 'comment', ...req }); return { comment: { id: 'c1' } }; },
  reactToPost: async (req) => { calls.push({ command: 'reaction', ...req }); return { reaction: { version: 1 } }; },
  companionAction: async (handled) => ({ install: !handled, target: 'vault://open' }),
  publicChannels: async () => [{ v: 7, id: 'news', title: 'Новости', description: '', creator_fp: 'aa:bb', created_at: 1, posts: 1, latest_ts: 1000 }],
  publicChannel: async (id) => ({
    v: 7,
    channel: { v: 7, id, title: 'Новости', description: '', creator_fp: 'aa:bb', created_at: 1, posts: 1, latest_ts: 1000 },
    posts: [{ id: 'pub1', ts: 1000, body: 'публичный пост', signed: { post: { author: { fp: 'aa:bb' } }, sig: 'pubsig' } }],
  }),
  createPublicChannel: async (req) => {
    calls.push({ command: 'create-channel', ...req });
    return { v: 7, id: req.id, title: req.title, description: req.description, creator_fp: 'aa:bb', created_at: req.now, posts: 0, latest_ts: null };
  },
  publishPublicPost: async (req) => {
    calls.push({ command: 'publish-public', ...req });
    return { id: 'pub2', ts: req.ts, body: req.body };
  },
  syncPublicChannel: async (req) => {
    calls.push({ command: 'sync-public', ...req });
    return { channel: req.channel_id, inserted: 1, duplicates: 0, posts: 2 };
  },
  updatePublicChannel: async (req) => {
    calls.push({ command: 'update-public', ...req });
    return { v: 7, id: req.id, title: req.title, description: req.description, creator_fp: 'aa:bb', created_at: 1, posts: 1, latest_ts: 1000 };
  },
  setCreatorCatalog: async (req) => {
    calls.push({ command: 'set-catalog', ...req });
    return {
      creator: { fp: 'aa:bb' },
      plans: req.plans.map((plan) => ({ ...plan, kopecks: Math.round(Number(plan.amount) * 100) })),
      sig: 'catsig',
    };
  },
  clearCreatorCatalog: async (req) => {
    calls.push({ command: 'clear-catalog', ...req });
    return { v: 7, id: req.channel_id, title: 'Новости', description: '', creator_fp: 'aa:bb', created_at: 1, posts: 1, latest_ts: 1000 };
  },
  uploadPublicMedia: async (req) => {
    calls.push({ command: 'upload-public-media', ...req });
    return { blob_id: 'a'.repeat(64), mime: 'image/png', size: 12 };
  },
  submitPublicComment: async (req) => {
    calls.push({ command: 'submit-public-comment', ...req });
    return { comment: { id: 'comment-1', target: { post_id: { to_hex: () => 'post-1' } }, body: req.body } };
  },
  publicComments: async (channelId, postId, baseUrl) => {
    calls.push({ command: 'public-comments', channelId, postId, baseUrl });
    return [{ comment: { id: 'comment-1', body: 'Комментарий' } }];
  },
  licenseRequest: async (req) => {
    calls.push({ command: 'license-request', ...req });
    return { account_pub: 'aa'.repeat(32), ts: req.ts, nonce: req.nonce, fp: req.device_fp, sig: 's1' };
  },
  licenseGrant: async (status, body) => {
    calls.push({ command: 'license-grant', status });
    return { v: 1, token: 't1', plan: 'pro', paid_until: 2000, sub: 7 };
  },
  licenseActive: async () => true,
  license: async () => ({ v: 1, token: 't1', plan: 'pro', paid_until: 2000, sub: 7 }),
  fetchLicense: async (req) => {
    calls.push({ command: 'fetch-license', ...req });
    return { v: 1, token: 't1', plan: 'pro', paid_until: 2000, sub: 7 };
  },
  businessCard: async () => null,
  deliverBusinessCard: async (peer, ts) => {
    cardDeliveryCalls.push({ peer, ts });
    return { id: 'card:peer:fp', kind: 'business_card', ts, sealed: 1, skipped: 0, failed: 0, recipients: [] };
  },
  peerBusinessCards: async () => {
    peerCardCalls += 1;
    return [{
      card: {
        author: { fp: 'peer:fp' },
        catalog: [{ sku: 'coffee-1', title: 'Coffee', price_kopecks: 29900, in_stock: true }],
      },
      sig: 'x',
    }];
  },
  setBusinessCard: async (req) => {
    calls.push({ command: 'set-business-card', ...req });
    return { card: { v: 1, type: 'social_business', category: req.category, domain: req.domain }, sig: 's1' };
  },
  businessExpectedTxt: async () => 'v=sf1; fp=aa',
  businessVerifyDomain: async (response) => {
    calls.push({ command: 'verify-domain', response });
    return response === 'v=sf1; fp=aa';
  },
  businessStorefront: async (exportedAt) => {
    calls.push({ command: 'storefront', exportedAt });
    return '{"profile":{},"card":{},"exported_at":2000}';
  },
  paidChannels: async () => [{
    v: 7, id: 'paid-news', title: 'Платные', creator: 'aa:bb', epoch: 1, key_id: 'k1', subscribers: 1,
  }],
  paidChannel: async (id) => ({
    v: 7,
    channel: { v: 7, id, title: 'Платные', creator: 'aa:bb', epoch: 1, key_id: 'k1', subscribers: 1 },
    members: ['aa:bb'],
    grants: [],
  }),
  createPaidChannel: async (req) => {
    calls.push({ command: 'create-paid', ...req });
    return { v: 7, id: req.id, title: req.title, creator: 'aa:bb', epoch: 1, key_id: 'k1', subscribers: 1 };
  },
  addPaidSubscriber: async (req) => {
    calls.push({ command: 'add-paid-subscriber', ...req });
    return {
      v: 7,
      channel: { v: 7, id: req.channel_id, title: 'Платные', creator: 'aa:bb', epoch: 1, key_id: 'k1', subscribers: 2 },
      members: ['aa:bb', req.fp],
    };
  },
  removePaidSubscriber: async (req) => {
    calls.push({ command: 'remove-paid-subscriber', ...req });
    return {
      v: 7,
      channel: { v: 7, id: req.channel_id, title: 'Платные', creator: 'aa:bb', epoch: 2, key_id: 'k2', subscribers: 1 },
      members: ['aa:bb'],
    };
  },
  publishPaidPost: async (req) => {
    calls.push({ command: 'publish-paid', ...req });
    return { v: 7, id: 'paidpost1', channel_id: req.channel_id, epoch: 1, key_id: 'k1', ts: req.ts, body: req.body };
  },
  paidOwnPosts: async (channelId) => [{
    v: 7, id: 'paidpost1', channel_id: channelId, epoch: 1, key_id: 'k1', ts: 1000, body: 'Платный текст',
  }],
  grantPaidAccess: async (req) => {
    calls.push({ command: 'grant-paid', ...req });
    return {
      v: 1,
      delivery: 'queued',
      address: 'peer@example.org',
      bundle: {
        v: 1,
        channel_id: req.channel_id,
        title: 'Платные',
        creator: { fp: 'aa:bb', pub_key: '00' },
        token: { v: 1, kind: 'channel', creator: 'aa:bb', subject: req.subject, plan: req.plan, key_id: 'k1', period_start: 1000, period_end: 2000, issued_at: 1000, payment_id: '', sig: 'sig' },
        wrapped: { audience_id: `paid:${req.channel_id}`, epoch: 1, from_x25519: 'aa', wire: 'bb', header: {} },
        posts: [],
      },
    };
  },
  channelPurchaseOrders: async (channelId) => {
    calls.push({ command: 'channel-purchase-orders', channelId });
    return [{
      v: 7,
      order_id: 'order-1',
      ts: 1000,
      status: 'Paid',
      amount_kopecks: 14900,
      items: [{ sku: 'channel:paid-news:1', quantity: 1 }],
      labels: [],
      signed: {},
    }];
  },
  orderCreate: async (req) => {
    calls.push({ command: 'order-create', ...req });
    return {
      order_id: 'order-new', ts: req.ts, status: 'Requested',
      amount_kopecks: null, items: req.items, labels: [], allowed: ['deliver', 'history'], signed: {},
    };
  },
  orderAccept: async (orderId, ts, labels, autoReply) => {
    calls.push({ command: 'order-accept', orderId, ts, labels, autoReply });
    return { order_id: orderId, status: 'Accepted' };
  },
  orderInvoice: async (orderId, ts, amountKopecks, items) => {
    calls.push({ command: 'order-invoice', orderId, ts, amountKopecks, items });
    return { order_id: orderId, status: 'Invoiced' };
  },
  orderPay: async (orderId, ts, amountKopecks) => {
    calls.push({ command: 'order-pay', orderId, ts, amountKopecks });
    return { order_id: orderId, status: 'Paid' };
  },
  orderAttachReceipt: async (orderId, receiptJson, providerPubKeyHex, ts) => {
    calls.push({ command: 'order-attach-receipt', orderId, receiptJson, providerPubKeyHex, ts });
    return { order_id: orderId, status: 'Paid' };
  },
  orderRefund: async (orderId, refundJson, providerPubKeyHex, ts) => {
    calls.push({ command: 'order-refund', orderId, refundJson, providerPubKeyHex, ts });
    return { order_id: orderId, status: 'Cancelled' };
  },
  orderFulfill: async (orderId, ts) => {
    calls.push({ command: 'order-fulfill', orderId, ts });
    return { order_id: orderId, status: 'Fulfilled' };
  },
  orderCancel: async (orderId, ts, note) => {
    calls.push({ command: 'order-cancel', orderId, ts, note });
    return { order_id: orderId, status: 'Cancelled' };
  },
  orderDeliver: async (orderId, ts) => {
    calls.push({ command: 'order-deliver', orderId, ts });
    return { id: orderId, kind: 'order', ts, sealed: 1, skipped: 0, failed: 0, recipients: [] };
  },
  orderHistory: async (orderId) => [{ order_id: orderId, ts: 1000, status: 'Requested' }],
  orderRequireReceipt: async () => true,
  orderPaymentProvider: async () => 'ab'.repeat(32),
  orderSetRequireReceipt: async (enabled) => {
    calls.push({ command: 'set-require-receipt', enabled });
    return enabled;
  },
  orderSetPaymentProvider: async (providerPubKeyHex) => {
    calls.push({ command: 'set-payment-provider', providerPubKeyHex });
    return providerPubKeyHex;
  },
  orderAutoReplySet: async (label, text) => {
    calls.push({ command: 'auto-reply-set', label, text });
    return [{ label, text }];
  },
  orderAutoReplies: async () => [{ label: null, text: 'Спасибо' }],
  orderReceipt: async (orderId) => ({
    order_id: orderId, provider_ref: 'r1', amount_kopecks: 14900,
  }),
  orderRefundReceipt: async (orderId) => ({ order_id: orderId, provider_ref: 'rf1' }),
  orderList: async (status, label) => {
    calls.push({ command: 'order-list', status, label });
    return [];
  },
  orderGrantChannelAccess: async (orderId, now) => {
    calls.push({ command: 'grant-channel-order', orderId, now });
    return {
      v: 1,
      delivery: 'manual',
      address: '',
      bundle: {
        v: 1,
        channel_id: 'paid-news',
        title: 'Платные',
        token: { v: 1, kind: 'channel', subject: 'peer:fp', key_id: 'k1', period_start: 1000, period_end: 2000, payment_id: 'order-1', sig: 'sig' },
        wrapped: { audience_id: 'paid:paid-news', epoch: 1, from_x25519: 'aa', wire: 'bb', header: {} },
        posts: [],
      },
    };
  },
  importPaidBundle: async (req) => {
    calls.push({ command: 'import-paid', ...req });    return {
      v: 7,
      id: req.bundle.channel_id,
      title: 'Платные',
      creator: 'aa:bb',
      expires_at: 2000,
      posts: [{ id: 'paidpost1', ts: 1000 }],
      latest_ts: 1000,
    };
  },
  paidInbox: async (now) => {
    paidInboxNow = now;
    return [{
      v: 7, id: 'paid-news', title: 'Платные', creator: 'aa:bb', expires_at: 2000,
      status: 'active', posts: [{ id: 'paidpost1', ts: 1000 }], latest_ts: 1000,
    }];
  },
  openPaidInboxPost: async (req) => {
    calls.push({ command: 'open-paid-post', ...req });
    return {
      v: 7, id: req.post_id, channel_id: req.channel_id, epoch: 1, key_id: 'k1', ts: 1000, body: 'Платный текст',
    };
  },
};

const api = createAppState({ bridge, locale: 'ru', theme: 'dark', clock: () => 1000 });
const s = api.state;

check(s.tab === 'feed', 'default tab');
check(s.locale === 'ru', 'default locale');
check(s.theme === 'dark', 'default theme');

await api.init();
check(s.apiVersion === 7, 'api version comes from Rust');
check(s.link.linked === false, 'link status loaded');
check(s.identity.fp === 'aa:bb', 'identity loaded');
check(s.feed.length === 1, 'feed loaded');
check(s.publicChannels.length === 1 && s.publicChannels[0].id === 'news', 'public channels loaded');
check(s.contacts.length === 2, 'contacts loaded');
check(s.roleOptions.length === 2 && s.roleOptions[0].value === 'friend', 'role presets loaded from Rust');
check(s.audiences[0].id === 'sphere_close', 'audiences loaded');
check(s.audienceMembers.sphere_close.members.length === 1, 'sphere members loaded on init');
check(s.myProfile.profile.display_name === 'Ann', 'own profile loaded');
check(s.caps.kind === 'Local', 'caps loaded');
check(s.sync?.pending === 2 && s.sync.has_transport === false, 'sync status loaded');
check(s.lastSyncAt === 1000, 'last sync time from injected clock');

receivedProfile = {
  profile: { display_name: 'Peer', bio: '', avatar: { blob_id: 'remote', profile_id: 'peer-profile-id' }, links: [] },
  sig: 'signed',
};
const received = await api.receiveInbox();
check(inboxCalls === 1 && received.accepted === 1, 'explicit IMAP cycle');
check(s.receiveReport.accepted === 1, 'receive report comes from Rust');
check(
  peerCardCalls === 1 && s.peerCards.length === 1
    && s.peerCards[0].card.catalog[0].sku === 'coffee-1',
  'receive inbox refreshes signed seller catalogs from Rust',
);
check(s.contactProfiles['peer:fp'].profile.display_name === 'Peer', 'received profile shown by fingerprint');
check(s.contactProfiles['aa:bb'].profile.display_name === 'Ann', 'own profile is not replaced by peer');
check(avatarCalls.join(',') === 'peer-profile-id', 'avatar lookup uses Rust profile id, not blob id');
check(s.contactAvatars['peer:fp'] === 'data:image/png;base64,REMOTE', 'received avatar rendered from Rust bytes');
receivedProfile = { profile: { display_name: 'Peer', bio: '', avatar: null, links: [] }, sig: 'signed' };
await api.loadContactProfile('peer:fp');
check(!s.contactAvatars['peer:fp'], 'removing remote avatar clears stale preview');

check(api.openTab('profile') && s.tab === 'profile', 'tab switch');
check(!api.openTab('billing') && s.tab === 'profile', 'unknown tab rejected');

api.setDraft('unfinished post');
check(s.draft === 'unfinished post', 'composer draft survives tab switches');
api.setDraft(null);
check(s.draft === '', 'empty draft is normalized');

check(api.setLocale('en') && s.locale === 'en', 'locale switch');
check(!api.setLocale('xx') && s.locale === 'en', 'unknown locale rejected');
check(api.setTheme('light') && s.theme === 'light', 'theme switch');
check(!api.setTheme('neon') && s.theme === 'light', 'unknown theme rejected');
check(api.themeVars()['--bg-primary'] === '#ffffff', 'theme vars from theme registry');
check(api.t('nav_feed') === 'Feed', 'translate uses active locale');
check((await api.mediaKind('image/png')) === 'Image', 'media kind comes from Rust');

const content = await api.openFile('blob-1');
check(content.kind === 'Image', 'opened file comes from Rust');
check(s.preview.blob_id === 'blob-1', 'preview is set');
check(s.previewUrl === 'data:image/png;base64,AAA', 'image preview url for display only');
api.closePreview();
check(s.preview === null && s.previewUrl === null, 'preview closed');

bridge.libraryOpen = async (blobId) => ({
  v: 7, blob_id: blobId, mime: 'application/pdf', kind: 'Document', size: 9, data_base64: 'AAA',
});
const doc = await api.openFile('blob-2');
check(doc.kind === 'Document' && s.previewUrl === null, 'documents have no inline preview');
await api.forgetFile('blob-2');
check(s.preview === null && s.previewUrl === null, 'forgetting open file closes preview');

s.library = [
  { blob_id: 'blob-3', kind: 'Video', mime: 'video/mp4' },
  { blob_id: 'blob-4', kind: 'Audio', mime: 'audio/ogg' },
];
const beforeStream = openCalls.length;
const video = await api.openFile('blob-3');
check(video.kind === 'Video', 'video kind comes from the catalog');
check(s.previewUrl === 'sfera-media://localhost/blob-3', 'video streams from Rust URL');
api.closePreview();
const audio = await api.openFile('blob-4');
check(s.previewUrl === 'sfera-media://localhost/blob-4', 'audio streams from Rust URL');
check(streamCalls.join(',') === 'blob-3,blob-4', 'stream command used for media');
check(openCalls.length === beforeStream, 'audio/video are not read as whole base64');
api.closePreview();

s.library = [{ blob_id: 'b1', thumb_blob_id: 't1' }];
s.feed = [{ id: 'p1', post: { post: { media: [{ blob_id: 'b2', thumb_blob_id: 't2' }] } } }];
await api.loadThumbs();
check(s.thumbs.b1 === 'data:image/jpeg;base64,AAA', 'library thumbnail loaded');
check(s.thumbs.b2 === 'data:image/jpeg;base64,AAA', 'feed media thumbnail loaded');

const change = await api.setAudienceMembers({ id: 'sphere_close', members: ['aa:bb', 'cc:dd'] });
check(change.changed === true, 'membership change passed through');
check(s.audienceMembers.sphere_close.members.length === 2, 'members reloaded after save');

await api.setContactRole('aa:bb', 'restricted');
check(roleRequest.v === 7 && roleRequest.fp === 'aa:bb' && roleRequest.role === 'restricted', 'role change carries wire version from Rust');
check(s.contacts[0].role === 'restricted', 'contacts reloaded after role change');
let roleThrew = false;
try { await api.setContactRole('', 'friend'); } catch { roleThrew = true; }
check(roleThrew, 'missing fp rejected before Rust');

const saved = await api.saveProfile({
  displayName: 'Ann2', bio: 'hi', links: [{ label: 'site', url: 'https://x' }],
});
check(saved.outcome === 'inserted', 'profile save outcome');
check(s.myProfile.profile.display_name === 'Ann2', 'profile reloaded after save');
let nameThrew = false;
try { await api.saveProfile({ displayName: '   ' }); } catch { nameThrew = true; }
check(nameThrew, 'empty display name rejected before Rust');

// FileReader — граница браузера; в тесте только отдаём готовый data URL.
globalThis.FileReader = class {
  readAsDataURL(file) {
    this.result = `data:${file.type};base64,AAAA`;
    queueMicrotask(() => this.onload?.());
  }
};
await api.uploadAvatar({ type: 'image/png' });
check(s.uploads.length === 0, 'avatar does not enter post attachments');
check(s.avatarDraft?.blob_id === 'av1', 'avatar draft points at uploaded blob');
await api.saveProfile({ displayName: 'Ann3' });
check(s.myProfile.profile.avatar?.blob_id === 'av1', 'avatar saved with profile');
api.clearAvatar();
check(s.avatarDraft === null, 'avatar can be removed before save');
let avatarThrew = false;
try { await api.uploadAvatar({ type: 'text/plain' }); } catch { avatarThrew = true; }
check(avatarThrew, 'non-image avatar rejected before upload');

s.avatarDraft = { blob_id: 'b9', mime: 'image/png', size: 1 };
await api.forgetFile('b9');
check(s.avatarDraft === null, 'forgetting the avatar blob clears the draft');

let threw = false;
try { await api.publish({ body: '   ', audience }); } catch { threw = true; }
check(threw, 'empty post rejected');
threw = false;
try { await api.publish({ body: 'hello' }); } catch { threw = true; }
check(threw, 'missing audience rejected');

const post = await api.publish({ body: 'hello', audience });
check(post.id === 'p2', 'publish result passed through');
check(calls.length === 1, 'one publish call');
check(calls[0].v === 7, 'wire version from Rust, not hardcoded');
check(calls[0].ts === 1000 && calls[0].now === 1000, 'time comes from injected clock');
check(calls[0].body === 'hello', 'body passed through');
check(calls[0].audience === audience, 'audience passed through unchanged');
check(calls[0].media.length === 0, 'empty media by default');
check(s.discussions.p1.reactions[0].emoji === '❤️', 'discussion summary loaded from Rust');

await api.commentOnPost('p1', 'Ответ');
check(calls.at(-1).command === 'comment' && !('comment_id' in calls.at(-1)), 'comment id is assigned in Rust, not UI');
await api.reactToPost('p1', '❤️');
check(calls.at(-1).command === 'reaction' && !('version' in calls.at(-1)), 'reaction version is assigned in Rust, not UI');

const channelView = await api.loadPublicChannel('news');
check(channelView.posts[0].body === 'публичный пост', 'public channel view comes from Rust');
check(s.publicChannelViews.news.channel.id === 'news', 'public channel view stored by id');

const createdChannel = await api.createPublicChannel('tech', 'Техно', 'Описание');
check(createdChannel.id === 'tech', 'created public channel passed through');
check(calls.at(-1).command === 'create-channel' && calls.at(-1).v === 7, 'channel creation uses Rust version');
check(calls.at(-1).now === 1000, 'channel creation time from clock');

const publicPost = await api.publishPublicPost('news', 'второй пост');
check(publicPost.id === 'pub2', 'public post id from Rust');
check(calls.filter((c) => c.command === 'publish-public').length === 1, 'one public publish call');
const publishCall = calls.find((c) => c.command === 'publish-public');
check(publishCall.channel_id === 'news' && publishCall.body === 'второй пост', 'public publish payload passed through');
check(publishCall.v === 7 && publishCall.ts === 1000 && publishCall.now === 1000, 'public publish version and clock');
check(s.publicChannelViews.news.posts.length === 1, 'channel view refreshed after publish');

const syncReport = await api.syncPublicChannel('news', 'http://127.0.0.1:8095', 'test-token');
check(syncReport.inserted === 1 && syncReport.posts === 2, 'relay report comes from Rust');
check(s.publicSyncReports.news.channel === 'news', 'relay report stored by channel');
const syncCall = calls.find((c) => c.command === 'sync-public');
check(syncCall.v === 7 && syncCall.channel_id === 'news', 'sync uses Rust version and channel id');
check(syncCall.base_url === 'http://127.0.0.1:8095' && syncCall.upload_token === 'test-token', 'relay config passed through');

const updated = await api.updatePublicChannel('news', 'Обновлённые новости', 'Новое описание');
check(updated.title === 'Обновлённые новости', 'channel profile returned by Rust');
check(s.publicChannels[0].title === updated.title, 'channel list refreshed after profile update');
check(s.publicChannelViews.news.channel.description === 'Новое описание', 'open channel refreshed after profile update');
const updateCall = calls.find((c) => c.command === 'update-public');
check(updateCall.v === 7 && updateCall.id === 'news', 'profile update uses current version and id');

const catalog = await api.setCreatorCatalog('news', [
  { plan: 'monthly', title: 'Месяц', months: 1, amount: '299', currency: 'RUB' },
]);
check(catalog.sig === 'catsig', 'signed price list returned by Rust');
check(s.publicChannelViews.news.catalog.sig === 'catsig', 'verified catalog stored in open channel view');
const catalogCall = calls.find((c) => c.command === 'set-catalog');
check(catalogCall.v === 7 && catalogCall.channel_id === 'news', 'catalog signed for the current channel');
check(catalogCall.plans[0].amount === '299', 'price leaves JS as the author typed it');
await api.clearCreatorCatalog('news');
check(s.publicChannelViews.news.catalog === null, 'catalog removal clears the open channel view');
check(calls.find((c) => c.command === 'clear-catalog').channel_id === 'news', 'catalog removal addressed to the channel');

check(s.paidChannels.length === 1 && s.paidChannels[0].id === 'paid-news', 'paid channels loaded');
check(s.paidInbox.length === 1 && s.paidInbox[0].posts[0].id === 'paidpost1', 'paid inbox loaded');
check(
  paidInboxNow === 1000,
  'paid inbox asks Rust for status with the current clock',
);

const paidView = await api.loadPaidChannel('paid-news');
check(paidView.members.length === 1, 'paid channel view comes from Rust');
await api.addPaidSubscriber('paid-news', 'peer:fp');
check(
  calls.at(-1).command === 'add-paid-subscriber' && calls.at(-1).v === 7
    && calls.at(-1).channel_id === 'paid-news' && calls.at(-1).fp === 'peer:fp',
  'subscriber added with Rust version and channel id',
);
await api.removePaidSubscriber('paid-news', 'peer:fp');
check(calls.at(-1).command === 'remove-paid-subscriber' && calls.at(-1).fp === 'peer:fp', 'subscriber removed by fingerprint');

const paidPost = await api.publishPaidPost('paid-news', 'Только для подписчиков');
check(paidPost.id === 'paidpost1', 'paid post id from Rust');
check(s.paidOwnPosts['paid-news'][0].body === 'Платный текст', 'own paid posts reloaded after publish');
const paidPublish = calls.find((c) => c.command === 'publish-paid');
check(
  paidPublish.v === 7 && paidPublish.channel_id === 'paid-news'
    && paidPublish.body === 'Только для подписчиков'
    && paidPublish.ts === 1000 && paidPublish.now === 1000,
  'paid publish carries body and clock, encryption stays in Rust',
);

const granted = await api.grantPaidAccess('paid-news', 'peer:fp', 'monthly', 1);
const bundle = granted.bundle;
check(
  bundle.token.subject === 'peer:fp' && s.paidBundles['paid-news'].token.subject === 'peer:fp',
  'granted bundle stored for hand-off',
);
check(
  granted.delivery === 'queued' && granted.address === 'peer@example.org',
  'grant reports automatic delivery without hiding the bundle',
);
const grantCall = calls.find((c) => c.command === 'grant-paid');
check(
  grantCall.v === 7 && grantCall.channel_id === 'paid-news'
    && grantCall.subject === 'peer:fp' && grantCall.months === 1 && grantCall.now === 1000,
  'grant uses current version, subscriber and clock',
);

// Покупка по заказу: список оплаченных заказов считает ядро, JS не разбирает
// SKU и не решает, оплачен ли заказ.
const offers = await api.loadChannelPurchaseOrders('paid-news');
check(
  offers.length === 1 && offers[0].order_id === 'order-1'
    && s.channelOrders['paid-news'][0].order_id === 'order-1',
  'channel purchase orders come from Rust',
);
check(
  calls.find((c) => c.command === 'channel-purchase-orders').channelId === 'paid-news',
  'channel orders asked for the open channel',
);
const byOrder = await api.grantChannelAccessForOrder('order-1', 1100);
check(byOrder.delivery === 'manual', 'grant by order returned by Rust');
const byOrderCall = calls.find((c) => c.command === 'grant-channel-order');
check(
  byOrderCall.orderId === 'order-1' && byOrderCall.now === 1100,
  'grant by order passes the chosen order and clock',
);
check(calls.at(-1).command === 'order-list', 'orders refreshed after granting by order');

// Экран заказов: доступные шаги приходят из Rust, JS передаёт только данные
// формы (метки, сумму, документ) и время.
const settings = await api.loadOrderSettings();
check(settings.requireReceipt === true && s.requireReceipt === true, 'require-receipt setting loaded from Rust');
check(
  settings.paymentProvider === 'ab'.repeat(32) && s.paymentProvider === 'ab'.repeat(32),
  'trusted provider key loaded from Rust',
);
const orderHistory = await api.loadOrderHistory('order-1');
check(orderHistory[0].status === 'Requested', 'order history comes from Rust');
const createdOrder = await api.createOrder(
  [{ sku: 'coffee-1', quantity: 2 }], { start: 2000, end: 3600 }, 'без сахара', 1300, 'peer:fp',
);
const createCall = calls.find((c) => c.command === 'order-create');
check(
  createCall.v === 7 && createCall.to === 'peer:fp',
  'order creation carries the addressee, not a local draft',
);
check(
  createCall.items[0].sku === 'coffee-1' && createCall.items[0].quantity === 2,
  'order items passed through',
);
check(createCall.note === 'без сахара' && createCall.ts === 1300, 'order note and clock passed through');
check(
  createCall.slot?.start === 2000 && createCall.slot?.end === 3600,
  'booking interval passed through',
);
check(createdOrder.order_id === 'order-new', 'created order returned by Rust');
await api.acceptOrder('order-1', 1200, ['vip'], 'Спасибо');
let orderCall = calls.find((c) => c.command === 'order-accept');
check(
  orderCall.ts === 1200 && orderCall.labels.join(',') === 'vip' && orderCall.autoReply === 'Спасибо',
  'accept passes labels and auto-reply',
);
await api.invoiceOrder('order-1', 1201, 14900, [{ sku: 'channel:paid-news:1', quantity: 1 }]);
orderCall = calls.find((c) => c.command === 'order-invoice');
check(
  orderCall.amountKopecks === 14900 && orderCall.items[0].sku === 'channel:paid-news:1',
  'invoice passes amount and items',
);
await api.payOrder('order-1', 1202, 14900);
check(calls.find((c) => c.command === 'order-pay').amountKopecks === 14900, 'payment amount passed through');
await api.attachPaymentProof('order-1', '{"r":1}', 'ab'.repeat(32), 1203);
orderCall = calls.find((c) => c.command === 'order-attach-receipt');
check(
  orderCall.receiptJson === '{"r":1}' && orderCall.providerPubKeyHex === 'ab'.repeat(32),
  'receipt json and provider key passed through',
);
await api.deliverOrder('order-1', 1204);
check(calls.find((c) => c.command === 'order-deliver').ts === 1204, 'delivery carries the clock');
await api.fulfillOrder('order-1', 1205);
check(calls.find((c) => c.command === 'order-fulfill').ts === 1205, 'fulfilment carries the clock');
await api.refundOrder('order-1', '{"rf":1}', 'ab'.repeat(32), 1206);
check(calls.find((c) => c.command === 'order-refund').refundJson === '{"rf":1}', 'refund document passed through');
await api.cancelOrder('order-1', 1207, 'no stock');
check(calls.find((c) => c.command === 'order-cancel').note === 'no stock', 'cancel note passed through');
check((await api.setRequireReceipt(false)) === false && s.requireReceipt === false, 'require-receipt toggle comes from Rust');
await api.setPaymentProvider('cd'.repeat(32));
check(
  calls.find((c) => c.command === 'set-payment-provider').providerPubKeyHex === 'cd'.repeat(32),
  'provider key passed through',
);
const rules = await api.setAutoReply('vip', 'Спасибо');
check(rules[0].text === 'Спасибо', 'auto-reply template returned by Rust');
const receipt = await api.loadReceipt('order-1');
check(
  receipt.amount_kopecks === 14900 && s.receipts['order-1'].provider_ref === 'r1',
  'receipt stored by order',
);

const importedPaid = await api.importPaidBundle(bundle);check(importedPaid.posts[0].id === 'paidpost1', 'imported bundle summarized by Rust');
check(calls.find((c) => c.command === 'import-paid').bundle === bundle, 'bundle passed to Rust unchanged');
const openedPaid = await api.openPaidInboxPost('paid-news', 'paidpost1');
check(openedPaid.body === 'Платный текст', 'paid post body decrypted by Rust');
check(s.paidInboxPosts['paid-news/paidpost1'].body === 'Платный текст', 'opened paid post stored by channel and post');

const publicAttachment = await api.uploadPublicMedia('encrypted-local-id', 'http://127.0.0.1:8095', 'test-token');
check(publicAttachment.blob_id.length === 64, 'public file id is content-addressed');
const publicUpload = calls.find((c) => c.command === 'upload-public-media');
check(publicUpload.blob_id === 'encrypted-local-id' && publicUpload.upload_token === 'test-token', 'only library id and relay credentials leave JS');
const withMedia = await api.publishPublicPost('news', 'с изображением', [publicAttachment]);
check(withMedia.id === 'pub2', 'public post with media created');
check(calls.filter((c) => c.command === 'publish-public').at(-1).media[0].blob_id === publicAttachment.blob_id, 'public media is attached to post');

await api.submitPublicComment('news', channelView.posts[0], 'Комментарий читателя', 'http://127.0.0.1:8095');
check(s.publicComments['news/post-1'].length === 1, 'public comments refreshed after submission');
const commentCall = calls.find((c) => c.command === 'submit-public-comment');
check(commentCall.v === 7 && commentCall.channel_id === 'news' && commentCall.post.sig === 'pubsig', 'comment carries the signed post, not the display DTO');
check(calls.some((c) => c.command === 'public-comments' && c.baseUrl === 'http://127.0.0.1:8095'), 'comments are read from public relay');

// Лицензия: запрос подписывается устройством, грант сохраняется в состоянии.
const licReq = await api.requestLicense('02'.repeat(32), 'fp-1', 1000, 'n-1', null);
check(licReq.account_pub.length === 64 && licReq.fp === 'fp-1', 'license request carries device fingerprint');
const licCall = calls.find((c) => c.command === 'license-request');
check(licCall.device_seed === '02'.repeat(32) && licCall.device_fp === 'fp-1', 'license request passes device material');
const licGrant = await api.grantLicense(200, '{}');
check(licGrant.plan === 'pro' && s.license.plan === 'pro' && s.licenseActive === true, 'license grant stored and active');
check(calls.some((c) => c.command === 'license-grant' && c.status === 200), 'license grant called with relay status');
const licCurrent = await api.loadLicense();
check(licCurrent.token === 't1', 'current license loaded from Rust');
const fetched = await api.fetchLicense('http://127.0.0.1:8095', 1000, 'n-1');
check(fetched.plan === 'pro' && s.license.plan === 'pro' && s.licenseActive === true, 'fetch license stores grant and refreshes active');
const fetchCall = calls.find((c) => c.command === 'fetch-license');
check(fetchCall.base_url === 'http://127.0.0.1:8095' && fetchCall.nonce, 'fetch license passes relay url and nonce');

// Коммерческая карточка: создание, верификация домена, экспорт витрины.
const card = await api.setBusinessCard('cafe', [], { phone: '+7-999' }, [], [], 'cafe.example.org', 1000);
check(card.card.category === 'cafe' && card.card.domain === 'cafe.example.org', 'business card created with category and domain');
const setCall = calls.find((c) => c.command === 'set-business-card');
check(setCall.v === 7 && setCall.category === 'cafe' && setCall.domain === 'cafe.example.org', 'set business card passes form to Rust');
const txt = await api.businessExpectedTxt();
check(txt === 'v=sf1; fp=aa', 'expected txt record from Rust');
const verified = await api.verifyBusinessDomain('v=sf1; fp=aa');
check(verified === true && s.businessDomainVerified === true, 'domain verified flag stored');
const storefront = await api.exportStorefront(2000);
check(storefront.includes('exported_at'), 'storefront exported as JSON');
check(calls.some((c) => c.command === 'storefront' && c.exportedAt === 2000), 'storefront called with export timestamp');

// Транспорт подписанной карточки: отчёт о доставке и книга каталогов
// приходят из Rust, JS не решает, «дошло» ли письмо.
const cardReport = await api.deliverBusinessCard('peer:fp', 1000);
check(cardReport.kind === 'business_card' && cardReport.sealed === 1, 'card delivery report comes from Rust');
check(
  cardDeliveryCalls.length === 1 && cardDeliveryCalls[0].peer === 'peer:fp'
    && cardDeliveryCalls[0].ts === 1000,
  'card delivery passes peer and clock unchanged',
);
const peerCards = await api.loadPeerBusinessCards();
check(
  peerCards.length === 1 && s.peerCards[0].card.author.fp === 'peer:fp',
  'signed seller catalogs loaded from Rust into state',
);

failFeed = true;
const loaded = await api.loadFeed();
check(loaded === null && s.error === 'feed down', 'bridge error is surfaced, not hidden');

// Каждый api.* из Vue-компонентов и UI-модулей обязан быть у api: иначе экран
// падает TypeError в рантайме, а смоуки контроллеров с моками этого не видят.
const uiDir = new URL('../../src/ui/', import.meta.url);
const scan = [
  ...readdirSync(uiDir).filter((f) => f.endsWith('.js')).map((f) => new URL('../../src/ui/' + f, import.meta.url)),
];
function walk(dirUrl, out) {
  for (const e of readdirSync(dirUrl, { withFileTypes: true })) {
    const u = new URL(dirUrl.href + (dirUrl.href.endsWith('/') ? '' : '/') + e.name);
    if (e.isDirectory()) walk(u, out);
    else if (e.name.endsWith('.vue')) out.push(u);
  }
  return out;
}
const files = [...scan, ...walk(new URL('../../src/', import.meta.url), [])];
const missingApi = new Set();
for (const f of files) {
  const text = readFileSync(f, 'utf8');
  for (const m of text.matchAll(/\bapi\.([A-Za-z0-9_]+)/g)) {
    const name = m[1];
    if (name === 't' || name === 'state' || name === 'js') continue;
    if (!(name in api)) missingApi.add(name + ' (' + String(f).split('/src/')[1] + ')');
  }
}
check(missingApi.size === 0, 'все api.* из UI есть у api: ' + [...missingApi].join(', '));

console.log('OK: Sfera UI state — вызовы Rust, версия и адресат не изобретаются в JS');
