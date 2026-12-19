<script setup>
// Платные каналы: автор выдаёт доступ, подписчик принимает пакет.
// Ключи эпохи, подписи и расшифровка живут в Rust; здесь только вызовы.
import { createPaidChannelsController } from '../ui/paid-channels.js';

const props = defineProps({ state: Object, api: Object });
const {
  selected, channelId, channelTitle, subscriberFp, grantSubject, grantPlan, grantMonths,
  postBody, bundleText, deliveryStatus, importText, busy, channels, current, posts, orders,
  inbox, peers, fail, run, openChannel, createChannel, addSubscriber, removeSubscriber,
  publish, grant, grantByOrder, importBundle, openInboxPost, openedBody, when, price,
  until, grantFor,
} = createPaidChannelsController(props);
</script>

<template>
  <section class="paid-channels">
    <h2>{{ api.t('paid_title') }}</h2>
    <p class="muted">{{ api.t('paid_hint') }}</p>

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
          <span class="muted">@{{ channel.id }} · {{ channel.subscribers }}</span>
        </button>
        <p v-if="!channels.length" class="muted">{{ api.t('paid_empty') }}</p>

        <form class="card channel-form" @submit.prevent="createChannel">
          <h3>{{ api.t('paid_create') }}</h3>
          <input v-model="channelId" :placeholder="api.t('paid_id')" required />
          <input v-model="channelTitle" :placeholder="api.t('paid_name')" required />
          <button type="submit" class="primary" :disabled="busy">{{ api.t('paid_create') }}</button>
        </form>
      </div>

      <div v-if="current" class="channel-feed">
        <h3>{{ current.channel.title }}</h3>
        <p class="muted">
          {{ api.t('paid_epoch') }} {{ current.channel.epoch }}
          · {{ api.t('paid_subscribers') }} {{ current.channel.subscribers }}
        </p>

        <section class="card channel-form">
          <h3>{{ api.t('paid_members') }}</h3>
          <ul class="member-list">
            <li v-for="fp in current.members" :key="fp">
              <code>{{ fp }}</code>
              <span v-if="grantFor(fp)" class="muted">
                · {{ api.t('paid_until') }} {{ until(grantFor(fp).period_end) }}
              </span>
              <span v-else class="muted">· {{ api.t('paid_no_grant') }}</span>
              <button
                v-if="fp !== current.channel.creator"
                type="button"
                class="secondary"
                :disabled="busy"
                @click="removeSubscriber(fp)"
              >{{ api.t('paid_remove') }}</button>
            </li>
          </ul>
          <select v-model="subscriberFp">
            <option value="">{{ api.t('paid_subscriber_fp') }}</option>
            <option v-for="peer in peers" :key="peer.fp" :value="peer.fp">{{ peer.fp }}</option>
          </select>
          <button type="button" class="secondary" :disabled="busy || !subscriberFp" @click="addSubscriber">
            {{ api.t('paid_add') }}
          </button>
        </section>

        <section class="card channel-form">
          <h3>{{ api.t('paid_orders_title') }}</h3>
          <p class="muted">{{ api.t('paid_orders_hint') }}</p>
          <p v-if="!orders.length" class="muted">{{ api.t('paid_orders_empty') }}</p>
          <ul v-else class="order-list">
            <li v-for="order in orders" :key="order.order_id">
              <code>{{ order.order_id }}</code>
              <span v-if="order.amount_kopecks != null" class="muted">
                · {{ price(order.amount_kopecks) }}
              </span>
              <button
                type="button"
                class="primary"
                :disabled="busy"
                @click="grantByOrder(order.order_id)"
              >{{ api.t('paid_order_grant') }}</button>
            </li>
          </ul>
        </section>

        <form class="card channel-form" @submit.prevent="grant">
          <h3>{{ api.t('paid_grant') }}</h3>
          <p class="muted">{{ api.t('paid_grant_hint') }}</p>
          <select v-model="grantSubject" required>
            <option value="">{{ api.t('paid_subscriber_fp') }}</option>
            <option v-for="peer in peers" :key="peer.fp" :value="peer.fp">{{ peer.fp }}</option>
          </select>
          <input v-model="grantPlan" :placeholder="api.t('paid_plan')" required />
          <input v-model="grantMonths" type="number" min="1" max="36" :placeholder="api.t('paid_months')" required />
          <p class="muted">{{ api.t('paid_renew_hint') }}</p>
          <button type="submit" class="primary" :disabled="busy || !grantSubject">{{ api.t('paid_grant_action') }}</button>
          <template v-if="bundleText">
            <p class="muted">{{ deliveryStatus }}</p>
            <p class="muted">{{ api.t('paid_bundle_ready') }}</p>
            <textarea :value="bundleText" rows="6" readonly @focus="$event.target.select()" />
          </template>
        </form>

        <form class="card channel-form" @submit.prevent="publish">
          <h3>{{ api.t('paid_publish') }}</h3>
          <textarea v-model="postBody" :placeholder="api.t('paid_post_placeholder')" rows="3" required />
          <button type="submit" class="primary" :disabled="busy">{{ api.t('paid_publish') }}</button>
        </form>

        <article v-for="post in posts" :key="post.id" class="card post">
          <time class="muted">{{ when(post.ts) }} · {{ api.t('paid_epoch') }} {{ post.epoch }}</time>
          <p class="post-body">{{ post.body }}</p>
        </article>
        <p v-if="!posts.length" class="muted">{{ api.t('paid_posts_empty') }}</p>
      </div>
    </div>

    <section class="card channel-form inbox">
      <h2>{{ api.t('paid_inbox') }}</h2>
      <p class="muted">{{ api.t('paid_inbox_hint') }}</p>
      <textarea v-model="importText" :placeholder="api.t('paid_import_placeholder')" rows="5" />
      <button type="button" class="primary" :disabled="busy || !importText.trim()" @click="importBundle">
        {{ api.t('paid_import_action') }}
      </button>
      <p v-if="!inbox.length" class="muted">{{ api.t('paid_no_inbox') }}</p>
      <article v-for="channel in inbox" :key="channel.id" class="card">
        <strong>{{ channel.title }}</strong>
        <p class="muted">
          @{{ channel.id }} · {{ api.t(`paid_status_${channel.status}`) }} {{ until(channel.expires_at) }}
        </p>
        <p v-if="!channel.posts.length" class="muted">{{ api.t('paid_no_posts') }}</p>
        <div v-for="post in channel.posts" :key="post.id" class="inbox-post">
          <time class="muted">{{ when(post.ts) }}</time>
          <p v-if="openedBody(channel.id, post.id)" class="post-body">{{ openedBody(channel.id, post.id) }}</p>
          <button
            v-else
            type="button"
            class="secondary"
            :disabled="busy"
            @click="openInboxPost(channel, post)"
          >{{ api.t('paid_open_post') }}</button>
        </div>
      </article>
    </section>
  </section>
</template>

<style scoped>
.paid-channels { margin-top: 24px; }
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
.channel-form input, .channel-form textarea, .channel-form select {
  width: 100%;
  box-sizing: border-box;
}
.channel-feed { display: flex; flex-direction: column; gap: 10px; }
.member-list { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
.member-list li { display: flex; justify-content: space-between; align-items: center; gap: 8px; }
.member-list code { overflow-wrap: anywhere; }
.order-list { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
.order-list li { display: flex; justify-content: space-between; align-items: center; gap: 8px; flex-wrap: wrap; }
.order-list code { overflow-wrap: anywhere; }
.post-body { white-space: pre-wrap; overflow-wrap: anywhere; }
.inbox { margin-top: 16px; }
.inbox-post { display: grid; gap: 6px; padding: 8px 0; }
@media (max-width: 720px) {
  .channel-layout { grid-template-columns: 1fr; }
}
</style>
