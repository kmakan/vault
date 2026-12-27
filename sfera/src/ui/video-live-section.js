// Sfera UI: контроллер раздела эфиров. Только вызовы Rust-команд и показ DTO:
// права, ключи, подписи, шифрование и формат сегментов решает Rust.
import { computed, ref } from 'vue';
import { createLivePlayer, livePartUrl } from './video-live-player.js';

export const VISIBILITIES = Object.freeze([
  'public',
  'unlisted_link',
  'password',
  'contacts',
  'selected',
  'subscribers',
  'entitlement',
  'private',
]);

export const PUBLISH_SOURCES = Object.freeze(['test', 'file', 'camera']);
export const ADDRESSED_KINDS = Object.freeze(['fingerprint', 'entitlement']);
export const REPORT_REASONS = Object.freeze(['spam', 'abuse', 'illegal', 'minor', 'other']);

export function createVideoLiveSectionController({ api, state = null }) {
  const lives = ref([]);
  const inbox = ref([]);
  const status = ref('');
  const busy = ref(false);
  const title = ref('');
  const visibility = ref('public');
  const passwordRequired = ref(false);
  const selectedFps = ref('');
  const recording = ref(true);
  const grantKind = ref('public');
  const grantLiveId = ref('');
  const grantPassword = ref('');
  const grantStatus = ref('');
  const grantUrl = ref('');
  const grantSecret = ref('');
  const manifestJson = ref('');
  const grantJson = ref('');
  const joinPassword = ref('');
  const joinLinkSecret = ref('');
  const joinStatus = ref('');
  const watchLiveId = ref('');
  const watchStatus = ref('');
  const segments = ref([]);
  const latestSeq = ref(null);
  const ttlMs = ref(0);
  const playing = ref(null);
  const publishSource = ref('test');
  const publishPath = ref('');
  const publishDurationSec = ref(30);
  const publishStatus = ref('');
  const audienceStatus = ref('');
  const addressedFp = ref('');
  const addressedKind = ref('fingerprint');
  const addressedSubject = ref('');
  const addressedStatus = ref('');
  const vodStatus = ref('');
  const reports = ref([]);
  const reportLiveId = ref('');
  const reportReason = ref('spam');
  const reportDetail = ref('');
  const reportStatus = ref('');
  const reportJson = ref('');
  const reportImportJson = ref('');
  const moderationStatus = ref('');
  const bridgeBind = ref('');
  const bridgeToken = ref('');
  const bridgeUrl = ref('');
  const bridgeStatus = ref('');
  const peers = ref([]);
  const peerUrl = ref('');
  const peerToken = ref('');
  const peerStatus = ref('');
  const summary = computed(() => ({
    lives: lives.value.length,
    inbox: inbox.value.length,
    segments: segments.value.length,
    active: lives.value.filter((l) => l.state === 'live').length,
  }));
  let pollTimer = null;

  function fail(key, e) {
    status.value = `${api.t(key)}: ${e?.message ?? e}`;
  }

  function stopPolling() {
    if (pollTimer) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
  }

  async function loadAll() {
    try {
      lives.value = await api.videoLiveState();
    } catch (e) {
      fail('video_live_load_fail', e);
    }
    try {
      inbox.value = await api.videoLiveList();
    } catch (e) {
      fail('video_live_load_fail', e);
    }
    try {
      reports.value = await api.videoLiveReports();
    } catch (e) {
      fail('video_live_load_fail', e);
    }
    try {
      peers.value = await api.videoLivePeerList();
    } catch (e) {
      fail('video_live_load_fail', e);
    }
    try {
      const url = await api.videoLiveBridgeStatus();
      if (url) bridgeUrl.value = url;
    } catch (e) {
      fail('video_live_load_fail', e);
    }
  }

  function visibilityKey(value) {
    return `video_live_visibility_${value}`;
  }

  function stateKey(value) {
    return `video_live_state_${value}`;
  }

  function startRequest() {
    return {
      v: 1,
      title: title.value,
      now: Date.now(),
      visibility: visibility.value,
      password_required: passwordRequired.value,
      dvr_seconds: 120,
      selected: selectedFps.value
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean),
      recording: recording.value,
    };
  }

  async function startLive() {
    if (busy.value) return null;
    busy.value = true;
    status.value = '';
    try {
      const dto = await api.videoLiveStart(startRequest());
      title.value = '';
      await loadAll();
      status.value = api.t('video_live_started');
      return dto;
    } catch (e) {
      fail('video_live_action_fail', e);
      return null;
    } finally {
      busy.value = false;
    }
  }

  async function stopLive(liveId) {
    busy.value = true;
    status.value = '';
    stopPolling();
    try {
      const dto = await api.videoLiveStop({ v: 1, live_id: liveId, now: Date.now() });
      await loadAll();
      status.value = api.t('video_live_stopped');
      return dto;
    } catch (e) {
      fail('video_live_action_fail', e);
      return null;
    } finally {
      busy.value = false;
    }
  }

  /// Запустить вещание эфира: ffmpeg-сегментатор и загрузка — в Rust-потоке.
  async function publishLive(liveId) {
    busy.value = true;
    publishStatus.value = '';
    try {
      const dto = await api.videoLivePublish({
        v: 1,
        live_id: liveId,
        source: publishSource.value,
        path: publishSource.value === 'file' ? publishPath.value : null,
        duration_ms: Math.max(1, Number(publishDurationSec.value) || 30) * 1000,
        now: Date.now(),
      });
      publishStatus.value = api.t('video_live_published');
      await loadAll();
      return dto;
    } catch (e) {
      publishStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return null;
    } finally {
      busy.value = false;
    }
  }

  /// L5: опубликовать локальную запись завершённого эфира в VOD (ffmpeg и
  /// шифрование — в Rust, существующим путём video::publish_at).
  async function publishToVod(liveId) {
    busy.value = true;
    vodStatus.value = '';
    try {
      const dto = await api.videoLivePublishToVod({ v: 1, live_id: liveId, now: Date.now() });
      const seconds = Math.round((dto?.duration_ms ?? 0) / 1000);
      vodStatus.value = `${api.t('video_live_vod_done')}: ${dto.video_id} (${seconds}s)`;
      return dto;
    } catch (e) {
      vodStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return null;
    } finally {
      busy.value = false;
    }
  }

  /// L5: подписать жалобу на принятый эфир (Rust решает, можно ли жаловать).
  async function reportLive(liveId) {
    busy.value = true;
    reportStatus.value = '';
    reportJson.value = '';
    try {
      const dto = await api.videoLiveReport({
        v: 1,
        live_id: liveId,
        reason: reportReason.value,
        detail: reportDetail.value,
        now: Date.now(),
      });
      reportJson.value = JSON.stringify(dto);
      reportStatus.value = api.t('video_live_report_done');
      return dto;
    } catch (e) {
      reportStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return null;
    } finally {
      busy.value = false;
    }
  }

  /// L5: владелец принимает подписанную жалобу (JSON) в свою очередь.
  async function importReport() {
    busy.value = true;
    moderationStatus.value = '';
    try {
      const list = await api.videoLiveReportImport(reportImportJson.value);
      reports.value = list;
      reportImportJson.value = '';
      moderationStatus.value = api.t('video_live_report_import_done');
      return list;
    } catch (e) {
      moderationStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return null;
    } finally {
      busy.value = false;
    }
  }

  /// L5: владелец отклоняет жалобу (Rust убирает её из очереди).
  async function moderateReport(sig, action = 'dismiss') {
    busy.value = true;
    moderationStatus.value = '';
    try {
      const dto = await api.videoLiveReportModerate(sig, action);
      reports.value = dto?.reports ?? [];
      moderationStatus.value = api.t('video_live_report_dismissed');
      return dto;
    } catch (e) {
      moderationStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return null;
    } finally {
      busy.value = false;
    }
  }

  /// L6: поднять локальный мост раздачи закешированных шифрованных сегментов.
  async function startBridge() {
    busy.value = true;
    bridgeStatus.value = '';
    try {
      const dto = await api.videoLiveBridgeStart({
        v: 1,
        bind: bridgeBind.value.trim() ? bridgeBind.value.trim() : null,
        token: bridgeToken.value,
      });
      bridgeUrl.value = dto?.url ?? '';
      bridgeStatus.value = api.t('video_live_bridge_started');
      return dto;
    } catch (e) {
      bridgeStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return null;
    } finally {
      busy.value = false;
    }
  }

  async function stopBridge() {
    busy.value = true;
    bridgeStatus.value = '';
    try {
      await api.videoLiveBridgeStop();
      bridgeUrl.value = '';
      bridgeStatus.value = api.t('video_live_bridge_stopped');
      return true;
    } catch (e) {
      bridgeStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return false;
    } finally {
      busy.value = false;
    }
  }

  /// L6: добавить пира-мост (секрет уходит в Rust-store, в DTO его нет).
  async function addPeer() {
    busy.value = true;
    peerStatus.value = '';
    try {
      const list = await api.videoLivePeerAdd({
        v: 1,
        url: peerUrl.value,
        token: peerToken.value,
      });
      peers.value = list ?? [];
      peerUrl.value = '';
      peerToken.value = '';
      peerStatus.value = api.t('video_live_peer_added');
      return list;
    } catch (e) {
      peerStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return null;
    } finally {
      busy.value = false;
    }
  }

  async function removePeer(url) {
    busy.value = true;
    peerStatus.value = '';
    try {
      const list = await api.videoLivePeerRemove(url);
      peers.value = list ?? [];
      peerStatus.value = api.t('video_live_peer_removed');
      return list;
    } catch (e) {
      peerStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return null;
    } finally {
      busy.value = false;
    }
  }

  /// Подставить манифест и грант в поля подключения (для передачи получателю).
  async function fillShare(liveId, grant) {
    try {
      const manifest = await api.videoLiveManifest(liveId);
      manifestJson.value = JSON.stringify(manifest);
      grantJson.value = JSON.stringify(grant);
      return true;
    } catch (e) {
      grantStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return false;
    }
  }

  async function issueGrant(liveId) {
    busy.value = true;
    grantStatus.value = '';
    grantUrl.value = '';
    grantSecret.value = '';
    try {
      const dto = await api.videoLiveGrant({
        v: 1,
        live_id: liveId,
        subject_kind: grantKind.value,
        subject: '',
        password: grantKind.value === 'password' ? grantPassword.value : null,
        now: Date.now(),
      });
      grantUrl.value = dto?.url ?? '';
      grantSecret.value = dto?.link_secret_hex ?? '';
      grantStatus.value = api.t('video_live_grant_ready');
      if (dto?.grant) await fillShare(liveId, dto.grant);
      return dto;
    } catch (e) {
      grantStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return null;
    } finally {
      busy.value = false;
    }
  }

  /// PQ-гранты всей аудитории политики (contacts / selected / subscribers).
  async function grantAudience(liveId) {
    busy.value = true;
    audienceStatus.value = '';
    try {
      const dto = await api.videoLiveGrantAudience({ v: 1, live_id: liveId, now: Date.now() });
      const issued = dto?.issued?.length ?? 0;
      const skipped = dto?.skipped?.length ?? 0;
      audienceStatus.value = `${api.t('video_live_audience_ready')}: ${issued} / ${skipped}`;
      return dto;
    } catch (e) {
      audienceStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return null;
    } finally {
      busy.value = false;
    }
  }

  /// Адресный PQ-грант одному получателю (fingerprint или entitlement).
  async function grantAddressed(liveId) {
    busy.value = true;
    addressedStatus.value = '';
    try {
      const dto = await api.videoLiveGrantAddressed({
        v: 1,
        live_id: liveId,
        recipient_fp: addressedFp.value.trim(),
        subject_kind: addressedKind.value,
        subject: addressedSubject.value.trim(),
        now: Date.now(),
      });
      addressedStatus.value = api.t('video_live_addressed_ready');
      if (dto?.grant) await fillShare(liveId, dto.grant);
      return dto;
    } catch (e) {
      addressedStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return null;
    } finally {
      busy.value = false;
    }
  }

  async function joinLive() {
    busy.value = true;
    joinStatus.value = '';
    try {
      const manifest = JSON.parse(manifestJson.value || 'null');
      const grant = JSON.parse(grantJson.value || 'null');
      const dto = await api.videoLiveJoin({
        v: 1,
        manifest,
        grant,
        password: joinPassword.value || null,
        link_secret_hex: joinLinkSecret.value || null,
        now: Date.now(),
      });
      await loadAll();
      joinStatus.value = api.t('video_live_joined');
      return dto;
    } catch (e) {
      joinStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return null;
    } finally {
      busy.value = false;
    }
  }

  async function watch(liveId, relayUrl = '') {
    watchLiveId.value = liveId;
    watchStatus.value = '';
    try {
      const dto = await api.videoLiveWatch({ v: 1, live_id: liveId, relay_url: relayUrl, now: 0 });
      segments.value = dto?.segments ?? [];
      latestSeq.value = dto?.latest_seq ?? null;
      ttlMs.value = dto?.ttl_ms ?? 0;
      watchStatus.value = api.t('video_live_watch_ready');
      return dto;
    } catch (e) {
      segments.value = [];
      latestSeq.value = null;
      ttlMs.value = 0;
      watchStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
      return null;
    }
  }

  /// Открыть плеер эфира: листинг из Rust, байты — по sfera-live://.
  async function playLive(liveId, options = {}) {
    closePlayer();
    const info = await watch(liveId, options.relayUrl ?? '');
    if (!info) return null;
    if (typeof options.createPlayer === 'function') {
      const player = options.createPlayer({
        liveId,
        session: info,
        urls: [livePartUrl(liveId, 'init')],
      });
      playing.value = { liveId, initUrl: livePartUrl(liveId, 'init'), player };
      return playing.value;
    }
    if (!options.video) return null;
    const fetchBytes =
      options.fetchBytes ??
      (async (url) => {
        const resp = await fetch(url);
        if (!resp.ok) throw new Error(`live fetch ${resp.status}`);
        return new Uint8Array(await resp.arrayBuffer());
      });
    const player = createLivePlayer({
      liveId,
      video: options.video,
      fetchBytes,
      maxBufferSegments: 4,
    });
    playing.value = { liveId, initUrl: livePartUrl(liveId, 'init'), player };
    try {
      await player.open();
      await player.loadInit();
      await player.pump(info);
    } catch (e) {
      watchStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
    }
    const tickMs = Math.max(250, options.pollMs ?? 1000);
    stopPolling();
    pollTimer = setInterval(async () => {
      if (!playing.value || playing.value.liveId !== liveId) return;
      try {
        const next = await api.videoLiveWatch({
          v: 1,
          live_id: liveId,
          relay_url: options.relayUrl ?? '',
          now: 0,
        });
        if (next) {
          segments.value = next.segments ?? [];
          latestSeq.value = next.latest_seq ?? null;
          ttlMs.value = next.ttl_ms ?? 0;
          await player.pump(next);
        }
      } catch (_) {
        // временная ошибка опроса — повторим на следующем тике
      }
    }, tickMs);
    return playing.value;
  }

  function closePlayer() {
    stopPolling();
    if (playing.value?.player?.close) {
      try {
        playing.value.player.close();
      } catch (_) {
        // закрытие плеера не должно ронять экран
      }
    }
    playing.value = null;
  }

  async function blockLive(liveId, blocked) {
    busy.value = true;
    try {
      const dto = await api.videoLiveBlock({ v: 1, live_id: liveId, blocked });
      await loadAll();
      return dto;
    } catch (e) {
      fail('video_live_action_fail', e);
      return null;
    } finally {
      busy.value = false;
    }
  }

  return {
    lives,
    inbox,
    status,
    busy,
    title,
    visibility,
    passwordRequired,
    selectedFps,
    recording,
    grantKind,
    grantLiveId,
    grantPassword,
    grantStatus,
    grantUrl,
    grantSecret,
    manifestJson,
    grantJson,
    joinPassword,
    joinLinkSecret,
    joinStatus,
    watchLiveId,
    watchStatus,
    segments,
    latestSeq,
    ttlMs,
    playing,
    summary,
    publishSource,
    publishPath,
    publishDurationSec,
    publishStatus,
    audienceStatus,
    addressedFp,
    addressedKind,
    addressedSubject,
    addressedStatus,
    vodStatus,
    reports,
    reportLiveId,
    reportReason,
    reportDetail,
    reportStatus,
    reportJson,
    reportImportJson,
    moderationStatus,
    bridgeBind,
    bridgeToken,
    bridgeUrl,
    bridgeStatus,
    peers,
    peerUrl,
    peerToken,
    peerStatus,
    loadAll,
    startLive,
    stopLive,
    publishLive,
    publishToVod,
    startBridge,
    stopBridge,
    addPeer,
    removePeer,
    reportLive,
    importReport,
    moderateReport,
    issueGrant,
    grantAudience,
    grantAddressed,
    fillShare,
    joinLive,
    watch,
    playLive,
    closePlayer,
    blockLive,
    visibilityKey,
    stateKey,
  };
}
