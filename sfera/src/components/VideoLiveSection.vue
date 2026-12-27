<script setup>
// Раздел эфиров: свои эфиры (старт/вещание/стоп/гранты), принятые эфиры и плеер.
// Только вызовы Rust-команд и показ DTO: ключей и прав здесь нет.
import { onMounted, onUnmounted, ref } from 'vue';
import {
  ADDRESSED_KINDS,
  PUBLISH_SOURCES,
  REPORT_REASONS,
  VISIBILITIES,
  createVideoLiveSectionController,
} from '../ui/video-live-section.js';

const props = defineProps({ state: Object, api: Object });
const videoEl = ref(null);
const {
  lives, inbox, status, busy, title, visibility, passwordRequired, selectedFps, recording,
  grantKind, grantLiveId, grantPassword, grantStatus, grantUrl, grantSecret,
  manifestJson, grantJson, joinPassword, joinLinkSecret, joinStatus,
  watchLiveId, watchStatus, segments, latestSeq, ttlMs, playing, summary,
  publishSource, publishPath, publishDurationSec, publishStatus, audienceStatus,
  addressedFp, addressedKind, addressedSubject, addressedStatus, vodStatus,
  reports, reportLiveId, reportReason, reportDetail, reportStatus, reportJson,
  reportImportJson, moderationStatus,
  bridgeBind, bridgeToken, bridgeUrl, bridgeStatus, peers, peerUrl, peerToken, peerStatus,
  loadAll, startLive, stopLive, publishLive, publishToVod, reportLive, importReport, moderateReport,
  startBridge, stopBridge, addPeer, removePeer,
  issueGrant, grantAudience, grantAddressed,
  joinLive, watch, playLive, closePlayer, blockLive,
  visibilityKey, stateKey,
} = createVideoLiveSectionController({ api: props.api, state: props.state });

