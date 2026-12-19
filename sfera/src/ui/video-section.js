// Sfera UI: контроллер раздела видео. Только вызовы Rust-команд и
// отображение DTO: права, ключи и формат плеера решает Rust.
import { computed, ref } from 'vue';

export function createVideoSectionController({ api, state = null }) {
  const videos = ref([]);
  const inbox = ref([]);
  const playing = ref(null);
  const status = ref('');
  const busy = ref(false);
  const selectedBlobId = ref('');
  const title = ref('');
  const visibility = ref('private');
  const publishing = ref(false);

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

  function visibilityKey(value) {
    return 'video_visibility_' + value;
  }

  const libraryVideos = computed(() =>
    (state?.library ?? []).filter((item) => item.kind === 'Video'));

  function seconds(ms) {
    return Math.round((Number(ms) || 0) / 1000);
  }

  async function publishFromLibrary() {
    if (publishing.value) return null;
    publishing.value = true;
    status.value = '';
    try {
      if (!selectedBlobId.value) throw new Error(api.t('video_publish_need_file'));
      if (!title.value.trim()) throw new Error(api.t('video_publish_need_title'));
      const result = await api.videoPublishFromLibrary(
        selectedBlobId.value, title.value.trim(), visibility.value,
      );
      selectedBlobId.value = '';
      title.value = '';
      status.value = api.t('video_published') + ': ' + result.video_id;
      await loadVideos();
      return result;
    } catch (e) {
      status.value = api.t('video_publish_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      publishing.value = false;
    }
  }

  return {
    videos, inbox, playing, status, busy, selectedBlobId, title, visibility, publishing,
    libraryVideos, loadVideos, loadInbox, loadAll, play, closePlayer, publishFromLibrary,
    visibilityKey, seconds,
  };
}
