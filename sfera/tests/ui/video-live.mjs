#!/usr/bin/env node
// Гейт раздела эфиров Sfera: контроллер (только вызовы api), MSE-плеер
// (SourceBuffer по sfera-live://) и разбор ответов Rust — без GUI.
import { createVideoLiveSectionController } from '../../src/ui/video-live-section.js';
import { createLivePlayer, livePartUrl, LIVE_SCHEME } from '../../src/ui/video-live-player.js';

function fail(msg) { console.error('FAIL: ' + msg); process.exit(1); }
function check(cond, msg) { if (!cond) fail(msg); }

// ── 1. Контроллер: start / grant / join / watch / block ──────────────────
const calls = [];
const api = {
  t: (key) => key,
  videoLiveState: async () => {
    calls.push('state');
    return [{ live_id: 'a'.repeat(64), title: 'Мой эфир', state: 'live', dvr_seconds: 120 }];
  },
  videoLiveList: async () => {
    calls.push('list');
    return [{ live_id: 'b'.repeat(64), title: 'Чужой эфир', owner_fp: 'aa:bb', has_init: true }];
  },
  videoLiveStart: async (req) => {
    calls.push('start:' + req.visibility);
    return { v: 1, live_id: 'a'.repeat(64), title: req.title, state: 'live' };
  },
  videoLiveStop: async (req) => {
    calls.push('stop:' + req.live_id);
    return { v: 1, live_id: req.live_id, state: 'ended', ended_at_ms: req.now };
  },
  videoLiveGrant: async (req) => {
    calls.push('grant:' + req.subject_kind);
    if (req.subject_kind === 'password' && !req.password) throw new Error('password is required');
    return { v: 1, live_id: req.live_id, grant: { grant: {}, sig: 's' }, url: 'sfera://live/x#s', link_secret_hex: 's' };
  },
  videoLiveJoin: async (req) => {
    calls.push('join:' + (req.password ? 'pw' : req.link_secret_hex ? 'link' : 'open'));
    return { v: 1, live_id: 'b'.repeat(64), title: 'Чужой эфир', state: 'joined' };
  },
  videoLiveWatch: async (req) => {
    calls.push('watch:' + req.live_id);
    return {
      v: 1,
      live_id: req.live_id,
      segments: [{ seq: 0, size: 10, uploaded_at_ms: 1 }, { seq: 1, size: 12, uploaded_at_ms: 2 }],
      latest_seq: 1,
      ttl_ms: 120000,
    };
  },
  videoLiveBlock: async (req) => {
    calls.push('block:' + req.live_id + ':' + req.blocked);
    return { v: 1, live_id: req.live_id, blocked: req.blocked };
  },
  videoLiveManifest: async (liveId) => {
    calls.push('manifest:' + liveId);
    return { manifest: { live_id: liveId, title: 'Манифест' }, sig: 'm' };
  },
  videoLivePublish: async (req) => {
    calls.push('publish:' + req.source + ':' + req.live_id);
    return { v: 1, live_id: req.live_id, source: req.source, segment_ms: 2000 };
  },
  videoLivePublishToVod: async (req) => {
    calls.push('vod:' + req.live_id);
    return { v: 1, live_id: req.live_id, video_id: 'vid1', title: 'Запись', duration_ms: 6000 };
  },
  videoLiveReports: async () => {
    calls.push('reports');
    return [];
  },
  videoLiveReport: async (req) => {
    calls.push('report:' + req.reason + ':' + req.live_id);
    return { v: 1, live_id: req.live_id, reason: req.reason, detail: req.detail, sig: 'sig1' };
  },
  videoLiveReportImport: async (json) => {
    calls.push('report-import:' + json.length);
    return [{ sig: 'sig1', live_id: 'a'.repeat(64), reason: 'spam', detail: 'd' }];
  },
  videoLiveReportModerate: async (sig, action) => {
    calls.push('moderate:' + action + ':' + sig);
    return { v: 1, reports: [] };
  },
  videoLiveBridgeStatus: async () => {
    calls.push('bridge-status');
    return null;
  },
  videoLiveBridgeStart: async (req) => {
    calls.push('bridge-start:' + req.token.length);
    return { v: 1, url: 'http://127.0.0.1:7391', sharing: true };
  },
  videoLiveBridgeStop: async () => {
    calls.push('bridge-stop');
    return true;
  },
  videoLivePeerList: async () => {
    calls.push('peer-list');
    return [];
  },
  videoLivePeerAdd: async (req) => {
    calls.push('peer-add:' + req.url);
    return [{ v: 1, url: req.url }];
  },
  videoLivePeerRemove: async (url) => {
    calls.push('peer-remove:' + url);
    return [];
  },
  videoLiveGrantAudience: async (req) => {
    calls.push('audience:' + req.live_id);
    return {
      v: 1,
      live_id: req.live_id,
      issued: [{ fingerprint: 'aa:bb', grant_id: 'g1' }],
      skipped: [{ fingerprint: 'cc:dd', reason: 'no_keys' }],
    };
  },
  videoLiveGrantAddressed: async (req) => {
    calls.push('addressed:' + req.subject_kind + ':' + req.recipient_fp);
    return { v: 1, live_id: req.live_id, grant: { grant: { subject: req.recipient_fp }, sig: 'g' } };
  },
};

