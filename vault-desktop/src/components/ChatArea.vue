<template>
    <div class="main-area" :class="{ 'mobile-hidden': isMobile && !mobileChatOpen }">
      <!-- CHAT VIEW -->
      <div v-if="currentView !== 'email'" class="chat-area">
        <!-- Шапка чата: отдельный компонент (аватар/имя/статус/кнопки
             действий); активный чат, меню и таймеры живут в App -->
        <ChatHeader
          :chat="activeChat"
          :type="activeChatType"
          :name="activeChatName"
          :group="currentGroup"
          :channel="activeChatType === 'channel' ? currentChannel : null"
          :channelAvatar="currentChannel ? (channelAvatars[currentChannel.id] || '') : ''"
          :groupAvatar="currentGroup && groupAvatars[currentGroup.id]"
          :groupIcon="currentGroup && groupIconMap[currentGroup.id]"
          :isMobile="isMobile"
          :isAdmin="isGroupAdmin"
          :hasPeerKey="!!peerKeys[activeChat]"
          :isBot="activeChatType === 'contact' && isBotChat(activeChat)"
          :relayEmailDelivery="relayDeliveryMode === 'email'"
          :proActive="proActive"
          :expCalls="expCalls"
          :ephemeralTtl="currentEphemeralTtl"
          :ephemeralMenuOpen="showEphemeralMenu"
          :ephemeralOptions="ephemeralOptions"
          :starredOnly="showStarredOnly"
          :exportMenuOpen="showExportMenu"
          :nameOf="nameOf"
          :avatarOf="avatarOf"
          :membersLabel="membersLabel"
          :ephemeralLabel="ephemeralLabel"
          @back="closeMobileChat"
          @open-card="openContactCard"
          @members="showMembersList = true"
          @relay-explain="relayExplainDelivery"
          @add-member="openAddMemberPopup"
          @refresh-group="refreshGroupFull"
          @group-settings="showGroupSettings = !showGroupSettings"
          @channel-link="copyChannelLink"
          @call="startCall"
          @edit-contact="openContactEdit"
          @ephemeral-menu="showEphemeralMenu = !showEphemeralMenu"
          @ephemeral-apply="applyEphemeral"
          @toggle-starred="showStarredOnly = !showStarredOnly"
          @toggle-search="showChatSearch = !showChatSearch"
          @export-menu="showExportMenu = !showExportMenu"
          @export-json="exportAsJSON"
          @export-txt="exportAsTXT"
        />

        <!-- Chat search bar -->
        <div v-if="showChatSearch" class="chat-search-bar">
          <input
            v-model="chatSearchQuery"
            :placeholder="(t('general_search')) + '...'"
            class="chat-search-input"
            ref="chatSearchInput"
          />
          <span v-if="chatSearchQuery" class="chat-search-count">
            {{ filteredMessages.length }}/{{ messages.length }}
          </span>
          <button class="chat-search-close" @click="chatSearchQuery = ''; showChatSearch = false"><Icon name="x" :size="13" /></button>
        </div>

        <!-- Ignore-баннер: чат открыт с заблокированным. Отправка заблокирована
             (E2E-модель: сервер доставляет всё, получатель решает, что показать).
             Разблок — здесь же или из контекстного меню чата в списке. -->
        <div v-if="activeChatIgnored" class="ignore-banner">
          <Icon name="ban" :size="14" />
          <span>{{ t('ignore_banner') }}</span>
          <button class="ignore-banner-unblock" @click="unblockActiveChat()">{{ t('chat_unblock') }}</button>
        </div>

        <!-- Paywall в момент лимита: не всплывающее окно и не таймер, а
             спокойная строка там, где человек сам упёрся в ограничение.
             Текст нейтрален («доставка идёт по почте»), предложение — кнопкой. -->
        <div v-if="relayLimitReached" class="ignore-banner relay-limit-banner">
          <Icon name="alert" :size="14" />
          <span>{{ t('relay_limit_banner') }}</span>
          <button class="ignore-banner-unblock" :disabled="trialBusy" @click="startTrial()">{{ t('relay_trial_cta') }}</button>
          <button class="ignore-banner-unblock" @click="openProOffer()">{{ t('relay_limit_banner_cta') }}</button>
        </div>

        <!-- Список сообщений: контейнер/пустые состояния/баннер закрепа —
             отдельный компонент; карточки сообщений — слотом (следующий
             шаг декомпозиции выделит их в MessageItem) -->
        <MessageList
          ref="messageList"
          :chat="activeChat"
          :type="activeChatType"
          :list="filteredMessages"
          :starredOnly="showStarredOnly"
          :pinnedId="pinnedMsgId"
          :pinnedPreview="pinnedPreview"
          :isAdmin="isGroupAdmin"
          @scroll="onMessagesScroll"
          @scroll-pinned="scrollPinnedToView"
          @unpin="unpinGroupMessage"
        >
          <MessageItem
            v-for="msg in filteredMessages"
            :key="msg.id"
            :msg="msg"
            :isGroup="activeChatType === 'group'"
            :isAdmin="isGroupAdmin"
            :notes="activeChat === '__notes__'"
            :dragOverId="dragOverNoteId"
            :dragOverPos="dragOverPos"
            :reactionPickerId="reactionPickerMsgId"
            :quickReactions="quickReactions"
            :nameOf="nameOf"
            :avatarOf="avatarOf"
            :senderOf="msgSenderEmail"
            :linkify="linkify"
            :replyBody="replyBody"
            :replyQuote="replyQuote"
            :hasReplyQuote="hasReplyQuote"
            :statusTitle="statusTitle"
            :isStarred="isStarred"
            :callPillIcon="callPillIcon"
            :callEventLabel="callEventLabel"
            :canCallBack="canCallBack"
            :pollLead="pollLead"
            :pollVotes="pollVotes"
            :pollOptionCount="pollOptionCount"
            :pollLeadLabel="pollLeadLabel"
            :isAndroidClient="isAndroidClient"
            :voicePlayingId="voicePlayingId"
            @context-menu="openMessageMenu"
            @toggle-reaction-picker="toggleReactionPicker"
            @toggle-reaction="toggleReaction"
            @add-reaction="addReaction"
            @note-drag-start="onNoteDragStart"
            @note-drag-over="onNoteDragOver"
            @note-drag-leave="onNoteDragLeave"
            @note-drop="onNoteDrop"
            @note-drag-end="draggedNoteId = null; dragOverNoteId = null; dragOverPos = null"
            @reply="setReply"
            @copy-text="copyMessageText"
            @pin="pinGroupMessage"
            @edit="startEditMessage"
            @delete="deleteMessage"
            @miniapp-trust="trustMiniAppAuthor"
            @miniapp-install="installMiniapp"
            @miniapp-open="openMiniapp"
            @bot-callback="onBotCallback"
            @poll-vote="castPollVote"
            @open-image="openImageViewer"
            @download="downloadAttachmentFile"
            @dod-download="downloadDodAttachment"
            @text-click="onMessageTextClick"
            @call-back="callBack"
            @voice-play="toggleVoiceNote"
          />
        </MessageList>

        <!-- Стрелка «вниз к последним сообщениям» (длинные чаты) — поверх чата,
             вне scroll-контейнера, чтобы не уезжала вместе с контентом -->
        <button v-if="showJumpToBottom" class="jump-to-bottom" :title="t('jump_to_bottom')" @click="jumpToBottom"><Icon name="arrow-down" :size="18" /></button>

        <!-- Контекстное меню сообщения (правый клик / долгое нажатие):
           reply/copy/pin/edit/delete. На touch hover-кнопки скрыты
           (см. media (hover: none)), всё доступно отсюда. -->
        <div v-if="messageMenu" class="message-menu-overlay" @click="messageMenu = null" @contextmenu.prevent="messageMenu = null">
          <div class="message-menu" :style="{ left: messageMenu.x + 'px', top: messageMenu.y + 'px' }" @click.stop>
            <button v-if="!messageMenu.msg.callEvent" @click="toggleReactionPicker(messageMenu.msg.id); messageMenu = null"><Icon name="smile" :size="14" /> {{ t('add_reaction') }}</button>
            <button v-if="!messageMenu.msg.callEvent" @click="setReply(messageMenu.msg); messageMenu = null"><Icon name="reply" :size="14" /> {{ t('chat_reply_to') }}</button>
            <button v-if="!messageMenu.msg.callEvent" @click="copyMessageText(messageMenu.msg); messageMenu = null"><Icon name="copy" :size="14" /> {{ t('copy_text') }}</button>
            <button v-if="!messageMenu.msg.callEvent" @click="copyMessageAll(messageMenu.msg); messageMenu = null"><Icon name="copy" :size="14" /> {{ t('copy_all') }}</button>
            <!-- Избранное: пометить/снять у любого
                 сообщения (своего, чужого), кроме пилюль звонков.
                 -->
            <button v-if="!messageMenu.msg.callEvent" @click="toggleStar(messageMenu.msg); messageMenu = null"><Icon name="star" :size="14" /> {{ isStarred(messageMenu.msg) ? (t('unstar_message')) : (t('star_message')) }}</button>
            <button v-if="!messageMenu.msg.callEvent && activeChatType === 'group' && isGroupAdmin" @click="pinGroupMessage(messageMenu.msg); messageMenu = null"><Icon name="pin" :size="14" /> {{ t('pin_message') }}</button>
            <button v-if="messageMenu.msg.from === 'me' && !messageMenu.msg.deleted" @click="startEditMessage(messageMenu.msg); messageMenu = null"><Icon name="pencil" :size="14" /> {{ t('edit_message') }}</button>
            <button v-if="!messageMenu.msg.callEvent && !messageMenu.msg.deleted && !messageMenu.msg.poll" @click="startForward(messageMenu.msg); messageMenu = null"><Icon name="forward" :size="14" /> {{ t('forward_to') }}</button>
            <button v-if="messageMenu.msg.from === 'me' && !messageMenu.msg.deleted" @click="deleteMessage(messageMenu.msg); messageMenu = null"><Icon name="trash" :size="14" /> {{ t('delete_message') }}</button>
            <!-- «Удалить у меня»: любые сообщения (свои, чужие) и пилюли звонков
                 только своё устройство, у собеседника остаётся.
                 -->
            <button @click="deleteMessageForMe(messageMenu.msg); messageMenu = null"><Icon name="trash" :size="14" /> {{ t('delete_for_me') }}</button>
            <!-- Ignore-лист: блок отправителя чужого сообщения (1:1 — адрес
                 чата, группа — сам участник). E2E: скрывает новые сообщения
                 этого человека у получателя; контент серверу не виден. -->
            <button v-if="!messageMenu.msg.callEvent && messageMenu.msg.from !== 'me'" @click="blockSenderOfMessage(messageMenu.msg); messageMenu = null">
              <Icon name="ban" :size="14" />
              {{ isIgnored(msgSenderEmail(messageMenu.msg) || (activeChatType === 'chat' ? activeChat : '')) ? (t('chat_unblock')) : (t('chat_block')) }}
            </button>
            <!-- §8.3 UGC (модерация RuStore): жалоба на контент уходит письмом
                 из приложения на ящик оператора (SMTP моста); почтовый клиент
                 устройства нужен только как запасной путь. -->
            <button v-if="!messageMenu.msg.callEvent && messageMenu.msg.from !== 'me' && !messageMenu.msg.deleted" @click="reportMessageContent(messageMenu.msg); messageMenu = null">
              <Icon name="alert" :size="14" /> {{ t('settings_report_content') }}
            </button>
            <!-- Телефоны/ссылки из текста: копирование явными пунктами;
                 ссылка ещё и открывается (на телефоне в чате клик по ссылке
                 уже открывает, в меню просит именно копировать). -->
            <template v-if="messageMenu.phones && messageMenu.phones.length">
              <div class="message-menu-sep"></div>
              <button v-for="(p, pi) in messageMenu.phones" :key="'ph' + pi" @click="copyText(p); messageMenu = null"><Icon name="phone" :size="14" /> {{ t('copy_phone') }}{{ messageMenu.phones.length > 1 ? ': ' + p : '' }}</button>
            </template>
            <template v-if="messageMenu.urls && messageMenu.urls.length">
              <div class="message-menu-sep"></div>
              <button v-for="(u, ui) in messageMenu.urls" :key="'cp' + ui" @click="copyText(u); messageMenu = null"><Icon name="copy" :size="14" /> {{ t('copy_link') }}{{ messageMenu.urls.length > 1 ? ': ' + (u.length > 32 ? u.slice(0, 32) + '…' : u) : '' }}</button>
              <button v-for="(u, ui) in messageMenu.urls" :key="'ur' + ui" @click="openUrl(u); messageMenu = null"><Icon name="link" :size="14" /> {{ t('open_link') }}{{ messageMenu.urls.length > 1 ? ': ' + (u.length > 32 ? u.slice(0, 32) + '…' : u) : '' }}</button>
            </template>
          </div>
        </div>

        <!-- Reply quote bar (shown while replying to a message) -->
        <div v-if="replyTo" class="reply-bar">
          <Icon name="reply" :size="14" cls="reply-bar-ic" />
          <span class="reply-bar-label">{{ t('chat_reply_to') }}</span>
          <span class="reply-bar-text">{{ replyPreview(replyTo) }}</span>
          <button class="reply-bar-close" @click="cancelReply" :title="t('chat_cancel_reply')"><Icon name="x" :size="13" /></button>
        </div>

        <!-- Edit bar (shown while editing own message) -->
        <div v-if="editingMessage" class="reply-bar edit-bar">
          <span class="reply-bar-label">{{ t('editing_message') }}</span>
          <span class="reply-bar-text">{{ replyPreview(editingMessage) }}</span>
          <button class="reply-bar-close" @click="cancelEdit" :title="t('chat_cancel_edit')"><Icon name="x" :size="13" /></button>
        </div>

        <div class="message-input" v-if="activeChat && (activeChatType !== 'channel' || (currentChannel && currentChannel.is_owner))">
        <div class="input-wrapper">
          <EmojiPicker
            :show="showEmojiPicker"
            @select="insertEmoji"
            @close="showEmojiPicker = false"
          />
          <!-- B3: подсказка команд бота при вводе `/` -->
          <div v-if="botCommandPalette.length" class="bot-cmd-palette">
            <button
              v-for="c in botCommandPalette"
              :key="c.cmd"
              type="button"
              class="bot-cmd-row"
              @mousedown.prevent="applyBotCommand(c.cmd)"
            >
              <span class="bot-cmd-name">/{{ c.cmd }}</span>
              <span class="bot-cmd-desc">{{ c.desc }}</span>
            </button>
          </div>
          <input
            ref="messageInput"
            v-model="newMessage"
            @keyup.enter="sendMessage"
            @keydown.tab.prevent="onComposerTab()"
            :placeholder="(t('message_placeholder')) + '...'"
            class="message-field"
          />
          <button class="emoji-btn" @click="showEmojiPicker = !showEmojiPicker" :title="t('emoji_picker')"><Icon name="smile" :size="19" /></button>
        </div>
        <!-- Отправка: ВСЕГДА видна в первом ряду -->
        <button class="send-btn-round" @click="sendMessage" :disabled="sending || !newMessage.trim()" :title="t('send')"><Icon name="send" :size="17" /></button>
        <input ref="fileInput" type="file" multiple style="display:none" @change="handleFileSelect" accept="image/*,.pdf,.doc,.docx,.txt,.zip" />
        <!-- Второй ряд: кнопки фич (файл, гео, голосование, голос) — с подписями -->
                <div class="feature-row">
          <button class="feature-btn" :title="t('attach_file')" @click="$refs.fileInput && $refs.fileInput.click()">
            <Icon name="paperclip" :size="18" />
          </button>
          <button v-if="isAndroid" class="feature-btn" :title="t('geo_send')" @click="sendGeoMessage">
            <Icon name="map-pin" :size="18" />
          </button>
          <button v-if="activeChatType === 'group'" class="feature-btn" :title="t('poll_create')" @click="pollDialog = !pollDialog">
            <Icon name="bar-chart" :size="18" />
          </button>
          <button class="feature-btn" :title="t('voice_message')" @click="showAudioRecorder = !showAudioRecorder">
            <Icon name="mic" :size="18" />
          </button>
          <!-- Чип транспорта: кликом переключается «авто → релей → почта».
               Что именно сделает отправка решает Rust, здесь только подпись. -->
          <button class="feature-btn" :class="'transport-' + transportPreference"
                  :title="t(transportChip.titleKey)" @click="cycleTransportPreference">
            <Icon :name="transportChip.icon" :size="18" />
          </button>
        </div>
      <!-- Голосование: создание — отдельный компонент (состояние формы внутри) -->
        <PollDialog
          :show="pollDialog"
          @close="pollDialog = false"
          @confirm="(q, opts) => sendPoll(q, opts)"
        />
        <!-- Пересылка: выбор чата — отдельный компонент (список целей
             считает features/forward.js, компонент только отображает) -->
        <ForwardDialog
          :show="!!forwardTo"
          :targets="forwardTargets"
          @close="forwardTo = null"
          @select="key => doForward(key)"
        />
        <!-- AudioRecorder: открыт новой mic-кнопкой в ряду (mic↔send) -->
        <AudioRecorder
          :show="showAudioRecorder"
          @send="sendAudioMessage"
          @close="showAudioRecorder = false"
        />
        </div>
      </div>
    </div>
