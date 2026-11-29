import { createSSRApp } from 'vue'
import { renderToString } from '@vue/server-renderer'
import ChannelView from './pages/ChannelView.vue'

const base = {
  site: { locale: 'ru' },
  channel: {
    channel: { id: 'accept-public', title: 'Тест', description: '' },
    posts: [
      { post: {
        id: 'post-1', ts: 1795850124, body: 'Подписанная публикация',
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
if (!signedHtml.includes('Подписанная публикация') || !signedHtml.includes('2026-')
  || !signedHtml.includes(`/api/v1/public/media/${'a'.repeat(64)}/`)
  || !signedHtml.includes('<video')
  || !signedHtml.includes('<audio')
  || !signedHtml.includes('preload="metadata"')) {
  throw new Error(`SignedPost was not rendered correctly: ${signedHtml}`)
}

const flat = structuredClone(base)
flat.channel.posts = [{ id: 'post-2', ts: 1795850124, body: 'Плоская публикация' }]
const flatHtml = await renderToString(createSSRApp(ChannelView, { state: flat }))
if (!flatHtml.includes('Плоская публикация') || !flatHtml.includes('2026-')) {
  throw new Error(`Flattened post was not rendered correctly: ${flatHtml}`)
}
console.log('Channel SSR signed + flattened DTO: OK')
