// Контроллер секции стикер-паков Sfera (цена/права — в Rust).
import { ref, onMounted } from 'vue';

export function createStickersSectionController(props) {
// Модуль «Стикер-паки»: только вызовы api.*, подпись/цена/каталог — Rust.
const title = ref('');
const price = ref(0);
const busy = ref(false);
const status = ref('');
const packs = ref([]);
const owned = ref([]);
async function loadPacks() {
  try { packs.value = (await props.api.stickerPacks()) ?? []; } catch { packs.value = []; }
  const flags = [];
  for (const p of packs.value) {
    let has = false;
    if (p.pack?.price_kopecks === 0) has = true;
    else if (p.pack?.author?.fp) {
      try { has = !!(await props.api.hasStickerEntitlement(p.pack.pack_id, p.pack.author.fp)); } catch { has = false; }
    }
    flags.push(has);
  }
  owned.value = flags;
}
async function buy(i) {
  const p = packs.value[i];
  if (!p) return;
  try {
    const res = await props.api.stickerOrderCreate(p);
    status.value = props.api.t('profile_sticker_ordered') + ' ' + (res?.order_id ?? '');
  } catch (e) {
    status.value = props.api.t('profile_sticker_order_fail') + ': ' + (e?.message ?? e);
  }
}
async function createPack() {
  if (busy.value || !title.value.trim()) return;
  busy.value = true; status.value = '';
  try {
    await props.api.publishStickerPack(title.value, price.value || 0, ['stub']);
    title.value = ''; price.value = 0;
    status.value = props.api.t('profile_sticker_created');
    await loadPacks();
  } catch (e) {
    status.value = props.api.t('profile_sticker_fail') + ': ' + (e?.message ?? e);
  }
  busy.value = false;
}
onMounted(loadPacks);

  return {
    title,
    price,
    busy,
    status,
    packs,
    owned,
    loadPacks,
    buy,
    createPack
  };
}
