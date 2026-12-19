// Sfera UI: контроллер раздела видео. Только вызовы Rust-команд и
// отображение DTO: права, ключи и формат плеера решает Rust.
import { ref } from 'vue';

export function createVideoSectionController({ api }) {
  const videos = ref([]);
  const inbox = ref([]);
  const playing = ref(null);
  const status = ref('');
  const busy = ref(false);

  async function loadVideos() {
    try {
      videos.value = await api.videoList();
    } catch (e) {
      status.value = api.t('video_load_fail') + ': ' + (e?.message ?? e);
    }
  }

  async function loadInbox() {
    try {
      inbox.value = await api.videoInbox();
    } catch (e) {
      status.value = api.t('video_load_fail') + ': ' + (e?.message ?? e);
    }
  }

  async function loadAll() {
    await Promise.all([loadVideos(), loadInbox()]);
  }

  async function play(videoId) {
    busy.value = true;
    status.value = '';
    try {
      playing.value = await api.videoPlay(videoId);
    } catch (e) {
      status.value = api.t('video_play_fail') + ': ' + (e?.message ?? e);
    } finally {
      busy.value = false;
    }
  }

  function closePlayer() {
    playing.value = null;
  }

  function visibilityKey(visibility) {
    return 'video_visibility_' + visibility;
  }

  function seconds(ms) {
    return Math.round((Number(ms) || 0) / 1000);
  }

  return {
    videos, inbox, playing, status, busy,
    loadVideos, loadInbox, loadAll, play, closePlayer, visibilityKey, seconds,
  };
}
