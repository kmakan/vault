<template>
  <div class="stickers-section">
    <h3>{{ api.t('profile_sticker_title') }}</h3>
    <label class="field">
      <input v-model="title" class="text-input" maxlength="60" :placeholder="api.t('profile_sticker_placeholder')" />
    </label>
    <label class="field">
      <input v-model.number="price" class="text-input" type="number" min="0" step="100" :placeholder="api.t('profile_sticker_price')" />
    </label>
    <button class="ghost" :disabled="busy || !title.trim()" @click="createPack">
      {{ api.t('profile_sticker_btn') }}
    </button>
    <p v-if="status" class="muted">{{ status }}</p>
    <ul v-if="packs.length" class="sticker-catalog">
      <li v-for="(p, i) in packs" :key="i">
        <b>{{ p.pack?.title }}</b> — {{ p.pack?.price_kopecks ? api.t('profile_sticker_paid') : api.t('profile_sticker_free') }}
        <span v-if="owned[i]"> ✓ {{ api.t('profile_sticker_owned') }}</span>
        <button v-else-if="p.pack?.price_kopecks > 0" class="ghost" @click="buy(i)">
          {{ api.t('profile_sticker_buy') }}
        </button>
      </li>
    </ul>
  </div>
</template>

<script setup>
import { ref, onMounted } from 'vue';
// Модуль «Стикер-паки»: только вызовы api.*, подпись/цена/каталог — Rust.
const props = defineProps({ api: { type: Object, required: true } });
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
</script>
