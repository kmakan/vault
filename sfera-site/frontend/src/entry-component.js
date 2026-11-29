import { createSSRApp } from 'vue'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { renderToString } from '@vue/server-renderer'
import ChannelView from './pages/ChannelView.vue'
import { postId } from './public-post.js'

const fixture = JSON.parse(readFileSync(new URL('../../../../sfera/crates/social-post/tests/fixtures/post-contract.json', import.meta.url), 'utf8'))
const expectedRef = createHash('sha256').update(fixture.canonical_post).digest('hex')
if (postId(fixture.post) !== expectedRef) throw new Error('SSR PostRef differs from canonical Rust JSON')

const base = {
  site: { locale: 'ru' },
  comments: {},
  channel: {
    channel: { id: 'accept-public', title: 'Тест', description: '' },
    catalog: {
      creator: 'aa:bb',
      plans: [{ plan: 'monthly', title: 'Месяц', kind: 'channel', months: 1, kopecks: 29900, currency: 'RUB' }],
      sig: 'catalog-sig',
    },
    posts: [
      { post: {
        v: 1, type: 'social_post',
        author: { fp: 'aa:bb', pub_key: 'test-key' }, ts: 1795850124, body: 'Подписанная публикация',
        media: [
          { blob_id: 'a'.repeat(64), mime: 'image/png', size: 12 },
          { blob_id: 'b'.repeat(64), mime: 'video/mp4', size: 24 },
          { blob_id: 'c'.repeat(64), mime: 'audio/ogg', size: 36 },
        ],
      }, sig: 'sig-1' },
    ],
  },
}

const signedHtml = await renderToString(createSSRApp(ChannelView, { state: base }))
base.comments[postId(base.channel.posts[0].post)] = {
  comments: [{ comment: { id: 'comment-1', ts: 1795850125, body: 'Комментарий читателя' } }],
}
const commentedHtml = await renderToString(createSSRApp(ChannelView, { state: base }))
if (!commentedHtml.includes('Комментарий читателя')) {
  throw new Error('Public comment was not rendered')
}
if (!signedHtml.includes('Подписанная публикация') || !signedHtml.includes('2026-')
  || !signedHtml.includes(`/api/v1/public/media/${'a'.repeat(64)}/`)
  || !signedHtml.includes('<video')
  || !signedHtml.includes('<audio')
  || !signedHtml.includes('preload="metadata"')) {
  throw new Error(`SignedPost was not rendered correctly: ${signedHtml}`)
}
if (!signedHtml.includes('Тарифы подписки') || !signedHtml.includes('299.00 RUB')
  || !signedHtml.includes('Цены подписаны автором')) {
  throw new Error(`Signed creator catalog was not rendered: ${signedHtml}`)
}

const flat = structuredClone(base)
flat.comments = {}
flat.channel.posts = [{ id: 'post-2', ts: 1795850124, body: 'Плоская публикация' }]
const flatHtml = await renderToString(createSSRApp(ChannelView, { state: flat }))
if (!flatHtml.includes('Плоская публикация') || !flatHtml.includes('2026-')) {
  throw new Error(`Flattened post was not rendered correctly: ${flatHtml}`)
}
console.log('Channel SSR signed + flattened DTO: OK')
