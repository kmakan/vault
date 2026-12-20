// Sfera UI: адаптер плеера видео. Только вызовы Rust-команд и отображение
// состояния; ключи и права решает Rust.
import { ref } from 'vue';

export function createVideoPlayerController({ api, playing }) {
  const playerError = ref('');

  function reset() {
    playerError.value = '';
  }

  function onError() {
    playerError.value = api.t('video_play_error');
  }

  function seekStart(event) {
    const el = event?.target;
    const ms = Number(playing()?.start_ms) || 0;
    if (el && ms > 0 && Number.isFinite(el.duration) && ms / 1000 < el.duration) {
      el.currentTime = ms / 1000;
    }
  }

  async function savePosition(event) {
    const el = event?.target;
    const videoId = playing()?.video_id;
    if (!el || !videoId) return;
    try {
      await api.videoPositionSet(videoId, Math.floor((Number(el.currentTime) || 0) * 1000));
    } catch (_) {}
  }

  return { playerError, reset, onError, seekStart, savePosition };
}
