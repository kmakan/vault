// Контроллер компонента платных каналов Sfera: выдача доступа, пакеты, доставка.
// Ключи/права/подписи — в Rust; здесь только оркестрация UI.
import { computed, onMounted, ref } from 'vue';

export function createPaidChannelsController(props) {
// Платные каналы: автор выдаёт доступ, подписчик принимает пакет.
// Ключи эпохи, подписи и расшифровка живут в Rust; здесь только вызовы.


const selected = ref('');
const channelId = ref('');
const channelTitle = ref('');
const subscriberFp = ref('');
const grantSubject = ref('');
const grantPlan = ref('monthly');
const grantMonths = ref('1');
const postBody = ref('');
const bundleText = ref('');
const deliveryStatus = ref('');
const importText = ref('');
const busy = ref(false);

const channels = computed(() => props.state.paidChannels ?? []);
const current = computed(() => props.state.paidChannelViews?.[selected.value] ?? null);
const posts = computed(() => props.state.paidOwnPosts?.[selected.value] ?? []);
// Оплаченные заказы канала, отобранные ядром: ни SKU, ни квитанция в JS
// не разбираются.
const orders = computed(() => props.state.channelOrders?.[selected.value] ?? []);
const inbox = computed(() => props.state.paidInbox ?? []);
const peers = computed(() =>
  (props.state.contacts ?? []).filter((contact) => contact.fp !== props.state.identity?.fp));

onMounted(async () => {
  await Promise.all([props.api.loadPaidChannels(), props.api.loadPaidInbox()]);
});

function fail(error) {
  props.state.error = String(error?.message ?? error);
}

async function run(task) {
  if (busy.value) return;
  busy.value = true;
  try {
    await task();
  } catch (error) {
    fail(error);
  } finally {
    busy.value = false;
  }
}

async function openChannel(id) {
  selected.value = id;
  await run(async () => {
    await props.api.loadPaidChannel(id);
    await props.api.loadPaidOwnPosts(id);
    await props.api.loadChannelPurchaseOrders(id);
    bundleText.value = '';
    deliveryStatus.value = '';
  });
}

function createChannel() {
  return run(async () => {
    const created = await props.api.createPaidChannel(channelId.value.trim(), channelTitle.value.trim());
    channelId.value = '';
    channelTitle.value = '';
    selected.value = created.id;
    await props.api.loadPaidChannel(created.id);
    await props.api.loadPaidOwnPosts(created.id);
    await props.api.loadChannelPurchaseOrders(created.id);
    bundleText.value = '';
    deliveryStatus.value = '';
  });
}

function addSubscriber() {
  return run(async () => {
    await props.api.addPaidSubscriber(selected.value, subscriberFp.value.trim());
    subscriberFp.value = '';
  });
}

function removeSubscriber(fp) {
  return run(() => props.api.removePaidSubscriber(selected.value, fp));
}

function publish() {
  return run(async () => {
    await props.api.publishPaidPost(selected.value, postBody.value);
    postBody.value = '';
  });
}

function grant() {
  return run(async () => {
    const granted = await props.api.grantPaidAccess(
      selected.value, grantSubject.value.trim(), grantPlan.value.trim(), grantMonths.value,
    );
    bundleText.value = JSON.stringify(granted.bundle, null, 2);
    deliveryStatus.value = granted.delivery === 'queued'
      ? props.api.t('paid_delivery_queued', { address: granted.address })
      : props.api.t('paid_delivery_manual');
  });
}

// Выдать доступ по оплаченному заказу: покупку распознаёт ядро, здесь только
// выбор заказа человеком и показ результата.
function grantByOrder(orderId) {
  return run(async () => {
    const now = Math.floor(Date.now() / 1000);
    const granted = await props.api.grantChannelAccessForOrder(orderId, now);
    bundleText.value = JSON.stringify(granted.bundle, null, 2);
    deliveryStatus.value = granted.delivery === 'queued'
      ? props.api.t('paid_delivery_queued', { address: granted.address })
      : props.api.t('paid_delivery_manual');
    await props.api.loadPaidChannel(selected.value);
    await props.api.loadChannelPurchaseOrders(selected.value);
  });
}

function importBundle() {
  return run(async () => {
    const bundle = JSON.parse(importText.value);
    await props.api.importPaidBundle(bundle);
    importText.value = '';
  });
}

function openInboxPost(channel, post) {
  return run(() => props.api.openPaidInboxPost(channel.id, post.id));
}

function openedBody(channelId, postId) {
  return props.state.paidInboxPosts?.[`${channelId}/${postId}`]?.body;
}

function when(ts) {
  return ts ? new Date(ts * 1000).toLocaleString() : '—';
}

function price(kopecks, currency = 'RUB') {
  return `${(kopecks / 100).toFixed(2)} ${currency}`;
}

function until(ts) {
  return ts ? new Date(ts * 1000).toLocaleDateString() : '—';
}

// Право приходит из Rust вместе с каналом; UI только показывает срок.
function grantFor(fp) {
  return (current.value?.grants ?? []).find((grant) => grant.subject === fp) ?? null;
}

  return {
    selected,
    channelId,
    channelTitle,
    subscriberFp,
    grantSubject,
    grantPlan,
    grantMonths,
    postBody,
    bundleText,
    deliveryStatus,
    importText,
    busy,
    channels,
    current,
    posts,
    orders,
    inbox,
    peers,
    fail,
    run,
    openChannel,
    createChannel,
    addSubscriber,
    removeSubscriber,
    publish,
    grant,
    grantByOrder,
    importBundle,
    openInboxPost,
    openedBody,
    when,
    price,
    until,
    grantFor
  };
}
