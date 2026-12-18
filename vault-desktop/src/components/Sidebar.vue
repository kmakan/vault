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
// Сайдбар вынесен из App.vue: ноль пропсов — состояние/списки берутся у root-владельцев
// и root-сервисов; события остаются на границе с App.vue.
import { computed } from 'vue';
import Icon from './Icon.vue';
import ContactList from './ContactList.vue';
import { uiStore } from '../ui-store.js';
import { useI18n } from '../i18n.js';
import { isMobileViewport } from '../viewport.js';
import { chatStore } from '../chat-state.js';
import { channelsStore } from '../channels-state.js';
import { groupsStore } from '../groups-runtime.js';
import { contactsStore } from '../contacts-state.js';
import { identityStore } from '../identity-state.js';
import { mailboxState } from '../mailbox-state.js';
import { botChatsState } from '../bot-chats-runtime.js';
import { nameOf, avatarOf } from '../profile-service.js';
import { chatComposer } from '../chat-runtime.js';
import { isMuted } from '../unread-service.js';
import { filteredContacts as filterContacts, filteredGroups as filterGroups, hasArchivedChats as hasArchived, chatFoldersList as foldersList, isRecentlySeen, isOnline } from '../sidebar-service.js';

const uiForm = (key) => computed({ get: () => uiStore.getFormField(key), set: (v) => uiStore.setFormField(key, v) });
const uiModal = (key) => computed({ get: () => !!uiStore.getModal(key), set: (v) => uiStore.setModal(key, !!v) });
const t = useI18n().t;
const isMobile = computed(() => isMobileViewport());
const mobileChatOpen = uiModal('mobileChatOpen');
const searchQuery = uiForm('searchQuery');
const activeChat = computed(() => chatStore.state.activeChat);
const channels = computed(() => mailboxState.state.channels || []);
const channelAvatars = computed(() => channelsStore.state.channelAvatars || {});
const groupAvatars = computed(() => groupsStore.state.groupAvatars || {});
const groupIconMap = computed(() => groupsStore.state.groupIcons || {});
const peerKeys = computed(() => identityStore.state.peerKeys || {});
const empty = computed(() => (contactsStore.state.contacts || []).length === 0 && Object.keys(identityStore.state.peerKeys || {}).length === 0);
const membersLabel = (n) => useI18n().tnFor(undefined, 'member', n);
const channelUnread = (id) => channelsStore.state.channelUnread[id] || 0;
const unreadOf = (chatKey) => chatComposer.unreadOf(chatKey);
const botChats = computed(() => botChatsState.chats);
const appIconUrl = computed(() => `/icons/vault-${uiStore.getFormField('appIconId') || 'letter'}.svg`);
const filteredContacts = computed(() => filterContacts());
const filteredGroups = computed(() => filterGroups());
const chatFoldersList = computed(() => foldersList());
const hasArchivedChats = computed(() => hasArchived());
const activeFolder = uiForm('activeFolder');
const emailError = computed(() => mailboxState.state.emailError || '');
const showArchived = uiModal('showArchived');

defineEmits([
  'open-site', 'create-group', 'open-channels', 'open-applets', 'open-bot-catalog',
  'open-qr', 'open-keys', 'open-cipher', 'open-settings', 'search', 'select-chat',
  'select-group', 'select-channel', 'select-notes', 'menu', 'delete',
  'archive-toggle', 'folder',
]);
</script>
