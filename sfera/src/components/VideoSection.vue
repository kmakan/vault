<script setup>
// Раздел видео: список своих роликов, плеер прогрессивного MP4 по URL из
// Rust и входящие пакеты доступа. Никаких ключей и решений о правах здесь нет.
import { onMounted } from 'vue';
import { createVideoSectionController } from '../ui/video-section.js';

const props = defineProps({ state: Object, api: Object });
const {
  videos, inbox, playing, status, busy, selectedBlobId, title, visibility, publishing,
  libraryVideos, loadAll, play, closePlayer, publishFromLibrary, visibilityKey, seconds,
} = createVideoSectionController({ api: props.api, state: props.state });

onMounted(loadAll);
</script>

<template>
  <section class="card video-section">
    <h2>{{ api.t('video_owner_title') }}</h2>
    <div class="video-publish">
      <h3>{{ api.t('video_publish_title') }}</h3>
      <p v-if="!libraryVideos.length" class="muted">{{ api.t('video_publish_empty') }}</p>
      <div v-else class="video-publish-form">
        <select v-model="selectedBlobId" :aria-label="api.t('video_publish_file')">
          <option value="">{{ api.t('video_publish_file') }}</option>
          <option v-for="item in libraryVideos" :key="item.blob_id" :value="item.blob_id">
            {{ item.blob_id.slice(0, 12) }}…
          </option>
        </select>
        <input v-model="title" type="text" :placeholder="api.t('video_publish_name')" />
        <select v-model="visibility" :aria-label="api.t('video_publish_visibility')">
          <option value="private">{{ api.t('video_visibility_private') }}</option>
          <option value="public">{{ api.t('video_visibility_public') }}</option>
          <option value="unlisted">{{ api.t('video_visibility_unlisted') }}</option>
          <option value="contacts">{{ api.t('video_visibility_contacts') }}</option>
        </select>
        <button type="button" class="primary" :disabled="publishing" @click="publishFromLibrary">
          {{ api.t('video_publish_action') }}
        </button>
      </div>
    </div>
    <p v-if="status" class="error">{{ status }}</p>
    <p v-if="!videos.length" class="muted">{{ api.t('video_empty') }}</p>
    <div v-else class="video-list">
      <article v-for="v in videos" :key="v.video_id" class="video-item">
        <div class="video-meta">
          <strong>{{ v.title }}</strong>
          <span class="muted">{{ seconds(v.duration_ms) }} · {{ v.width }}×{{ v.height }} · {{ api.t(visibilityKey(v.visibility)) }}</span>
        </div>
        <button type="button" class="primary" :disabled="busy" @click="play(v.video_id)">
          {{ api.t('video_watch') }}
        </button>
      </article>
    </div>

    <div v-if="playing" class="video-player-wrap">
      <div class="video-player-head">
        <strong>{{ playing.title }}</strong>
        <button type="button" @click="closePlayer">{{ api.t('video_close') }}</button>
      </div>
      <video class="video-player" :src="playing.url" controls playsinline></video>
    </div>

    <h2>{{ api.t('video_inbox_title') }}</h2>
    <p v-if="!inbox.length" class="muted">{{ api.t('video_inbox_empty') }}</p>
    <div v-else class="video-list">
      <article v-for="item in inbox" :key="item.grant_id" class="video-item">
        <div class="video-meta">
          <strong>{{ item.title }}</strong>
          <span class="muted">{{ seconds(item.duration_ms) }} · {{ api.t(visibilityKey(item.visibility)) }}</span>
        </div>
      </article>
    </div>
  </section>
</template>

<style scoped>
.video-section { margin-bottom: 12px; }
.video-publish { margin-bottom: 12px; }
.video-publish h3 { font-size: 13px; margin: 0 0 8px; }
.video-publish-form { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
.video-publish-form input, .video-publish-form select {
  padding: 6px 8px; border-radius: var(--radius-sm); border: 1px solid var(--border-subtle);
  background: var(--bg-primary); color: var(--text-primary);
}
.video-section h2 { font-size: 15px; margin: 0 0 10px; }
.video-list { display: flex; flex-direction: column; gap: 8px; margin-bottom: 12px; }
.video-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 10px;
  border-radius: var(--radius-md);
  background: var(--bg-secondary);
}
.video-meta { display: flex; flex-direction: column; gap: 4px; font-size: 12px; }
.video-player-wrap { margin: 12px 0; }
.video-player-head { display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px; }
.video-player { width: 100%; max-height: 420px; border-radius: var(--radius-md); background: #000; }
</style>