let refreshTimer = null;
onMounted(() => { loadAll(); refreshTimer = setInterval(loadAll, 30000); });
onUnmounted(() => { clearInterval(refreshTimer); });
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

    <div class="video-live-publish">
      <h3>{{ api.t('video_live_publish_title') }}</h3>
      <select v-model="publishSource" :aria-label="api.t('video_live_source')">
        <option v-for="s in PUBLISH_SOURCES" :key="s" :value="s">{{ api.t('video_live_source_' + s) }}</option>
      </select>
      <input
        v-if="publishSource === 'file'"
        v-model="publishPath"
        type="text"
        :placeholder="api.t('video_live_file_path')"
      />
      <input
        v-if="publishSource !== 'file'"
        v-model.number="publishDurationSec"
        type="number"
        min="1"
        :placeholder="api.t('video_live_duration_sec')"
      />
      <p v-if="publishStatus" class="muted">{{ publishStatus }}</p>
    </div>

    <h3>{{ api.t('video_live_own') }}</h3>
    <p v-if="!lives.length" class="muted">{{ api.t('video_live_empty') }}</p>
    <ul class="video-live-list">
      <li v-for="live in lives" :key="live.live_id">
        <b>{{ live.title }}</b>
        <span class="muted">{{ api.t(stateKey(live.state)) }}</span>
        <span class="muted">{{ api.t('video_live_dvr') }}: {{ live.dvr_seconds }}s</span>
        <span v-if="live.publishing" class="muted">{{ api.t('video_live_publishing') }}</span>
        <button
          v-if="live.state === 'live' && !live.publishing"
          type="button"
          :disabled="busy"
          @click="publishLive(live.live_id)"
        >
          {{ api.t('video_live_publish_action') }}
        </button>
        <button v-if="live.state === 'live'" type="button" :disabled="busy" @click="stopLive(live.live_id)">
          {{ api.t('video_live_stop') }}
        </button>
        <button
          v-if="live.state !== 'live' && live.has_recording"
          type="button"
          :disabled="busy"
          @click="publishToVod(live.live_id)"
        >
          {{ api.t('video_live_vod_action') }}
        </button>
        <button type="button" :disabled="busy" @click="grantLiveId = live.live_id">
          {{ api.t('video_live_grant_action') }}
        </button>
        <button type="button" :disabled="busy" @click="grantAudience(live.live_id)">
          {{ api.t('video_live_audience_action') }}
        </button>
        <p v-if="live.publish_error" class="muted">{{ live.publish_error }}</p>
      </li>
    </ul>
    <p v-if="audienceStatus" class="muted">{{ audienceStatus }}</p>
    <p v-if="vodStatus" class="muted">{{ vodStatus }}</p>

    <div class="video-live-bridge">
      <h3>{{ api.t('video_live_bridge_title') }}</h3>
      <input v-model="bridgeBind" type="text" :placeholder="api.t('video_live_bridge_bind')" />
      <input v-model="bridgeToken" type="password" :placeholder="api.t('video_live_bridge_token')" />
      <button type="button" :disabled="busy" @click="startBridge">
        {{ api.t('video_live_bridge_start') }}
      </button>
      <button type="button" :disabled="busy" @click="stopBridge">
        {{ api.t('video_live_bridge_stop') }}
      </button>
      <p v-if="bridgeUrl" class="muted">{{ api.t('video_live_bridge_url') }}: {{ bridgeUrl }}</p>
      <p v-if="bridgeStatus" class="muted">{{ bridgeStatus }}</p>

      <h3>{{ api.t('video_live_peers_title') }}</h3>
      <input v-model="peerUrl" type="text" :placeholder="api.t('video_live_peer_url')" />
      <input v-model="peerToken" type="password" :placeholder="api.t('video_live_bridge_token')" />
      <button type="button" :disabled="busy" @click="addPeer">
        {{ api.t('video_live_peer_add') }}
      </button>
      <p v-if="peerStatus" class="muted">{{ peerStatus }}</p>
      <ul class="video-live-list">
        <li v-for="p in peers" :key="p.url">
          <span class="muted">{{ p.url }}</span>
          <button type="button" :disabled="busy" @click="removePeer(p.url)">
            {{ api.t('video_live_peer_remove') }}
          </button>
        </li>
      </ul>
    </div>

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

      <h3>{{ api.t('video_live_addressed_title') }}</h3>
      <select v-model="addressedKind" :aria-label="api.t('video_live_addressed_kind')">
        <option v-for="k in ADDRESSED_KINDS" :key="k" :value="k">
          {{ api.t('video_live_addressed_' + k) }}
        </option>
      </select>
      <input v-model="addressedFp" type="text" :placeholder="api.t('video_live_addressed_fp')" />
      <input
        v-if="addressedKind === 'entitlement'"
        v-model="addressedSubject"
        type="text"
        :placeholder="api.t('video_live_addressed_subject')"
      />
      <button type="button" :disabled="busy" @click="grantAddressed(grantLiveId)">
        {{ api.t('video_live_addressed_action') }}
      </button>
      <p v-if="addressedStatus" class="muted">{{ addressedStatus }}</p>
      <p class="muted">{{ api.t('video_live_share_hint') }}</p>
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
        <button type="button" :disabled="busy" @click="playLive(item.live_id, { video: videoEl })">
          {{ api.t('video_live_play') }}
        </button>
        <button type="button" :disabled="busy" @click="blockLive(item.live_id, true)">
          {{ api.t('video_live_block') }}
        </button>
        <button type="button" :disabled="busy" @click="reportLiveId = item.live_id">
          {{ api.t('video_live_report_action') }}
        </button>
      </li>
    </ul>

    <div v-if="reportLiveId" class="video-live-report">
      <h3>{{ api.t('video_live_report_title') }}</h3>
      <select v-model="reportReason" :aria-label="api.t('video_live_report_reason')">
        <option v-for="r in REPORT_REASONS" :key="r" :value="r">
          {{ api.t('video_live_report_reason_' + r) }}
        </option>
      </select>
      <input v-model="reportDetail" type="text" :placeholder="api.t('video_live_report_detail')" />
      <button type="button" :disabled="busy" @click="reportLive(reportLiveId)">
        {{ api.t('video_live_report_send') }}
      </button>
      <p v-if="reportStatus" class="muted">{{ reportStatus }}</p>
      <textarea v-if="reportJson" v-model="reportJson" readonly
        :aria-label="api.t('video_live_report_title')"></textarea>
    </div>

    <div class="video-live-report">
      <h3>{{ api.t('video_live_reports_title') }} ({{ reports.length }})</h3>
      <p v-if="!reports.length" class="muted">{{ api.t('video_live_reports_empty') }}</p>
      <ul class="video-live-list">
        <li v-for="r in reports" :key="r.sig">
          <b>{{ r.reason }}</b>
          <span class="muted">{{ r.live_id }}</span>
          <span v-if="r.detail">{{ r.detail }}</span>
          <button type="button" :disabled="busy" @click="moderateReport(r.sig)">
            {{ api.t('video_live_report_dismiss') }}
          </button>
        </li>
      </ul>
      <textarea v-model="reportImportJson" :aria-label="api.t('video_live_report_import_action')"
        :placeholder="api.t('video_live_report_import_action')"></textarea>
      <button type="button" :disabled="busy" @click="importReport">
        {{ api.t('video_live_report_import_action') }}
      </button>
      <p v-if="moderationStatus" class="muted">{{ moderationStatus }}</p>
    </div>

    <div v-if="watchLiveId" class="video-live-watch">
      <p v-if="watchStatus" class="muted">{{ watchStatus }}</p>
      <p class="muted">
        {{ api.t('video_live_segments') }}: {{ segments.length }} · {{ api.t('video_live_latest_seq') }}:
        {{ latestSeq ?? '—' }} · {{ api.t('video_live_dvr_ms') }}: {{ ttlMs }}
      </p>
      <div class="video-live-player" v-show="playing">
        <p class="muted">{{ playing?.liveId }}</p>
        <button type="button" @click="closePlayer">{{ api.t('video_live_close') }}</button>
      </div>
    </div>
    <video ref="videoEl" class="video-live-video" v-show="playing" controls muted playsinline></video>
  </section>