</template>

<script setup>
// Чат-область вынесена из App.vue (Этап 3 модульной изоляции, t_48a61a71).
// Только props/события и v-model для состояния, которым владеет App.vue;
// логика — в сервисных модулях и Rust, здесь только разметка.
import { computed, ref, nextTick, getCurrentInstance } from 'vue';
import * as MsgFormat from '../message-format.js';
import { uiStore } from '../ui-store.js';
import { chatComposer } from '../chat-runtime.js';
import { chatStore } from '../chat-state.js';
import { channelsStore } from '../channels-state.js';
import { messagesStore } from '../messages-state.js';
import { contactsStore } from '../contacts-state.js';
import { groupAccessStore } from '../group-access-state.js';
import { profilesState } from '../profiles-runtime.js';
import { sessionStore } from '../session-state.js';
import { relayState } from '../relay-state.js';
import { sendingStore } from '../sending-runtime.js';
import { transportView } from '../transport-service.js';
import { EPHEMERAL_OPTIONS } from '../ephemeral-options.js';
import { isStarred, toggleStar } from '../stars.js';
import { pollVotes, pollOptionCount, pollLead, pollLeadLabel, castPollVote, sendPoll } from '../poll-service.js';
import { ephemeralLabel, applyEphemeral } from '../ephemeral-service.js';
import { msgSenderEmail } from '../sender-email.js';
import { groupsStore } from '../groups-runtime.js';
import { identityStore } from '../identity-state.js';
import { nameOf, avatarOf } from '../profile-service.js';
import { isIgnored as isIgnoredRule } from '../ignore-rules.js';
import { forwardTargets, startForward, doForward } from '../forward-service.js';
import { isBotChat } from '../bot-chats-service.js';
import { botCommandPalette as botCommandPaletteOf, applyBotCommand as applyBotCommandOf, onComposerTab as onComposerTabOf } from '../bot-commands-service.js';
import { insertEmoji, closeMobileChat, jumpToBottom, onMessagesScroll, openMessageMenu, onMessageTextClick } from '../chat-ui-service.js';
import { copyText, copyMessageText, copyMessageAll, exportAsJSON, exportAsTXT } from '../clipboard-service.js';
import { toggleReaction, toggleReactionPicker, addReaction } from '../reactions-service.js';
import { callEventLabel, callPillIcon, canCallBack, startCall, callBack } from '../calls-service.js';
import { onNoteDragStart, onNoteDragOver, onNoteDragLeave, onNoteDrop } from '../notes-service.js';
import { reportMessageContent } from '../report-content-service.js';
import { openAddMemberPopup } from '../group-members-service.js';
import { refreshGroupFull } from '../group-management-service.js';
import { trustMiniAppAuthor, installMiniapp, openMiniapp } from '../miniapp-service.js';
import { onBotCallback } from '../bot-ui-service.js';
import { downloadAttachmentFile, toggleVoiceNote, downloadDodAttachment as downloadDodAttachmentOf } from '../attachments-service.js';
import { blockSenderOfMessage, unblockActiveChat } from '../contact-block-service.js';
import { sendMessage, sendAudioMessage, handleFileSelect } from '../send-service.js';
import { sendGeoMessage } from '../geo.js';
import { copyChannelLink } from '../channels-service.js';
import { scrollPinnedToView, pinGroupMessage, unpinGroupMessage } from '../message-pin.js';
import { relayExplainDelivery } from '../relay-service.js';
import { openProOffer, startTrial } from '../settings-ui-service.js';
import { useI18n } from '../i18n.js';
import { openContactCard, openContactEdit } from '../profile-service.js';
import { cycleTransportPreference } from '../transport-service.js';
import { cancelEdit, startEditMessage, deleteMessage, deleteMessageForMe } from '../edits-service.js';
import { openUrl } from '../external-links.js';
import { isProActive } from '../pro-plan-service.js';
import { isMobileViewport } from '../viewport.js';
import Icon from './Icon.vue';
import ChatHeader from './ChatHeader.vue';
import MessageList from './MessageList.vue';
import MessageItem from './MessageItem.vue';
import EmojiPicker from './EmojiPicker.vue';
import PollDialog from './PollDialog.vue';
import ForwardDialog from './ForwardDialog.vue';
import AudioRecorder from './AudioRecorder.vue';

