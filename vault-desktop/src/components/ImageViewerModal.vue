<template>
    <div v-if="viewingImage" class="modal-overlay image-viewer-overlay" @click.self="closeImageViewer">
      <div class="image-viewer">
        <button class="modal-close-x" @click="closeImageViewer"><Icon name="x" :size="20" /></button>
        <img :src="'data:' + viewingImage.type + ';base64,' + viewingImage.data"
             :alt="viewingImage.name" class="image-viewer-img" />
        <div class="image-viewer-actions">
          <span class="image-viewer-name">{{ viewingImage.name }}</span>
          <button class="btn btn-primary" @click="downloadAttachmentFile(viewingImage)"><Icon name="download" :size="14" /> {{ t('download') }}</button>
        </div>
      </div>
    </div>
</template>

<script setup>
// Вынесено из App.vue (Этап 3, t_48a61a71): только props/события и v-model.
import { computed } from 'vue';
import Icon from './Icon.vue';
import { uiStore } from '../ui-store.js';
import { useI18n } from '../i18n.js';
import { downloadAttachmentFile } from '../attachments-service.js';

const { t } = useI18n();
const viewingImage = computed({ get: () => uiStore.getFormField('viewingImage'), set: (v) => uiStore.setFormField('viewingImage', v) });
const closeImageViewer = () => uiStore.setFormField('viewingImage', null);
</script>
