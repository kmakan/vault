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
// Модуль «Стикер-паки»: только вызовы api.*, подпись/цена/каталог — Rust.
import { createStickersSectionController } from '../ui/stickers-section.js';

const props = defineProps({ api: { type: Object, required: true } });
const { title, price, busy, status, packs, owned, loadPacks, buy, createPack } =
  createStickersSectionController(props);
</script>