const uiForm = (key) => computed({
  get: () => uiStore.getFormField(key),
  set: (v) => uiStore.setFormField(key, v),
});
const uiModal = (key) => computed({
  get: () => uiStore.getModal(key),
  set: (v) => uiStore.setModal(key, v),
});
const activeChat = computed(() => chatStore.state.activeChat);
const activeChatType = computed(() => chatStore.state.activeChatType);
const currentGroup = computed(() => chatStore.state.currentGroup);
const currentChannel = computed(() => channelsStore.state.currentChannel);
const messages = computed(() => chatComposer.state.messages);
const editingMessage = uiForm('editingMessage');
const replyTo = uiForm('replyTo');
const reactionPickerMsgId = uiForm('reactionPickerMsgId');
const pinnedMsgId = computed({ get: () => uiStore.getFormField('pinnedMsgId') || null, set: (v) => uiStore.setFormField('pinnedMsgId', v || null) });
const pinnedPreview = computed({ get: () => uiStore.getFormField('pinnedPreview') || '', set: (v) => uiStore.setFormField('pinnedPreview', v || '') });
const currentEphemeralTtl = computed(() => messagesStore.state.currentEphemeralTtl);
const activeChatName = computed(() => {
  if (activeChat.value === '__notes__') return uiStore.tr('notes_self');
  if (activeChatType.value === 'group') return currentGroup.value?.name || activeChat.value;
  if (activeChatType.value === 'channel') return currentChannel.value?.name || activeChat.value;
  if (!activeChat.value) return '';
  const lp = (profilesState.localProfiles || {})[activeChat.value];
  if (lp && lp.name) return lp.name;
  const n = nameOf(activeChat.value);
  if (n && n !== activeChat.value) return n;
  const c = (contactsStore.state.contacts || []).find((c) => c.email === activeChat.value);
  return c ? c.name : activeChat.value;
});
const isGroupAdmin = computed(() =>
  activeChatType.value === 'group' && !!(groupAccessStore.state.access && groupAccessStore.state.access.can_manage));
