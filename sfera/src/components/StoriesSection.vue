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
// Модуль «Истории 24 ч»: только вызовы api.*, логика в Rust.
import { createStoriesSectionController } from '../ui/stories-section.js';

const props = defineProps({ api: { type: Object, required: true } });
const { storyText, storyBusy, storyStatus, feed, loadStories, publishStory } =
  createStoriesSectionController(props);
</script>
