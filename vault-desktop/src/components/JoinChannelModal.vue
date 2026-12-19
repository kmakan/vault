<template>
    <div v-if="showJoinChannel" class="modal-overlay" @click.self="showJoinChannel = false">
      <div class="modal-card">
        <div class="modal-header">
          <h3>{{ t('channel_join') }}</h3>
          <button class="modal-close-x" @click="showJoinChannel = false"><Icon name="x" :size="20" /></button>
        </div>
        <div class="modal-body">
          <label>{{ t('channel_link_label') }}</label>
          <textarea v-model="joinChannelLink" rows="3" class="modal-input" placeholder="vault://join-channel?c=chn_…"></textarea>
        </div>
        <div class="modal-footer">
          <button class="btn-cancel" @click="showJoinChannel = false">{{ t('general_cancel') }}</button>
          <button class="btn-primary" @click="joinChannelAndClose" :disabled="!joinChannelLink.trim()">
            {{ t('channel_subscribe') }}
          </button>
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
import { joinChannelAndClose } from '../channels-service.js';

const uiForm = (key) => computed({ get: () => uiStore.getFormField(key), set: (v) => uiStore.setFormField(key, v) });
const uiModal = (key) => computed({ get: () => !!uiStore.getModal(key), set: (v) => uiStore.setModal(key, !!v) });
const joinChannelLink = uiForm('joinChannelLink');
const showJoinChannel = uiModal('showJoinChannel');
const { t } = useI18n();
</script>