const isIgnored = (email) => isIgnoredRule(contactsStore.state.ignoredUsers, identityStore.state.peerKeys, email);
const activeChatIgnored = computed(() =>
  activeChatType.value === 'chat' && !!activeChat.value && isIgnored(activeChat.value));

const showJumpToBottom = uiModal('showJumpToBottom');
const expCalls = computed({ get: () => !!uiStore.getFormField('expCalls'), set: (v) => uiStore.setFormField('expCalls', !!v) });
const quickReactions = computed(() => sessionStore.state.quickReactions);
const relayDeliveryMode = computed(() => relayState.state.relayDeliveryMode);
const currentView = computed({ get: () => uiStore.getFormField('currentView') || 'chats', set: (v) => uiStore.setFormField('currentView', v || 'chats') });
const isAndroid = computed(() => /android/i.test(navigator.userAgent || ''));
const mobileChatOpen = uiModal('mobileChatOpen');
const t = useI18n().t;
const membersLabel = (n) => useI18n().tnFor(undefined, 'member', n);
const instance = getCurrentInstance();
const downloadDodAttachment = (msg, attachment) => downloadDodAttachmentOf(msg, attachment, () => instance?.proxy?.$forceUpdate?.());
const openImageViewer = (attachment) => uiStore.setFormField('viewingImage', attachment);
const setReply = (msg) => uiStore.setFormField('replyTo', msg);
const cancelReply = () => uiStore.setFormField('replyTo', null);

