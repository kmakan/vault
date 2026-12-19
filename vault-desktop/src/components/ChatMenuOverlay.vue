<template>
    <div v-if="chatMenu.show" class="message-menu-overlay" @click="closeChatMenu" @contextmenu.prevent="closeChatMenu">
      <div class="message-menu chat-menu" :style="{ left: chatMenu.x + 'px', top: chatMenu.y + 'px' }" @click.stop>
        <button @click="toggleArchive()">
          <Icon name="archive" :size="14" />
          {{ chatFlagOf(flagKey(chatMenu.target)).archived ? (t('chat_unarchive')) : (t('chat_archive')) }}
        </button>
        <button @click="toggleMute()">
          <Icon :name="isMuted(flagKey(chatMenu.target)) ? 'bell' : 'bell-off'" :size="14" />
          {{ isMuted(flagKey(chatMenu.target)) ? (t('chat_unmute')) : (t('chat_mute')) }}
        </button>
        <!-- Ignore-лист (E2E-блокировка): только для 1:1-чатов. Группа —
             общий контент, блокировать там отдельного участника можно из
             меню его сообщения. -->
        <button v-if="chatMenu.target.type === 'contact'" @click="toggleIgnoreContact()">
          <Icon name="ban" :size="14" />
          {{ isIgnored(chatMenu.target.email) ? (t('chat_unblock')) : (t('chat_block')) }}
        </button>
        <!-- Канал (M2): ссылка подписки (владелец) + удаление подписки -->
        <button v-if="chatMenu.target.type === 'channel' && channelById(chatMenu.target.id)?.is_owner" @click="renameChannel(chatMenu.target.id)">
          <Icon name="pencil" :size="14" /> {{ t('group_rename') }}
        </button>
        <button v-if="chatMenu.target.type === 'channel' && channelById(chatMenu.target.id)?.is_owner" @click="copyChannelLinkById(chatMenu.target.id)">
          <Icon name="link" :size="14" /> {{ t('channel_copy_link') }}
        </button>
        <button v-if="chatMenu.target.type === 'channel'" @click="deleteChannelConfirmed()">
          <Icon name="trash" :size="14" /> {{ t('channel_delete') }}
        </button>
        <div class="message-menu-sep"></div>
        <div class="chat-menu-folder-label">{{ t('chat_folder') }}</div>
        <button @click="setChatFolder('')">
          <Icon name="x" :size="14" /> {{ t('chat_folder_none') }}
        </button>
        <button v-for="f in chatFoldersList" :key="f" @click="setChatFolder(f)">
          <Icon name="folder" :size="14" /> {{ f }}
        </button>
        <button v-if="!folderDialogOpen" @click="folderDialogOpen = true; chatFolderNewName = ''">
          <Icon name="plus" :size="14" /> {{ t('chat_folder_new') }}
        </button>
        <template v-else>
          <input v-model="chatFolderNewName" class="duress-input" style="margin:4px 6px;width:calc(100% - 12px)"
                 :placeholder="t('chat_folder_name_ph')" @keyup.enter="createChatFolder()" />
          <button @click="createChatFolder()">
            <Icon name="check" :size="14" /> {{ t('chat_folder_add') }}
          </button>
        </template>
      </div>
    </div>
</template>

<script setup>
import { computed } from 'vue';
import Icon from './Icon.vue';
import { uiStore } from '../ui-store.js';
import { useI18n } from '../i18n.js';
import { closeChatMenu, toggleArchive, toggleMute, setChatFolder, createChatFolder, chatFlagOf, flagKey, chatFoldersList, channelById, copyChannelLinkById, deleteChannelConfirmed, renameChannel, toggleIgnoreContact, isIgnored, isMuted } from '../chat-menu-service.js';

const uiForm = (key) => computed({ get: () => uiStore.getFormField(key), set: (v) => uiStore.setFormField(key, v) });
const uiModal = (key) => computed({ get: () => uiStore.getModal(key), set: (v) => uiStore.setModal(key, v) });
const { t } = useI18n();
const chatMenu = uiForm('chatMenu');
const chatFolderNewName = uiForm('chatFolderNewName');
const folderDialogOpen = uiModal('folderDialogOpen');
</script>
