<script setup>
// Раздел эфиров: свои эфиры (старт/стоп/гранты), принятые эфиры и плеер.
// Только вызовы Rust-команд и показ DTO: ключей и прав здесь нет.
import { onMounted, onUnmounted } from 'vue';
import { createVideoLiveSectionController, VISIBILITIES } from '../ui/video-live-section.js';

const props = defineProps({ state: Object, api: Object });
const {
  lives, inbox, status, busy, title, visibility, passwordRequired, selectedFps, recording,
  grantKind, grantLiveId, grantPassword, grantStatus, grantUrl, grantSecret,
  manifestJson, grantJson, joinPassword, joinLinkSecret, joinStatus,
  watchLiveId, watchStatus, segments, latestSeq, ttlMs, playing, summary,
  loadAll, startLive, stopLive, issueGrant, joinLive, watch, playLive, closePlayer, blockLive,
  visibilityKey, stateKey,
} = createVideoLiveSectionController({ api: props.api, state: props.state });

let refreshTimer = null;
onMounted(() => { loadAll(); refreshTimer = setInterval(loadAll, 30000); });
onUnmounted(() => { if (refreshTimer) clearInterval(refreshTimer); });
</script>

<template>
  <section class="card video-live-section">
    <h2>{{ api.t('video_live_title') }}</h2>
    <p class="muted">{{ api.t('video_live_hint') }}</p>
    <p v-if="status" class="muted">{{ status }}</p>

    <div class="video-live-start">
      <h3>{{ api.t('video_live_start_title') }}</h3>
      <input v-model="title" type="text" :placeholder="api.t('video_live_name')" />
      <select v-model="visibility" :aria-label="api.t('video_live_visibility')">
        <option v-for="v in VISIBILITIES" :key="v" :value="v">{{ api.t(visibilityKey(v)) }}</option>
      </select>
      <input
        v-if="visibility === 'selected'"
        v-model="selectedFps"
        type="text"
        :placeholder="api.t('video_live_selected')"
      />
      <label class="video-live-check">
        <input v-model="passwordRequired" type="checkbox" />
        {{ api.t('video_live_password_required') }}
      </label>
      <label class="video-live-check">
        <input v-model="recording" type="checkbox" />
        {{ api.t('video_live_recording') }}
      </label>
      <button type="button" class="primary" :disabled="busy" @click="startLive">
        {{ api.t('video_live_start_action') }}
      </button>
    </div>

    <p class="muted video-live-summary">
      {{ api.t('video_live_summary') }}: {{ summary.lives }} / {{ summary.inbox }} / {{ summary.segments }}
    </p>

    <h3>{{ api.t('video_live_own') }}</h3>
    <p v-if="!lives.length" class="muted">{{ api.t('video_live_empty') }}</p>
    <ul class="video-live-list">
      <li v-for="live in lives" :key="live.live_id">
        <b>{{ live.title }}</b>
        <span class="muted">{{ api.t(stateKey(live.state)) }}</span>
        <span class="muted">{{ api.t('video_live_dvr') }}: {{ live.dvr_seconds }}s</span>
        <button v-if="live.state === 'live'" type="button" :disabled="busy" @click="stopLive(live.live_id)">
          {{ api.t('video_live_stop') }}
        </button>
        <button type="button" :disabled="busy" @click="grantLiveId = live.live_id">
          {{ api.t('video_live_grant_action') }}
        </button>
      </li>
    </ul>

    <div v-if="grantLiveId" class="video-live-grant">
      <h3>{{ api.t('video_live_grant_title') }}</h3>
      <select v-model="grantKind" :aria-label="api.t('video_live_grant_kind')">
        <option value="public">{{ api.t('video_live_grant_public') }}</option>
        <option value="link">{{ api.t('video_live_grant_link') }}</option>
        <option value="password">{{ api.t('video_live_grant_password') }}</option>
      </select>
      <input
        v-if="grantKind === 'password'"
        v-model="grantPassword"
        type="password"
        :placeholder="api.t('video_live_password_placeholder')"
      />
      <button type="button" :disabled="busy" @click="issueGrant(grantLiveId)">
        {{ api.t('video_live_grant_action') }}
      </button>
      <p v-if="grantStatus" class="muted">{{ grantStatus }}</p>
      <p v-if="grantUrl" class="muted">{{ api.t('video_live_link_ready') }}: {{ grantUrl }}</p>
    </div>

    <div class="video-live-join">
      <h3>{{ api.t('video_live_join_title') }}</h3>
      <textarea v-model="manifestJson" :aria-label="api.t('video_live_join_manifest')"
        :placeholder="api.t('video_live_join_manifest')"></textarea>
      <textarea v-model="grantJson" :aria-label="api.t('video_live_join_grant')"
        :placeholder="api.t('video_live_join_grant')"></textarea>
      <input v-model="joinPassword" type="password" :placeholder="api.t('video_live_password_placeholder')" />
      <input v-model="joinLinkSecret" type="text" :placeholder="api.t('video_live_link_secret')" />
      <button type="button" :disabled="busy" @click="joinLive">
        {{ api.t('video_live_join_action') }}
      </button>
      <p v-if="joinStatus" class="muted">{{ joinStatus }}</p>
    </div>

    <h3>{{ api.t('video_live_inbox') }}</h3>
    <p v-if="!inbox.length" class="muted">{{ api.t('video_live_inbox_empty') }}</p>
    <ul class="video-live-list">
      <li v-for="item in inbox" :key="item.live_id">
        <b>{{ item.title }}</b>
        <span class="muted">{{ item.owner_fp }}</span>
        <button type="button" :disabled="busy" @click="watch(item.live_id)">
          {{ api.t('video_live_watch') }}
        </button>
        <button type="button" :disabled="busy" @click="playLive(item.live_id)">
          {{ api.t('video_live_play') }}
        </button>
        <button type="button" :disabled="busy" @click="blockLive(item.live_id, true)">
          {{ api.t('video_live_block') }}
        </button>
      </li>
    </ul>

    <div v-if="watchLiveId" class="video-live-watch">
      <p v-if="watchStatus" class="muted">{{ watchStatus }}</p>
      <p class="muted">
        {{ api.t('video_live_segments') }}: {{ segments.length }} · {{ api.t('video_live_latest_seq') }}:
        {{ latestSeq ?? '—' }} · {{ api.t('video_live_dvr_ms') }}: {{ ttlMs }}
      </p>
      <div v-if="playing" class="video-live-player">
        <p class="muted">{{ playing.liveId }}</p>
        <button type="button" @click="closePlayer">{{ api.t('video_live_close') }}</button>
      </div>
    </div>
  </section>
</template>