const proActive = computed(() => isProActive(relayState.state.proState));
const isMobile = computed(() => isMobileViewport());
const trialBusy = computed({ get: () => !!uiStore.getFormField('trialBusy'), set: (v) => uiStore.setFormField('trialBusy', !!v) });
const voicePlayingId = computed({ get: () => uiStore.getFormField('voicePlayingId') || '', set: (v) => uiStore.setFormField('voicePlayingId', v || '') });
const botCommandPalette = computed(() => botCommandPaletteOf(newMessage.value || ''));
const messageInput = ref(null);
const applyBotCommand = (cmd) => applyBotCommandOf(cmd, () => nextTick(() => { if (messageInput.value) messageInput.value.focus(); }));
const onComposerTab = () => onComposerTabOf(botCommandPalette.value, (cmd) => applyBotCommand(cmd));

const filteredMessages = computed(() => {
  let list = messages.value || [];
  if (showStarredOnly.value) {
    const key = activeChat.value
      ? (activeChatType.value === 'group' && currentGroup.value ? 'group:' + currentGroup.value.id : activeChat.value)
      : '';
    const set = new Set((key && (uiStore.getFormField('starredMap') || {})[key]) || []);
    list = list.filter((m) => set.has(m.id));
  }
  if (!chatSearchQuery.value) return list;
  const q = String(chatSearchQuery.value).toLowerCase();
  return list.filter((m) => m.content && m.content.toLowerCase().includes(q));
});
const groupAvatars = computed(() => groupsStore.state.groupAvatars || {});
const groupIconMap = computed(() => groupsStore.state.groupIcons || {});
const channelAvatars = computed(() => channelsStore.state.channelAvatars || {});
const peerKeys = computed(() => identityStore.state.peerKeys || {});

