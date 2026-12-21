<script setup>
// Хранилище: возможности провайдера приходят из `social_store_caps`.
import { createStorageViewController } from '../ui/storage-view.js';
import VideoSection from '../components/VideoSection.vue';

const props = defineProps({ state: Object, api: Object });
const {
  fileInput, uploadStatus, previewStatus, busy, onFile, openPreview, quota,
  payUrl, paidUntil,
} = createStorageViewController(props);
</script>

<template>
  <section class="page">
    <header class="page-head">
      <h1>{{ api.t('nav_storage') }}</h1>
    </header>

    <p v-if="state.error" class="error">{{ state.error }}</p>

    <div class="card upload">
      <h2>{{ api.t('storage_upload_title') }}</h2>
      <!-- Нативный input прячем: WebKit рисует у него свою английскую подпись
           «no file selected» на любом языке интерфейса. Открываем его нашей
           кнопкой с локализованным текстом. -->
      <input ref="fileInput" type="file" class="file-input-hidden" tabindex="-1"
             aria-hidden="true" @change="onFile" />
      <button type="button" class="primary" :disabled="busy"
              @click="fileInput?.click()">{{ api.t('storage_choose_file') }}</button>
      <p v-if="uploadStatus" class="muted">{{ uploadStatus }}</p>
    </div>

    <div class="card storage-cloud">
      <h2>{{ api.t('storage_cloud_title') }}</h2>
      <p class="muted hint">{{ api.t('storage_cloud_hint') }}</p>
      <p v-if="state.licenseActive && state.license" class="muted">
        {{ api.t('storage_cloud_active', { until: paidUntil(state.license.paid_until) }) }}
      </p>
      <p v-else>
        <a :href="payUrl" target="_blank" rel="noopener">{{ api.t('license_buy_link') }}</a>
      </p>
    </div>

    <div v-if="previewStatus" class="error">{{ previewStatus }}</div>

    <div class="card gallery">
      <h2>{{ api.t('storage_gallery') }}</h2>
      <p v-if="!state.library?.length" class="muted">{{ api.t('storage_gallery_empty') }}</p>
      <div v-else class="gallery-grid">
        <article v-for="item in state.library" :key="item.blob_id" class="tile"
                 role="button" tabindex="0"
                 @click="openPreview(item.blob_id)"
                 @keydown.enter="openPreview(item.blob_id)">
          <img v-if="state.thumbs[item.blob_id]" class="tile-thumb"
               :src="state.thumbs[item.blob_id]" alt="" />
          <span class="tile-kind">{{ item.kind }}</span>
          <span class="fp">{{ item.blob_id.slice(0, 12) }}…</span>
          <span class="muted">{{ item.size }} B</span>
          <button class="tile-remove" :aria-label="api.t('storage_forget')"
                  @click.stop="api.forgetFile(item.blob_id)"
                  @keydown.stop>×</button>
        </article>
      </div>
    </div>

    <VideoSection :state="state" :api="api" />

    <div v-if="!state.caps" class="empty">{{ api.t('storage_none') }}</div>

    <div v-else class="card">
      <div class="row">
        <span class="muted">{{ api.t('storage_device') }}</span>
        <span>{{ state.caps.kind }}</span>
      </div>
      <div class="row">
        <span class="muted">{{ api.t('storage_quota') }}</span>
        <span>{{ quota(state.caps.max_file_bytes) }}</span>
      </div>
      <div class="row">
        <span class="muted">{{ api.t('storage_health') }}</span>
        <span class="chips">
          <span class="chip" :class="{ on: state.caps.range }">Range</span>
          <span class="chip" :class="{ on: state.caps.public_link }">
            {{ api.t('storage_public_link') }}
          </span>
        </span>
      </div>
    </div>
  </section>
</template>

<style scoped>
.row {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  padding: 8px 0;
  border-bottom: 1px solid var(--border-subtle);
}
.row:last-child {
  border-bottom: 0;
}
.chips {
  display: flex;
  gap: 6px;
}

.upload { margin-bottom: 12px; }
.upload h2 { font-size: 15px; margin: 0 0 8px; }
.file-input-hidden {
  position: absolute; width: 1px; height: 1px; margin: -1px; padding: 0;
  overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; border: 0;
}

.gallery { margin-bottom: 12px; }
.gallery h2 { font-size: 15px; margin: 0 0 10px; }
.gallery-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(120px, 1fr)); gap: 8px; }
.tile { position: relative; display: flex; flex-direction: column; gap: 4px; padding: 10px; border-radius: var(--radius-md); background: var(--bg-secondary); font-size: 11px; cursor: pointer; }
.tile:focus-visible { outline: 2px solid var(--accent-primary); outline-offset: 2px; }
.tile-kind { color: var(--accent-secondary); font-weight: 600; }
.tile-thumb { width: 100%; aspect-ratio: 1; object-fit: cover; border-radius: var(--radius-sm); margin-bottom: 4px; background: var(--bg-primary); }
.tile-remove { position: absolute; top: 4px; right: 6px; border: 0; background: transparent; color: var(--text-secondary); cursor: pointer; font-size: 16px; }
</style>
