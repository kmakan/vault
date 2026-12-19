// Контроллер обсуждения поста Sfera: реакции и комментарии.
import { computed, ref } from 'vue';

export function createPostDiscussionController(props) {
// Только экран действий. Подпись, ID, версии, права и целевая аудитория —
// протокол Rust. Сводка реакций готовится в `social_discussion`, не здесь.

const body = ref('');
const parentId = ref(null);
const busy = ref(false);
const error = ref('');
const discussion = computed(() => props.state.discussions?.[props.post.id] ?? { comments: [], reactions: [] });
const comments = computed(() => discussion.value.comments ?? []);
const reactions = computed(() => discussion.value.reactions ?? []);

function name(fp) {
  return props.state.profiles?.[fp]?.profile?.display_name || `${fp.slice(0, 12)}…`;
}
function hasReacted(reaction) {
  return reaction.authors?.includes(props.state.identity?.fp);
}
async function react(reaction) {
  if (busy.value) return;
  busy.value = true;
  error.value = '';
  try {
    await props.api.reactToPost(props.post.id, reaction.emoji, hasReacted(reaction));
  } catch (e) {
    error.value = String(e?.message ?? e);
  } finally {
    busy.value = false;
  }
}
async function send() {
  if (!body.value.trim() || busy.value) return;
  busy.value = true;
  error.value = '';
  try {
    await props.api.commentOnPost(props.post.id, body.value, parentId.value);
    body.value = '';
    parentId.value = null;
  } catch (e) {
    error.value = String(e?.message ?? e);
  } finally {
    busy.value = false;
  }
}

  return {
    body,
    parentId,
    busy,
    error,
    discussion,
    comments,
    reactions,
    name,
    hasReacted,
    react,
    send
  };
}
