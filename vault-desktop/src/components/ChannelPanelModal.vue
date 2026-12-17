<template>
    <div v-if="showChannelPanel" class="modal-overlay" @click.self="showChannelPanel = false">
      <div class="modal-card">
        <div class="modal-header">
          <h3>{{ t('nav_channels') }}</h3>
          <button class="modal-close-x" @click="showChannelPanel = false"><Icon name="x" :size="20" /></button>
        </div>
        <div class="modal-body">
          <div v-if="!channels.length" class="channels-panel-empty">{{ t('channel_panel_empty') }}</div>
          <div v-for="ch in channels" :key="ch.id" class="channels-panel-row"
               @click="selectChannel(ch); showChannelPanel = false">
            <Icon name="megaphone" :size="16" />
            <span class="channels-panel-name">{{ ch.name }}</span>
            <span class="channels-panel-tag">{{ ch.is_owner ? (t('channel_owner_tag')) : (t('channel_sub_tag')) }}</span>
          </div>
        </div>
        <div class="modal-footer">
          <button class="btn-cancel" @click="showJoinChannel = true; showChannelPanel = false">{{ t('channel_join') }}</button>
          <button class="btn-primary" @click="showCreateChannel = true; showChannelPanel = false">{{ t('channel_create') }}</button>
        </div>
      </div>
    </div>
</template>

<script setup>
// Вынесено из App.vue (Этап 3, t_48a61a71): только props/события и v-model.
import Icon from './Icon.vue';
const showChannelPanel = defineModel('showChannelPanel');
const showCreateChannel = defineModel('showCreateChannel');
const showJoinChannel = defineModel('showJoinChannel');

defineProps([
  'channels',
  'selectChannel',
  't'
]);
</script>
