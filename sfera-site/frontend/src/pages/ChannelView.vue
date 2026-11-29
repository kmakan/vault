<script setup>
import { computed } from 'vue'
import { postId } from '../public-post.js'

const props = defineProps({ state: { type: Object, required: true } })
const isEn = computed(() => props.state.site?.locale === 'en')
const channel = computed(() => props.state.channel?.channel ?? {})
const plans = computed(() => props.state.channel?.catalog?.plans ?? [])
const posts = computed(() => (props.state.channel?.posts ?? []).map((signed) => ({
  ...signed.post,
  sig: signed.sig ?? signed.post?.sig,
  ref_id: signed.post ? postId(signed.post) : null,
  // Legacy flattened fixtures and older proxies are still accepted.
  ...(signed.post ? {} : signed),
})))

function when(ts) {
  if (!Number.isFinite(ts)) return ''
  return new Intl.DateTimeFormat(isEn.value ? 'en' : 'ru', {
    dateStyle: 'medium',
    timeStyle: 'short',
  }).format(new Date(ts * 1000))
}

function comments(postId) {
  return props.state.comments?.[postId]?.comments ?? []
}

function isoDate(ts) {
  return Number.isFinite(ts) ? new Date(ts * 1000).toISOString() : undefined
}

function price(plan) {
  return `${(plan.kopecks / 100).toFixed(2)} ${plan.currency}`
}
</script>

<template>
  <main class="content-page">
    <div class="container">
      <p><a href="/sfera/channels">{{ isEn ? 'Public channels' : 'Публичные каналы' }}</a></p>
      <h1>{{ channel.title }}</h1>
      <p v-if="channel.description" class="lead">{{ channel.description }}</p>
      <p class="muted">@{{ channel.id }}</p>

      <section v-if="plans.length" class="card channel-plans" aria-label="Subscription plans">
        <h2>{{ isEn ? 'Subscription plans' : 'Тарифы подписки' }}</h2>
        <ul>
          <li v-for="plan in plans" :key="`${plan.plan}:${plan.months}`">
            <strong>{{ plan.title || plan.plan }}</strong>
            — {{ plan.months }} {{ isEn ? 'mo.' : 'мес.' }}
            — {{ price(plan) }}
          </li>
        </ul>
        <p class="muted plan-note">
          {{ isEn
            ? 'Prices are signed by the author and verified by the public vitrine.'
            : 'Цены подписаны автором и проверены публичной витриной.' }}
        </p>
      </section>

      <section class="channel-feed" aria-label="Posts">
        <article v-for="post in posts" :key="post.sig || post.id" class="card public-post">
          <time class="muted" :datetime="isoDate(post.ts)">{{ when(post.ts) }}</time>
          <p class="post-body">{{ post.body }}</p>
          <div v-for="media in post.media ?? []" :key="media.blob_id" class="public-media">
            <img
              v-if="media.mime?.startsWith('image/')"
              :src="`/api/v1/public/media/${media.blob_id}/`"
              :alt="media.mime"
              loading="lazy"
            />
            <audio
              v-else-if="media.mime?.startsWith('audio/')"
              :src="`/api/v1/public/media/${media.blob_id}/`"
              controls
              preload="metadata"
            />
            <video
              v-else-if="media.mime?.startsWith('video/')"
              :src="`/api/v1/public/media/${media.blob_id}/`"
              controls
              playsinline
              preload="metadata"
            />
            <a
              :href="`/api/v1/public/media/${media.blob_id}/`"
              target="_blank"
              rel="noopener noreferrer"
            >{{ isEn ? 'Open file' : 'Открыть файл' }}</a>
          </div>
          <section v-if="comments(post.ref_id).length" class="public-comments">
            <article v-for="comment in comments(post.ref_id)" :key="comment.comment.id" class="card public-comment">
              <time class="muted" :datetime="isoDate(comment.comment.ts)">{{ when(comment.comment.ts) }}</time>
              <p class="post-body">{{ comment.comment.body }}</p>
            </article>
          </section>
        </article>
        <p v-if="!posts.length" class="card">
          {{ isEn ? 'There are no posts in this channel yet.' : 'В этом канале пока нет постов.' }}
        </p>
      </section>
      <p class="muted signature-note">
        {{ isEn
          ? 'The channel manifest and every post are signed by the author and verified by the public vitrine.'
          : 'Манифест канала и каждый пост подписаны автором и проверены публичной витриной.' }}
      </p>
    </div>
  </main>
</template>

<style scoped>
.channel-feed { display: grid; gap: 16px; margin: 24px 0; }
.public-post { overflow-wrap: anywhere; }
.post-body { white-space: pre-wrap; line-height: 1.65; }
.public-media { display: grid; gap: 8px; margin-top: 12px; }
.public-media img { max-width: 100%; max-height: 640px; object-fit: contain; }
.public-media video { width: 100%; max-height: 640px; }
.public-media audio { width: 100%; }
.public-comments { display: grid; gap: 10px; margin-top: 14px; }
.public-comment { padding: 12px; }
.signature-note { font-size: 0.9rem; }
.channel-plans { margin: 20px 0; }
.channel-plans h2 { font-size: 1.1rem; margin: 0 0 8px; }
.channel-plans ul { margin: 0; padding-left: 18px; display: grid; gap: 4px; }
.plan-note { font-size: 0.9rem; margin-bottom: 0; }
</style>