const ctrl = createVideoLiveSectionController({ api });
await ctrl.loadAll();
check(calls.includes('state') && calls.includes('list'), 'loadAll вызывает state и list');
check(ctrl.lives.value.length === 1 && ctrl.inbox.value.length === 1, 'списки из Rust');
check(ctrl.summary.value.active === 1, 'сводка активных эфиров');
check(ctrl.visibilityKey('password') === 'video_live_visibility_password', 'ключ локали видимости');
check(ctrl.stateKey('ended') === 'video_live_state_ended', 'ключ локали состояния');

ctrl.title.value = 'Новый эфир';
ctrl.visibility.value = 'selected';
ctrl.selectedFps.value = 'aa:bb, cc:dd';
const started = await ctrl.startLive();
check(started?.live_id === 'a'.repeat(64), 'startLive возвращает DTO Rust');
check(calls.includes('start:selected'), 'startLive передаёт видимость');
check(ctrl.title.value === '', 'форма очищается после старта');

await ctrl.stopLive('a'.repeat(64));
check(calls.includes('stop:' + 'a'.repeat(64)), 'stopLive вызывает videoLiveStop');

ctrl.grantKind.value = 'link';
const grant = await ctrl.issueGrant('a'.repeat(64));
check(calls.includes('grant:link'), 'issueGrant передаёт kind');
check(grant?.url === 'sfera://live/x#s' && ctrl.grantUrl.value === grant.url, 'ссылка гранта показана');
check(ctrl.grantStatus.value === 'video_live_grant_ready', 'статус гранта');

ctrl.grantKind.value = 'password';
ctrl.grantPassword.value = '';
const badGrant = await ctrl.issueGrant('a'.repeat(64));
check(badGrant === null, 'пустой пароль не выдаёт password-грант');

ctrl.manifestJson.value = JSON.stringify({ manifest: { live_id: 'b'.repeat(64) }, sig: 'm' });
ctrl.grantJson.value = JSON.stringify({ grant: { live_id: 'b'.repeat(64) }, sig: 'g' });
ctrl.joinPassword.value = 'secret';
const joined = await ctrl.joinLive();
check(calls.includes('join:pw'), 'joinLive передаёт пароль');
check(joined?.state === 'joined', 'join DTO из Rust');
ctrl.joinPassword.value = '';
ctrl.joinLinkSecret.value = 'link-secret';
await ctrl.joinLive();
check(calls.includes('join:link'), 'joinLive передаёт секрет ссылки');

const info = await ctrl.watch('b'.repeat(64));
check(calls.includes('watch:' + 'b'.repeat(64)), 'watch вызывает videoLiveWatch');
check(ctrl.segments.value.length === 2 && ctrl.latestSeq.value === 1, 'сегменты из Rust');
check(ctrl.ttlMs.value === 120000, 'TTL из Rust');

await ctrl.blockLive('b'.repeat(64), true);
check(calls.includes('block:' + 'b'.repeat(64) + ':true'), 'blockLive вызывает videoLiveBlock');
check(ctrl.busy.value === false, 'busy сбрасывается');