const sending = computed(() => sendingStore.state.sending);
const transportPreference = computed({ get: () => uiStore.getFormField('transportPreference') || 'auto', set: (v) => uiStore.setFormField('transportPreference', v || 'auto') });
const transportChip = computed(() => transportView(transportPreference.value));
const ephemeralOptions = computed(() => EPHEMERAL_OPTIONS.map((o) => ({ ...o, label: uiStore.tr(o.labelKey) })));
const isAndroidClient = /Android/i.test(typeof navigator !== 'undefined' ? navigator.userAgent : '');

const relayLimitReached = computed(() => !!relayState.state.relayLimitReached);
const hasReplyQuote = (content) => MsgFormat.hasReplyQuote(content);
const replyQuote = (content) => MsgFormat.replyQuote(content);
const replyBody = (content) => MsgFormat.replyBody(content);
const replyPreview = (msg) => MsgFormat.replyPreview(msg && (msg.content || msg.text) || '');
const statusTitle = (msg) => MsgFormat.statusTitle(msg, (k) => uiStore.tr(k));
const linkify = (text) => MsgFormat.linkify(text);

const chatSearchQuery = uiForm('chatSearchQuery');
const dragOverNoteId = uiForm('dragOverNoteId');
const dragOverPos = uiForm('dragOverPos');
const draggedNoteId = uiForm('draggedNoteId');
const forwardTo = defineModel('forwardTo');
const messageMenu = uiForm('messageMenu');
const pollDialog = uiModal('pollDialog');
const showAudioRecorder = uiModal('showAudioRecorder');
const showChatSearch = uiModal('showChatSearch');
const showEmojiPicker = uiModal('showEmojiPicker');
const showEphemeralMenu = uiModal('showEphemeralMenu');
const showExportMenu = computed({ get: () => !!uiStore.getModal('showExportMenu'), set: (v) => uiStore.setModal('showExportMenu', !!v) });
const showGroupSettings = uiModal('showGroupSettings');
const showMembersList = uiModal('showMembersList');
const showStarredOnly = uiModal('showStarredOnly');
const newMessage = computed({ get: () => chatComposer.state.newMessage || '', set: (v) => chatComposer.setDraft(v) });

const props = defineProps([
]);
</script>
