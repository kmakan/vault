import { sha256 } from 'js-sha256'

const enc = new TextEncoder()
const sort = (value) => {
  if (Array.isArray(value)) return value.map(sort)
  if (value && typeof value === 'object') {
    return Object.fromEntries(Object.keys(value).sort().map((key) => [key, sort(value[key])]))
  }
  return value
}

/** PostRef из social-discussion: SHA-256 канонического PostV1 без sig. */
export function postId(post) {
  if (!post?.v || !post.author) throw new Error('signed PostV1 required for comment target')
  return sha256(enc.encode(JSON.stringify(sort(post))))
}
