<script setup>
// Публичные каналы: список и лента приходят из Rust (social-public),
// UI не проверяет подписи и не решает права.
import PaidChannels from '../components/PaidChannels.vue';
import { createChannelsViewController } from '../ui/channels-view.js';

const props = defineProps({ state: Object, api: Object });
const {
  selected, channelId, channelTitle, channelDescription, editTitle, editDescription,
  postBody, attachment, commentDrafts, planDrafts, relayUrl, relayToken, busy,
  channels, publicAccounts, current, openChannel, addPlan, removePlan, savePlans,
  clearPlans, price, saveProfile, createChannel, attachPublicMedia, publish,
  syncChannel, comment, comments, mediaUrl, when,
} = createChannelsViewController(props);
</script>

<template>
  <section class="view channels-view">
    <h2>{{ api.t('channels_title') }}</h2>
    <div v-if="publicAccounts.length" class="card">
      <h3>{{ api.t('public_accounts_title') }}</h3>
      <ul class="accounts-list">
        <li v-for="acc in publicAccounts" :key="acc.fp">
          <strong>{{ acc.display_name || acc.fp }}</strong>
          <span v-if="acc.username" class="muted">@{{ acc.username }}</span>
          <span class="chip">{{ api.t('account_public_badge') }}</span>
        </li>
      </ul>
    </div>
    <p class="muted">{{ api.t('channels_hint') }}</p>
    <p v-if="state.error" class="error" role="alert">{{ state.error }}</p>

    <div class="channel-layout">
      <div class="channel-list">
        <button
          v-for="channel in channels"
          :key="channel.id"
          type="button"
          class="card channel-card"
          :class="{ active: selected === channel.id }"
          @click="openChannel(channel.id)"
        >
          <strong>{{ channel.title }}</strong>
          <span class="muted">@{{ channel.id }} · {{ channel.posts }}</span>
        </button>
        <p v-if="!channels.length" class="muted">{{ api.t('channels_empty') }}</p>

        <form class="card channel-form" @submit.prevent="createChannel">
          <h3>{{ api.t('channels_create') }}</h3>
          <input v-model="channelId" :placeholder="api.t('channels_id')" required />
          <input v-model="channelTitle" :placeholder="api.t('channels_name')" required />
          <textarea v-model="channelDescription" :placeholder="api.t('channels_description')" rows="2" />
          <button type="submit" class="primary" :disabled="busy">{{ api.t('channels_create') }}</button>
        </form>
      </div>

      <div v-if="current" class="channel-feed">
        <h3>{{ current.channel.title }}</h3>
        <p v-if="current.channel.description" class="muted">{{ current.channel.description }}</p>
        <article v-for="post in current.posts" :key="post.id" class="card post">
          <time class="muted">{{ when(post.ts) }}</time>
          <p class="post-body">{{ post.body }}</p>
          <div v-for="media in post.media ?? []" :key="media.blob_id" class="public-media">
            <img v-if="media.mime?.startsWith('image/')" :src="mediaUrl(media.blob_id)" :alt="media.mime" loading="lazy" />
            <audio
              v-else-if="media.mime?.startsWith('audio/')"
              :src="mediaUrl(media.blob_id)"
              controls
              preload="metadata"
            />
            <video
              v-else-if="media.mime?.startsWith('video/')"
              :src="mediaUrl(media.blob_id)"
              controls
              playsinline
              preload="metadata"
            />
            <a :href="mediaUrl(media.blob_id)" target="_blank" rel="noopener noreferrer">{{ api.t('channels_media_open') }}</a>
          </div>
          <section class="public-comments">
            <p v-for="item in comments(post.id)" :key="item.comment.id" class="card comment">
              <small class="muted">{{ when(item.comment.ts) }}</small>
              {{ item.comment.body }}
            </p>
            <p v-if="!comments(post.id).length" class="muted">{{ api.t('channels_no_comments') }}</p>
            <form class="comment-form" @submit.prevent="comment(post)">
              <textarea v-model="commentDrafts[post.id]" :placeholder="api.t('channels_comment_placeholder')" rows="2" required />
              <button type="submit" class="secondary" :disabled="busy">{{ api.t('channels_comment') }}</button>
            </form>
          </section>
        </article>
        <p v-if="!current.posts.length" class="muted">{{ api.t('channels_no_posts') }}</p>

        <form class="card channel-form" @submit.prevent="saveProfile">
          <h3>{{ api.t('channels_edit') }}</h3>
          <input v-model="editTitle" :placeholder="api.t('channels_name')" required />
          <textarea v-model="editDescription" :placeholder="api.t('channels_description')" rows="2" />
          <button type="submit" class="secondary" :disabled="busy">{{ api.t('channels_save') }}</button>
        </form>

        <form class="card channel-form" @submit.prevent="savePlans">
          <h3>{{ api.t('channels_plans') }}</h3>
          <p class="muted">{{ api.t('channels_plans_hint') }}</p>
          <p v-if="!current.catalog?.plans?.length" class="muted">{{ api.t('channels_plans_empty') }}</p>
          <ul v-else class="plan-list">
            <li v-for="plan in current.catalog.plans" :key="`${plan.plan}:${plan.months}`">
              <strong>{{ plan.title || plan.plan }}</strong>
              · {{ plan.months }} {{ api.t('channels_plan_months') }}
              · {{ price(plan.kopecks, plan.currency) }}
            </li>
          </ul>
          <div v-for="(plan, index) in planDrafts" :key="index" class="plan-row">
            <input v-model="plan.plan" :placeholder="api.t('channels_plan_id')" required />
            <input v-model="plan.title" :placeholder="api.t('channels_plan_title')" />
            <input v-model="plan.months" type="number" min="1" :placeholder="api.t('channels_plan_months')" required />
            <input v-model="plan.amount" inputmode="decimal" :placeholder="api.t('channels_plan_amount')" required />
            <button type="button" class="secondary" @click="removePlan(index)">{{ api.t('channels_plan_remove') }}</button>
          </div>
          <button type="button" class="secondary" :disabled="busy" @click="addPlan">{{ api.t('channels_plan_add') }}</button>
          <button type="submit" class="primary" :disabled="busy || !planDrafts.length">{{ api.t('channels_plan_save') }}</button>
          <button v-if="current.catalog" type="button" class="secondary" :disabled="busy" @click="clearPlans">
            {{ api.t('channels_plan_clear') }}
          </button>
        </form>

        <form class="card channel-form" @submit.prevent="publish">
          <textarea v-model="postBody" :placeholder="api.t('channels_post_placeholder')" rows="3" required />
          <label>{{ api.t('channels_media') }}
            <input type="file" accept="image/*,video/*,audio/*" :disabled="busy" @change="attachPublicMedia" />
          </label>
          <p v-if="attachment" class="muted">{{ api.t('channels_media_attached', attachment) }}</p>
          <button type="submit" class="primary" :disabled="busy">{{ api.t('channels_publish') }}</button>
        </form>

        <form class="card channel-form" @submit.prevent="syncChannel">
          <h3>{{ api.t('channels_sync') }}</h3>
          <input v-model="relayUrl" type="url" :placeholder="api.t('channels_relay_url')" required />
          <input v-model="relayToken" type="password" :placeholder="api.t('channels_relay_token')" required autocomplete="off" />
          <button type="submit" class="secondary" :disabled="busy">{{ api.t('channels_sync') }}</button>
          <p v-if="state.publicSyncReports[selected]" class="muted">
            {{ api.t('channels_sync_result', state.publicSyncReports[selected]) }}
          </p>
        </form>
      </div>
    </div>

    <PaidChannels :state="state" :api="api" />
  </section>