// вещание: тестовый сигнал и файл — параметры едут в Rust одним запросом
ctrl.publishSource.value = 'test';
ctrl.publishDurationSec.value = 15;
const pub = await ctrl.publishLive('a'.repeat(64));
check(calls.includes('publish:test:' + 'a'.repeat(64)), 'publishLive вызывает videoLivePublish');
check(pub?.segment_ms === 2000 && ctrl.publishStatus.value === 'video_live_published', 'статус вещания');
const vod = await ctrl.publishToVod('a'.repeat(64));
check(calls.includes('vod:' + 'a'.repeat(64)), 'publishToVod вызывает videoLivePublishToVod');
check(vod?.video_id === 'vid1' && ctrl.vodStatus.value.includes('video_live_vod_done'), 'статус публикации в VOD');
ctrl.reportDetail.value = 'спам';
const rep = await ctrl.reportLive('a'.repeat(64));
check(calls.includes('report:spam:' + 'a'.repeat(64)), 'reportLive вызывает videoLiveReport');
check(rep?.sig === 'sig1' && ctrl.reportJson.value.includes('sig1'), 'JSON жалобы сохранён');
check(ctrl.reportStatus.value === 'video_live_report_done', 'статус жалобы');
ctrl.reportImportJson.value = '{"sig":"sig1"}';
const imported = await ctrl.importReport();
check(calls.some((c) => c.startsWith('report-import:')), 'importReport вызывает videoLiveReportImport');
check(imported.length === 1 && ctrl.reports.value.length === 1, 'жалоба в очереди владельца');
check(ctrl.moderationStatus.value === 'video_live_report_import_done', 'статус импорта');
const moderated = await ctrl.moderateReport('sig1');
check(calls.includes('moderate:dismiss:sig1'), 'moderateReport отклоняет жалобу');
check(moderated?.reports?.length === 0 && ctrl.reports.value.length === 0, 'очередь очищена');
check(ctrl.moderationStatus.value === 'video_live_report_dismissed', 'статус модерации');
ctrl.bridgeToken.value = 'bridge-secret-0123456789';
const bridge = await ctrl.startBridge();
check(calls.some((c) => c.startsWith('bridge-start:')), 'startBridge вызывает videoLiveBridgeStart');
check(bridge?.url === 'http://127.0.0.1:7391' && ctrl.bridgeUrl.value === bridge.url, 'URL моста сохранён');
check(ctrl.bridgeStatus.value === 'video_live_bridge_started', 'статус моста');
await ctrl.stopBridge();
check(calls.includes('bridge-stop') && ctrl.bridgeUrl.value === '', 'stopBridge очищает URL');
check(ctrl.bridgeStatus.value === 'video_live_bridge_stopped', 'статус остановки моста');
ctrl.peerUrl.value = 'http://192.168.1.10:7391';
ctrl.peerToken.value = 'bridge-peer-secret-0123456789';
const peerList = await ctrl.addPeer();
check(calls.includes('peer-add:http://192.168.1.10:7391'), 'addPeer вызывает videoLivePeerAdd');
check(peerList.length === 1 && ctrl.peers.value.length === 1, 'пир в списке');
check(ctrl.peerToken.value === '' && ctrl.peerStatus.value === 'video_live_peer_added', 'секрет пира очищен из формы');
await ctrl.removePeer('http://192.168.1.10:7391');
check(calls.includes('peer-remove:http://192.168.1.10:7391') && ctrl.peers.value.length === 0, 'removePeer убирает пира');
check(ctrl.peerStatus.value === 'video_live_peer_removed', 'статус удаления пира');
ctrl.publishSource.value = 'file';
ctrl.publishPath.value = '/tmp/live.mp4';
await ctrl.publishLive('a'.repeat(64));
check(calls.includes('publish:file:' + 'a'.repeat(64)), 'file-источник передаётся в Rust');

// PQ-гранты: аудитория и адресный (fingerprint/entitlement)
const aud = await ctrl.grantAudience('a'.repeat(64));
check(calls.includes('audience:' + 'a'.repeat(64)), 'grantAudience вызывает videoLiveGrantAudience');
check(aud?.issued.length === 1 && ctrl.audienceStatus.value === 'video_live_audience_ready: 1 / 1', 'сводка аудитории');
ctrl.addressedFp.value = 'cc:dd';
ctrl.addressedKind.value = 'entitlement';
ctrl.addressedSubject.value = 'ent-1';
ctrl.manifestJson.value = '';
ctrl.grantJson.value = '';
const addr = await ctrl.grantAddressed('a'.repeat(64));
check(calls.includes('addressed:entitlement:cc:dd'), 'grantAddressed передаёт вид и отпечаток');
check(Boolean(addr?.grant), 'адресный грант возвращён');
check(ctrl.manifestJson.value.includes('manifest'), 'манифест подставлен для передачи');
check(ctrl.grantJson.value.includes('grant'), 'грант подставлен для передачи');
check(calls.includes('manifest:' + 'a'.repeat(64)), 'манифест читается из Rust');

// playLive: плеер создаётся переданной фабрикой, URL — sfera-live://
const played = await ctrl.playLive('b'.repeat(64), {
  createPlayer: ({ liveId }) => ({
    closed: false,
    close() { this.closed = true; },
    init: livePartUrl(liveId, 'init'),
  }),
});
check(played.liveId === 'b'.repeat(64), 'playLive фиксирует live_id');
check(played.initUrl === `sfera-live://localhost/live/${'b'.repeat(64)}/init`, 'URL init по sfera-live://');
check(played.player.init.includes('sfera-live://localhost/live/'), 'плеер получил URL схемы');
ctrl.closePlayer();
check(ctrl.playing.value === null && played.player.closed === true, 'closePlayer закрывает плеер');

// ── 2. MSE-плеер: init → сегменты → догон → перемотка ───────────────────
check(LIVE_SCHEME === 'sfera-live', 'схема sfera-live');
check(livePartUrl('ab', '0') === 'sfera-live://localhost/live/ab/0', 'формат URL части');

