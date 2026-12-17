<template>
  <div class="sidebar" :class="{ 'mobile-hidden': isMobile && mobileChatOpen }">
    <div class="sidebar-header">
      <div class="app-logo" :title="t('app_name')" @click="$emit('open-site')">
        <img :src="appIconUrl" alt="Vault" class="app-logo-img" />
      </div>
      <div class="header-actions">
        <button class="group-create-btn" :title="t('group_create')" @click="$emit('create-group')">
          <Icon name="user-plus" :size="22" gradient cls="group-create-icon" />
        </button>
        <button :title="t('nav_channels')" @click="$emit('open-channels')"><Icon name="megaphone" :size="20" /></button>
        <button :title="t('applets_title')" @click="$emit('open-applets')"><Icon name="square" :size="20" /></button>
        <!-- ADR-012: каталог ботов — подписанный список, показ по правилу ядра. -->
        <button :title="t('bots_catalog_title')" @click="$emit('open-bot-catalog')"><Icon name="bot" :size="20" /></button>
        <button :title="t('nav_add_contact')" @click="$emit('open-qr')"><Icon name="link" :size="20" /></button>
        <button :title="t('nav_keys')" @click="$emit('open-keys')"><Icon name="key" :size="20" /></button>
        <button :title="t('cipher_title')" @click="$emit('open-cipher')"><Icon name="shield" :size="20" /></button>
        <button @click="$emit('open-settings')" :title="t('nav_settings')"><Icon name="settings" :size="20" /></button>
      </div>
    </div>

    <ContactList
      :search="searchQuery"
      :contacts="filteredContacts"
      :groups="filteredGroups"
      :channels="channels"
      :channelAvatars="channelAvatars"
      :avatars="groupAvatars"
      :groupIconMap="groupIconMap"
      :folders="chatFoldersList"
      :activeFolder="activeFolder"
      :active="activeChat"
      :error="emailError"
      :empty="empty"
      :showArchived="showArchived"
      :hasArchived="hasArchivedChats"
      :peerKeys="peerKeys"
      :nameOf="nameOf"
      :avatarOf="avatarOf"
      :unreadOf="unreadOf"
      :isMuted="isMuted"
      :isRecentlySeen="isRecentlySeen"
      :isOnline="isOnline"
      :membersLabel="membersLabel"
      :channelUnread="channelUnread"
      :botChats="botChats"
      @search="v => $emit('search', v)"
      @select-chat="$emit('select-chat', $event)"
      @select-group="$emit('select-group', $event)"
      @select-channel="$emit('select-channel', $event)"
      @select-notes="$emit('select-notes', $event)"
      @menu="$emit('menu', $event)"
      @delete="$emit('delete', $event)"
      @open-keys="$emit('open-keys')"
      @open-qr="$emit('open-qr')"
      @archive-toggle="$emit('archive-toggle')"
      @folder="f => $emit('folder', f)"
    />
  </div>
</template>

<script setup>
// Сайдбар вынесен из App.vue (Этап 3 модульной изоляции): только props/события,
// состояние и логика остаются у владельца (App.vue) — фича не знает о других.
import Icon from './Icon.vue';
import ContactList from './ContactList.vue';

defineProps({
  isMobile: Boolean,
  mobileChatOpen: Boolean,
  appIconUrl: { type: String, default: '' },
  t: { type: Function, required: true },
  searchQuery: String,
  filteredContacts: { type: Array, default: () => [] },
  filteredGroups: { type: Array, default: () => [] },
  channels: { type: Array, default: () => [] },
  channelAvatars: { type: Object, default: () => ({}) },
  groupAvatars: { type: Object, default: () => ({}) },
  groupIconMap: { type: Object, default: () => ({}) },
  chatFoldersList: { type: Array, default: () => [] },
  activeFolder: { type: String, default: 'all' },
  activeChat: { type: String, default: '' },
  emailError: { type: [String, Boolean], default: '' },
  empty: Boolean,
  showArchived: Boolean,
  hasArchivedChats: { type: [Boolean, Number], default: false },
  peerKeys: { type: Object, default: () => ({}) },
  nameOf: { type: Function, default: () => '' },
  avatarOf: { type: Function, default: () => '' },
  unreadOf: { type: Function, default: () => 0 },
  isMuted: { type: Function, default: () => false },
  isRecentlySeen: { type: Function, default: () => false },
  isOnline: { type: Function, default: () => false },
  membersLabel: { type: Function, default: () => '' },
  channelUnread: { type: Function, default: () => 0 },
  botChats: { type: Object, default: () => ({}) },
});
defineEmits([
  'open-site', 'create-group', 'open-channels', 'open-applets', 'open-bot-catalog',
  'open-qr', 'open-keys', 'open-cipher', 'open-settings', 'search', 'select-chat',
  'select-group', 'select-channel', 'select-notes', 'menu', 'delete',
  'archive-toggle', 'folder',
]);
</script>