</template>

<style scoped>
/* Формы эфиров: поля и кнопки не прилепают друг к другу; фокусная рамка с
   outline-offset из styles.css не перекрывает соседей. */
.video-live-section {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.video-live-section h2 {
  margin: 0;
  font-size: 18px;
}

.video-live-section h3 {
  margin: 0;
  font-size: 15px;
}

.video-live-start,
.video-live-publish,
.video-live-grant,
.video-live-join,
.video-live-report,
.video-live-bridge {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-top: 8px;
  border-top: 1px solid var(--border-subtle);
}

.video-live-start input:not([type='checkbox']),
.video-live-start select,
.video-live-publish input:not([type='checkbox']),
.video-live-publish select,
.video-live-grant input:not([type='checkbox']),
.video-live-grant select,
.video-live-join input,
.video-live-join textarea,
.video-live-report input,
.video-live-report select,
.video-live-report textarea,
.video-live-bridge input {
  width: 100%;
}

.video-live-join textarea,
.video-live-report textarea {
  min-height: 72px;
  font-family: ui-monospace, 'SF Mono', Menlo, monospace;
  font-size: 12px;
  resize: vertical;
}

.video-live-check {
  display: flex;
  align-items: center;
  gap: 8px;
}

.video-live-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.video-live-list li {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.video-live-list li > p {
  flex-basis: 100%;
  margin: 0;
}

.video-live-watch {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.video-live-player {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.video-live-video {
  width: 100%;
  max-height: 420px;
  border-radius: var(--radius-md);
  background: #000;
}

.video-live-section button:not(.primary) {
  padding: 8px 12px;
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-md);
  background: var(--bg-tertiary);
  color: var(--text-primary);
  font: inherit;
  cursor: pointer;
}

.video-live-section button:not(.primary):hover:not(:disabled) {
  border-color: var(--accent-primary);
}

.video-live-section button:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
</style>
