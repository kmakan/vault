// Контроллер экрана ленты Sfera: жалобы/блокировка, избранное, фильтр и медиа.
// Подписи и структура записей приходят из Rust.
import { computed, ref, watch, onMounted } from 'vue';

export function createFeedViewController(props) {
// Лента: только отрисовка записей, которые собрал `social-feed`.


const kinds = ref({});
// Результат жалобы: держим рядом с лентой, а не в глобальной ошибке —
// иначе сообщение «отправлено» выглядело бы как сбой приложения.
const reportNote = ref('');

async function report(entry) {
  reportNote.value = '';
  if (!window.confirm(props.api.t('report_confirm'))) return;
  const ok = await props.api.reportContent(entry);
  reportNote.value = ok
    ? props.api.t('report_sent')
    : props.api.t('report_failed', { reason: props.state.error || '—' });
}
// Блокировка автора: пост уходит из ленты и не вернётся после перезапуска —
// это требование магазинов к приложениям с пользовательским контентом.
async function block(entry) {
  reportNote.value = '';
  const fp = entry?.post?.post?.author?.fp;
  if (!fp) return;
  if (!window.confirm(props.api.t('block_confirm'))) return;
  try {
    await props.api.blockAuthor(fp);
    reportNote.value = props.api.t('block_done');
    await props.api.loadFeed();
  } catch (e) {
    reportNote.value = props.api.t('block_failed', { reason: e?.message ?? e });
  }
}
const mediaStatus = ref('');
// Избранное (закладки): множество id, хранит и проверяет Rust.
const saved = ref(new Set());
onMounted(async () => {
  try { saved.value = new Set((await props.api.savedPosts()) ?? []); } catch { saved.value = new Set(); }
});
async function toggleSaved(entry) {
  const id = entry?.id;
  if (!id) return;
  const has = saved.value.has(id);
  const next = new Set(saved.value);
  try {
    if (has) { await props.api.unsavePost(id); next.delete(id); }
    else { await props.api.savePost(id); next.add(id); }
    saved.value = next;
  } catch (e) {
    reportNote.value = props.api.t('saved_fail') + ': ' + (e?.message ?? e);
  }
}
// Фильтр по сфере — локальное состояние экрана; какие сферы есть, знает Rust.
const filter = ref('all');

// Плашка «обновлено / в очереди». Без транспорта не обещаем доставку.
const syncText = computed(() => {
  const status = props.state.sync;
  const at = props.state.lastSyncAt
    ? new Date(props.state.lastSyncAt * 1000).toLocaleTimeString()
    : '—';
  if (!status) return props.api.t('feed_sync_unknown', { at });
  if (!status.has_transport) {
    return props.api.t('feed_sync_no_transport', { at, n: status.pending });
  }
  return props.api.t('feed_sync_queued', { at, n: status.pending });
});

const visible = computed(() => {
  const feed = props.state.feed ?? [];
  if (filter.value === 'all') return feed;
  if (filter.value === 'mine') return feed.filter((e) => e.is_mine === true);
  return feed.filter(
    (e) => e.audience_view?.kind === 'sphere' && e.audience_view.id === filter.value,
  );
});

// Структуру аудитории разобрал Rust (`audience_view`), здесь только подпись.
function audienceLabel(entry) {
  const view = entry.audience_view;
  if (!view) return '';
  switch (view.kind) {
    case 'all':
      return props.api.t('feed_audience_all');
    case 'sphere':
      return props.api.t('feed_audience_sphere', { id: view.id });
    case 'selected':
      return props.api.t('feed_audience_selected', { n: view.count });
    case 'except':
      return props.api.t('feed_audience_except', { n: view.count });
    default:
      return '';
  }
}

// Подписи типов — по ключам локалей; сам тип приходит из Rust.
const KIND_LABEL = {
  Image: 'media_image',
  Audio: 'media_audio',
  Video: 'media_video',
  Document: 'media_document',
};

async function loadKinds(feed) {
  const mimes = new Set();
  for (const entry of feed ?? []) {
    for (const m of entry.post?.post?.media ?? []) mimes.add(m.mime);
  }
  for (const mime of mimes) {
    if (kinds.value[mime]) continue;
    try {
      kinds.value[mime] = await props.api.mediaKind(mime);
    } catch {
      // Тип не угадываем: без ответа Rust останется честный «Файл».
    }
  }
}

watch(() => props.state.feed, loadKinds, { immediate: true });

function kindLabel(mime) {
  const key = KIND_LABEL[kinds.value[mime]];
  return key ? props.api.t(key) : props.api.t('media_document');
}

async function openMedia(m) {
  mediaStatus.value = '';
  try {
    await props.api.openFile(m.blob_id);
  } catch (e) {
    mediaStatus.value = props.api.t('storage_preview_fail') + ': ' + (e?.message ?? e);
  }
}

function when(ts) {
  return ts ? new Date(ts * 1000).toLocaleString() : '';
}

  return {
    kinds,
    reportNote,
    report,
    block,
    mediaStatus,
    saved,
    toggleSaved,
    filter,
    syncText,
    visible,
    audienceLabel,
    KIND_LABEL,
    loadKinds,
    kindLabel,
    openMedia,
    when
  };
}
