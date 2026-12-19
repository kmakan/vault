<template>
    <div v-if="showCreateChannel" class="modal-overlay" @click.self="showCreateChannel = false">
      <div class="modal-card">
        <div class="modal-header">
          <h3>{{ t('channel_create_title') }}</h3>
          <button class="modal-close-x" @click="showCreateChannel = false"><Icon name="x" :size="20" /></button>
        </div>
        <div class="modal-body">
          <label>{{ t('channel_name') }}</label>
          <input v-model="newChannelName" :placeholder="(t('channel_name')) + '...'" class="modal-input" @keyup.enter="createChannelAndClose" />
          <label>{{ t('channel_about') }}</label>
          <input v-model="newChannelAbout" :placeholder="(t('channel_about')) + '...'" class="modal-input" />
          <p class="channel-modal-hint">{{ t('channel_create_hint') }}</p>
        </div>
        <div class="modal-footer">
          <button class="btn-cancel" @click="showCreateChannel = false">{{ t('general_cancel') }}</button>
          <button class="btn-primary" @click="createChannelAndClose" :disabled="!newChannelName.trim() || postingChannel">
            {{ t('channel_create') }}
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
import { createChannelAndClose } from '../channels-service.js';

const uiForm = (key) => computed({ get: () => uiStore.getFormField(key), set: (v) => uiStore.setFormField(key, v) });
const uiModal = (key) => computed({ get: () => !!uiStore.getModal(key), set: (v) => uiStore.setModal(key, !!v) });
const newChannelName = uiForm('newChannelName');
const newChannelAbout = uiForm('newChannelAbout');
const showCreateChannel = uiModal('showCreateChannel');
const postingChannel = uiModal('postingChannel');
const { t } = useI18n();
</script>
