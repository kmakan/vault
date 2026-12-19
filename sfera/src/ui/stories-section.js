// Контроллер секции историй Sfera (TTL/подпись/доставка — в Rust).
import { ref, onMounted } from 'vue';

export function createStoriesSectionController(props) {
// Модуль «Истории 24 ч» (P5): только вызовы api.*, вся логика подписи/TTL/доставки — Rust.
const storyText = ref('');
const storyBusy = ref(false);
const storyStatus = ref('');
const feed = ref([]);
async function loadStories() {
  try { feed.value = (await props.api.storiesFeed()) ?? []; } catch { feed.value = []; }
}
async function publishStory() {
  if (storyBusy.value || !storyText.value.trim()) return;
  storyBusy.value = true; storyStatus.value = '';
  try {
    const res = await props.api.publishStory(storyText.value);
    storyText.value = '';
    storyStatus.value = props.api.t('profile_story_published') + ' (' + (res?.sealed ?? 0) + ')';
    await loadStories();
  } catch (e) {
    storyStatus.value = props.api.t('profile_story_fail') + ': ' + (e?.message ?? e);
  }
  storyBusy.value = false;
}
onMounted(loadStories);

  return {
    storyText,
    storyBusy,
    storyStatus,
    feed,
    loadStories,
    publishStory
  };
}
