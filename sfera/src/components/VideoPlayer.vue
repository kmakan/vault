<script setup>
// Плеер видео: нативный <video> по URL из Rust (прогрессивный MP4),
// продолжение с сохранённой позиции и локализованная ошибка.
import { createVideoPlayerController } from '../ui/video-player.js';

const props = defineProps({ playing: Object, api: Object });
const emit = defineEmits(['close']);
const { playerError, onError, seekStart, savePosition, onEnded } =
  createVideoPlayerController({ api: props.api, playing: () => props.playing });
</script>

<template>
  <div class="video-player-wrap">
    <div class="video-player-head">
      <strong>{{ playing.title }}</strong>
      <button type="button" @click="emit('close')">{{ api.t('video_close') }}</button>
    </div>
    <video
      class="video-player"
      :src="playing.url"
      controls
      playsinline
      @loadedmetadata="seekStart"
      @pause="savePosition"
      @ended="onEnded"
      @error="onError"
    ></video>
    <p v-if="playerError" class="error">{{ playerError }}</p>
  </div>
</template>

<style scoped>
.video-player-wrap { margin: 12px 0; }
.video-player-head { display: flex; justify-content: space-between; align-items: center; margin-bottom: 6px; gap: 8px; }
.video-player { width: 100%; max-height: 420px; border-radius: var(--radius-sm, 12px); background: #000; }
.error { color: #f87171; }
</style>
