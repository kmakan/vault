// Sfera UI: контроллер раздела эфиров. Только вызовы Rust-команд и показ DTO:
// права, ключи, подписи и формат сегментов решает Rust (ADR-006 §9.3).
import { computed, ref } from 'vue';
import { livePartUrl } from './video-live-player.js';

export const VISIBILITIES = Object.freeze([
  'public',
  'unlisted_link',
  'password',
  'contacts',
  'selected',
  'subscribers',
  'private',
]);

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
  const summary = computed(() => ({
    lives: lives.value.length,
    inbox: inbox.value.length,
    segments: segments.value.length,
    active: lives.value.filter((l) => l.state === 'live').length,
  }));

  function fail(key, e) {
    status.value = `${api.t(key)}: ${e?.message ?? e}`;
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
      return dto;
    } catch (e) {
      grantStatus.value = `${api.t('video_live_action_fail')}: ${e?.message ?? e}`;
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
    const info = await watch(liveId, options.relayUrl ?? '');
    if (!info) return null;
    const player =
      typeof options.createPlayer === 'function'
        ? options.createPlayer({ liveId, session: info, urls: [livePartUrl(liveId, 'init')] })
        : null;
    playing.value = { liveId, initUrl: livePartUrl(liveId, 'init'), player };
    return playing.value;
  }

  function closePlayer() {
    if (playing.value?.player?.close) playing.value.player.close();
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
    loadAll,
    startLive,
    stopLive,
    issueGrant,
    joinLive,
    watch,
    playLive,
    closePlayer,
    blockLive,
    visibilityKey,
    stateKey,
  };
}
