<template>
  <div class="stories-section">
    <h3>{{ api.t('profile_story_title') }}</h3>
    <label class="field">
      <input v-model="storyText" class="text-input" maxlength="300" :placeholder="api.t('profile_story_placeholder')" />
    </label>
    <button class="ghost" :disabled="storyBusy || !storyText.trim()" @click="publishStory">
      {{ api.t('profile_story_btn') }}
    </button>
    <p v-if="storyStatus" class="muted">{{ storyStatus }}</p>
    <ul v-if="feed.length" class="story-feed">
      <li v-for="(st, i) in feed" :key="i">
        <b>{{ st.story?.author?.fp?.slice(0, 8) }}</b>: {{ st.story?.text }}
      </li>
    </ul>
  </div>
</template>

<script setup>
import { ref, onMounted } from 'vue';
// Модуль «Истории 24 ч» (P5): только вызовы api.*, вся логика подписи/TTL/доставки — Rust.
const props = defineProps({ api: { type: Object, required: true } });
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
</script>