</template>

<style scoped>
.channel-layout {
  display: grid;
  grid-template-columns: minmax(200px, 280px) 1fr;
  gap: 16px;
}
.channel-list { display: flex; flex-direction: column; gap: 8px; }
.channel-card {
  text-align: left;
  cursor: pointer;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.channel-card.active { border-color: var(--accent-primary); }
.channel-form { display: flex; flex-direction: column; gap: 8px; }
.channel-form input, .channel-form textarea {
  width: 100%;
  box-sizing: border-box;
}
.channel-feed { display: flex; flex-direction: column; gap: 10px; }
.post-body { white-space: pre-wrap; overflow-wrap: anywhere; }
.public-media { display: grid; gap: 8px; }
.public-media img { max-width: 100%; max-height: 480px; object-fit: contain; }
.public-media video { width: 100%; max-height: 480px; }
.public-media audio { width: 100%; }
.public-comments { margin-top: 12px; display: grid; gap: 8px; }
.comment { padding: 10px; white-space: pre-wrap; }
.comment-form { display: grid; gap: 8px; }
.plan-list { margin: 0; padding-left: 18px; display: grid; gap: 4px; }
.plan-row { display: grid; grid-template-columns: 1fr 1fr 90px 120px auto; gap: 8px; align-items: center; }
@media (max-width: 720px) {
  .channel-layout { grid-template-columns: 1fr; }
  .plan-row { grid-template-columns: 1fr 1fr; }
}
</style>
