// Контроллер экрана публичных каналов Sfera: список, посты, медиа, комментарии.
// Подписи/цены/права — в Rust; здесь только оркестрация UI.
import { computed, onMounted, ref } from 'vue';

export function createChannelsViewController(props) {
// Публичные каналы: список и лента приходят из Rust (social-public),
// UI не проверяет подписи и не решает права.


const selected = ref('');
const channelId = ref('');
const channelTitle = ref('');
const channelDescription = ref('');
const editTitle = ref('');
const editDescription = ref('');
const postBody = ref('');
const attachment = ref(null);
const commentDrafts = ref({});
const planDrafts = ref([]);
const relayUrl = ref('https://vault-msg.ru');
const relayToken = ref('');
const busy = ref(false);

const channels = computed(() => props.state.publicChannels ?? []);
// Открытые аккаунты (витрина social-public): только публичные представления.
const publicAccounts = computed(() => props.state.publicAccounts ?? []);
const current = computed(() => props.state.publicChannelViews?.[selected.value] ?? null);

onMounted(async () => {
  await props.api.loadPublicChannels();
});

async function openChannel(id) {
  selected.value = id;
  const view = await props.api.loadPublicChannel(id);
  editTitle.value = view.channel.title;
  editDescription.value = view.channel.description;
  planDrafts.value = (view.catalog?.plans ?? []).map((plan) => ({
    plan: plan.plan,
    title: plan.title,
    months: String(plan.months),
    amount: (plan.kopecks / 100).toFixed(2).replace(/\.00$/, ''),
  }));
  await Promise.all(view.posts.map((post) => props.api.loadPublicComments(id, post.id, relayUrl.value.trim()).catch(() => [])));
}

function addPlan() {
  planDrafts.value.push({ plan: '', title: '', months: '1', amount: '' });
}

function removePlan(index) {
  planDrafts.value.splice(index, 1);
}

async function savePlans() {
  if (busy.value || !selected.value || !planDrafts.value.length) return;
  busy.value = true;
  try {
    await props.api.setCreatorCatalog(selected.value, planDrafts.value.map((plan) => ({
      plan: plan.plan.trim(),
      title: plan.title.trim(),
      months: Number(plan.months),
      amount: String(plan.amount).trim(),
      currency: 'RUB',
    })));
    await openChannel(selected.value);
  } catch (error) {
    props.state.error = String(error?.message ?? error);
  } finally {
    busy.value = false;
  }
}

async function clearPlans() {
  if (busy.value || !selected.value) return;
  busy.value = true;
  try {
    await props.api.clearCreatorCatalog(selected.value);
    await openChannel(selected.value);
  } catch (error) {
    props.state.error = String(error?.message ?? error);
  } finally {
    busy.value = false;
  }
}

function price(kopecks, currency = 'RUB') {
  return `${(kopecks / 100).toFixed(2)} ${currency}`;
}

async function saveProfile() {
  if (busy.value || !selected.value) return;
  busy.value = true;
  try {
    await props.api.updatePublicChannel(
      selected.value, editTitle.value.trim(), editDescription.value.trim(),
    );
  } catch (error) {
    props.state.error = String(error?.message ?? error);
  } finally {
    busy.value = false;
  }
}

async function createChannel() {
  if (busy.value) return;
  busy.value = true;
  try {
    const created = await props.api.createPublicChannel(
      channelId.value.trim(), channelTitle.value.trim(), channelDescription.value.trim(),
    );
    channelId.value = '';
    channelTitle.value = '';
    channelDescription.value = '';
    await openChannel(created.id);
  } catch (error) {
    props.state.error = String(error?.message ?? error);
  } finally {
    busy.value = false;
  }
}

async function attachPublicMedia(event) {
  const file = event.target.files?.[0];
  if (!file || busy.value) return;
  busy.value = true;
  try {
    if (!relayToken.value) throw new Error('relay token required before public upload');
    const uploaded = await props.api.uploadFile(file);
    attachment.value = await props.api.uploadPublicMedia(
      uploaded.blob_id, relayUrl.value.trim(), relayToken.value,
    );
  } catch (error) {
    props.state.error = String(error?.message ?? error);
  } finally {
    busy.value = false;
  }
}

async function publish() {
  if (busy.value || !selected.value) return;
  busy.value = true;
  try {
    await props.api.publishPublicPost(selected.value, postBody.value, attachment.value ? [attachment.value] : []);
    postBody.value = '';
    attachment.value = null;
  } catch (error) {
    props.state.error = String(error?.message ?? error);
  } finally {
    busy.value = false;
  }
}

async function syncChannel() {
  if (busy.value || !selected.value) return;
  busy.value = true;
  try {
    await props.api.syncPublicChannel(selected.value, relayUrl.value.trim(), relayToken.value);
  } catch (error) {
    props.state.error = String(error?.message ?? error);
  } finally {
    busy.value = false;
  }
}

async function comment(post) {
  if (busy.value) return;
  busy.value = true;
  try {
    await props.api.submitPublicComment(selected.value, post, commentDrafts.value[post.id] ?? '', relayUrl.value.trim());
    commentDrafts.value[post.id] = '';
  } catch (error) {
    props.state.error = String(error?.message ?? error);
  } finally {
    busy.value = false;
  }
}

function comments(postId) {
  return props.state.publicComments?.[`${selected.value}/${postId}`] ?? [];
}

function mediaUrl(blobId) {
  return `${relayUrl.value.trim().replace(/\/$/, '')}/sfera/public/media/${blobId}`;
}

function when(ts) {
  return ts ? new Date(ts * 1000).toLocaleString() : '—';
}

  return {
    selected,
    channelId,
    channelTitle,
    channelDescription,
    editTitle,
    editDescription,
    postBody,
    attachment,
    commentDrafts,
    planDrafts,
    relayUrl,
    relayToken,
    busy,
    channels,
    publicAccounts,
    current,
    openChannel,
    addPlan,
    removePlan,
    savePlans,
    clearPlans,
    price,
    saveProfile,
    createChannel,
    attachPublicMedia,
    publish,
    syncChannel,
    comment,
    comments,
    mediaUrl,
    when
  };
}
