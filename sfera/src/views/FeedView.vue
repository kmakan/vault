<script setup>
// Лента: только отрисовка записей, которые собрал `social-feed`.
import PostDiscussion from '../components/PostDiscussion.vue';
import { createFeedViewController } from '../ui/feed-view.js';

const props = defineProps({ state: Object, api: Object });
const {
  kinds, reportNote, report, block, mediaStatus, saved, toggleSaved, filter,
  syncText, visible, audienceLabel, KIND_LABEL, loadKinds, kindLabel, openMedia, when,
} = createFeedViewController(props);
</script>

<template>
  <section class="page">
    <header class="page-head">
      <h1>{{ api.t('nav_feed') }}</h1>
      <span class="badge">{{ visible.length }}</span>
    </header>

    <p class="muted sync">{{ syncText }}</p>

    <div v-if="state.audiences.length" class="filters">
      <button type="button" class="chip-btn" :class="{ on: filter === 'all' }"
              @click="filter = 'all'">{{ api.t('feed_filter_all') }}</button>
      <button type="button" class="chip-btn" :class="{ on: filter === 'mine' }"
              @click="filter = 'mine'">{{ api.t('feed_filter_mine') }}</button>
      <button v-for="a in state.audiences" :key="a.id" type="button" class="chip-btn"
              :class="{ on: filter === a.id }" @click="filter = a.id">{{ a.id }}</button>
    </div>

    <p v-if="state.error" class="error">{{ state.error }}</p>
    <p v-if="reportNote" class="muted">{{ reportNote }}</p>
    <p v-if="mediaStatus" class="error">{{ mediaStatus }}</p>

    <div v-if="!visible.length" class="empty">{{ api.t('feed_empty') }}</div>

    <article v-for="entry in visible" :key="entry.id" class="card post">
      <div class="post-head">
        <span class="fp">{{ entry.post?.post?.author?.fp }}</span>
        <span class="muted audience">{{ audienceLabel(entry) }}</span>
        <time class="muted">{{ when(entry.post?.post?.ts) }}</time>
        <button type="button" class="report-btn" :title="api.t('report_action')"
                @click="report(entry)">{{ api.t('report_action') }}</button>
        <button type="button" class="report-btn" :title="api.t('block_action')"
                @click="block(entry)">{{ api.t('block_action') }}</button>
        <button type="button" class="report-btn" :title="saved.has(entry.id) ? api.t('feed_unsave_post') : api.t('feed_save_post')"
                @click="toggleSaved(entry)">{{ saved.has(entry.id) ? '★' : '☆' }}</button>
      </div>
      <p class="post-body">{{ entry.post?.post?.body }}</p>
      <div v-if="entry.post?.post?.media?.length" class="media-row">
        <button v-for="m in entry.post.post.media" :key="m.blob_id" type="button"
                class="media-btn" @click="openMedia(m)">
          <img v-if="state.thumbs[m.blob_id]" class="media-thumb"
               :src="state.thumbs[m.blob_id]" alt="" />
          <span>{{ kindLabel(m.mime) }} · {{ m.size }} B</span>
        </button>
      </div>
      <PostDiscussion :post="entry" :state="state" :api="api" />
    </article>
  </section>
</template>

<style scoped>
.sync {
  margin: 0 0 10px;
  font-size: 12px;
}
.filters {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-bottom: 12px;
}
.chip-btn {
  border: 1px solid var(--border-subtle);
  background: transparent;
  color: var(--text-primary);
  border-radius: 999px;
  padding: 4px 12px;
  cursor: pointer;
  font: inherit;
  font-size: 12px;
}
.chip-btn.on {
  border-color: var(--accent-primary);
  background: var(--bg-secondary);
}
.post-head {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 6px 12px;
}
.post-head .audience { margin-right: auto; }
.post-body {
  margin: 10px 0 0;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  line-height: 1.5;
}
.media-row {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 10px;
}
.media-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  border: 1px solid var(--border-subtle);
  background: var(--bg-secondary);
  color: var(--text-primary);
  border-radius: var(--radius-sm);
  padding: 6px 10px;
  cursor: pointer;
  font: inherit;
  font-size: 12px;
}
.media-thumb {
  width: 40px;
  height: 40px;
  object-fit: cover;
  border-radius: var(--radius-sm);
}
.media-btn:hover {
  border-color: var(--accent-primary);
}
</style>