const appendedBytes = [];
const removed = [];
let sourceOpenListener = null;
let bufferUpdating = false;
class FakeBuffer {
  constructor() { this.updating = false; this.listeners = {}; }
  addEventListener(name, fn) { this.listeners[name] = fn; }
  appendBuffer(bytes) {
    appendedBytes.push(Buffer.from(bytes).toString());
    this.updating = false;
    if (this.listeners.updateend) this.listeners.updateend();
  }
  remove(a, b) { removed.push([a, b]); }
}
const fakeBuffer = new FakeBuffer();
class FakeMediaSource {
  constructor() { this.readyState = 'closed'; this.listeners = {}; }
  addEventListener(name, fn) {
    this.listeners[name] = fn;
    if (name === 'sourceopen') {
      this.readyState = 'open';
      fakeBuffer.listeners = {};
      const buf = this.addSourceBuffer('video/mp4');
      fn();
      this.buffer = buf;
    }
  }
  addSourceBuffer() { return fakeBuffer; }
  endOfStream() { this.readyState = 'ended'; }
}
const fakeVideo = {
  src: '',
  currentTime: 0,
  buffered: { length: 1, start: () => 0, end: () => 8 },
};
const fetched = [];
async function fetchBytes(url) {
  fetched.push(url);
  return new TextEncoder().encode(url.split('/').pop());
}
const player = createLivePlayer({
  liveId: 'b'.repeat(64),
  video: fakeVideo,
  MediaSourceCtor: FakeMediaSource,
  createObjectUrl: () => 'blob:fake',
  revokeObjectUrl: () => {},
  fetchBytes,
  onState: () => {},
});
await player.open();
check(player.isOpen(), 'плеер открыт (SourceBuffer создан)');
await player.loadInit();
check(fetched[0].endsWith('/init'), 'init берётся по URL');
const session = {
  segments: [{ seq: 0 }, { seq: 1 }, { seq: 2 }],
  latest_seq: 2,
  ttl_ms: 120000,
};
const missing0 = player.missingSequences(session);
check(missing0.join(',') === '0,1,2', 'missingSequences видит все сегменты');
const loaded = await player.pump(session);
check(loaded === 3, 'pump догружает три сегмента');
check(player.appendedCount() === 3, 'все сегменты добавлены');
check(player.missingSequences(session).length === 0, 'повторный pump ничего не догружает');
check((await player.pump(session)) === 0, 'повторный pump = 0');
check(appendedBytes.length === 4, 'init + три сегмента отданы в SourceBuffer');
check(appendedBytes[0] === 'init' && appendedBytes[3] === '2', 'байты идут по порядку seq');
check(player.seek(3) === true && fakeVideo.currentTime === 3, 'перемотка в буфере работает');
check(player.seek(99) === false, 'перемотка вне буфера запрещена');
check(player.bufferedEnd() === 8, 'bufferedEnd из video.buffered');
// лимит догона за один pump
fetched.length = 0;
const big = { segments: [10, 11, 12, 13, 14, 15].map((seq) => ({ seq })) };
const loadedBig = await player.pump(big);
check(loadedBig === 4, 'pump ограничен maxBufferSegments=4');
player.close();
check(!player.isOpen() && fakeVideo.src === '', 'close очищает плеер');

// ── 3. Команды bridge объявлены в Rust ───────────────────────────────────
import { readFileSync } from 'node:fs';
import { COMMANDS } from '../../src/ui/bridge.js';
const rustSrc = readFileSync(new URL('../../crates/social-ffi/src/lib.rs', import.meta.url), 'utf8');
for (const key of [
  'videoLiveStart', 'videoLiveStop', 'videoLiveState', 'videoLiveManifest',
  'videoLiveGrant', 'videoLiveJoin', 'videoLiveList', 'videoLiveBlock', 'videoLiveWatch',
  'videoLiveGrantAddressed', 'videoLiveGrantAudience', 'videoLivePublish',
  'videoLivePublishToVod', 'videoLiveReport', 'videoLiveReportImport',
  'videoLiveReportModerate', 'videoLiveReports',
  'videoLiveReplicaGet', 'videoLiveReplicaPut',
  'videoLiveBridgeStart', 'videoLiveBridgeStop', 'videoLiveBridgeStatus',
  'videoLivePeerAdd', 'videoLivePeerList', 'videoLivePeerRemove',
]) {
  const cmd = COMMANDS[key];
  check(typeof cmd === 'string' && cmd.startsWith('social_video_live_'), `COMMANDS.${key} = ${cmd}`);
  check(new RegExp('fn ' + cmd + '\\s*[<(]').test(rustSrc), `команда ${cmd} есть в Rust`);
}

console.log('OK: Sfera UI эфиров — контроллер, MSE-плеер sfera-live://, команды в Rust');
