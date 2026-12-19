<template>
  <div
    :data-msg-id="msg.id"
    :class="['message', { own: msg.from === 'me', 'call-event': !!msg.callEvent, 'drag-over-before': dragOverId === msg.id && dragOverPos === 'before', 'drag-over-after': dragOverId === msg.id && dragOverPos === 'after' }]"
    :draggable="notes"
    @dragstart="$emit('note-drag-start', $event, msg)"
    @dragover="$emit('note-drag-over', $event, msg)"
    @dragleave="$emit('note-drag-leave', $event, msg)"
    @drop="$emit('note-drop', $event, msg)"
    @dragend="$emit('note-drag-end')"
    @click.stop="$emit('toggle-reaction-picker', msg.id)"
    @contextmenu.prevent="$emit('context-menu', $event, msg)"
  >
    <!-- Звонки: «пилюля» пропущенного/завершённого вызова
         Текст только через t.
         -->
    <div v-if="msg.callEvent" class="call-pill" :class="'call-pill--' + msg.callEvent.kind">
      <Icon :name="callPillIcon(msg)" :size="13" color="currentColor" />
      <span class="call-pill-label">{{ callEventLabel(msg) }}</span>
      <span class="call-pill-time">{{ msg.time }}</span>
      <button v-if="canCallBack(msg)" class="call-back-btn" :title="t('call_back')" @click.stop="$emit('call-back')">
        <Icon name="phone" :size="12" color="currentColor" />{{ t('call_back') }}
      </button>
    </div>
    <template v-else>
    <!-- Отправитель в групповом чате (имя/аватар из профиля) -->
    <div v-if="isGroup && msg.from !== 'me'" class="message-sender">
      <UserAvatar :email="senderOf(msg)" :avatarUrl="avatarOf(senderOf(msg))" :size="26" />
      <span class="message-sender-name">{{ nameOf(senderOf(msg)) }}</span>
    </div>
    <div class="message-content">
      <template v-if="msg.deleted">
        <Icon name="ban" :size="13" /> <span class="message-deleted">{{ t('message_deleted') }}</span>
      </template>
      <template v-else>
      <div v-if="hasReplyQuote(msg.content)" class="reply-quote">{{ replyQuote(msg.content) }}</div>
      <!-- Мини-приложение (M3.2): карточка вместо JSON-текста конверта -->
      <div v-if="msg.miniappBroken" class="miniapp-card miniapp-broken">
        <div class="miniapp-head"><Icon name="ban" :size="14" /> {{ t('miniapp_card_title') }}</div>
        <div class="miniapp-sub">{{ t('miniapp_broken_sub') }}</div>
      </div>
      <div v-else-if="msg.miniapp" class="miniapp-card">
        <div class="miniapp-head">
          <Icon name="square" :size="14" />
          <strong class="miniapp-name">{{ miniappName(msg) }}</strong>
          <span class="miniapp-ver">v{{ msg.miniapp.meta.version }}</span>
        </div>
        <div class="miniapp-sub">{{ msg.miniapp.meta.id }} · {{ miniappSize(msg.miniapp.size) }}</div>
        <div class="miniapp-trust" :class="'trust-' + miniappTrust(msg).kind">{{ miniappTrust(msg).text }}</div>
        <button
          v-if="msg.miniapp.trust === 'unknown' && msg.miniapp.pub"
          class="miniapp-btn ghost miniapp-trust-btn"
          @click.stop="$emit('miniapp-trust', msg)">{{ t('miniapp_trust_author_btn') }}</button>
        <div class="miniapp-actions">
          <button v-if="msg.miniapp.data" class="miniapp-btn" @click.stop="$emit('miniapp-install', msg)">{{ t('miniapp_install_btn') }}</button>
          <span v-else class="miniapp-sub">{{ t('miniapp_data_separate') }}</span>
          <button class="miniapp-btn ghost" @click.stop="$emit('miniapp-open', msg)">{{ t('miniapp_open_btn') }}</button>
        </div>
      </div>
      <!-- B2: кнопки бота. Текст сообщения рисует обычный пузырь, здесь —
           только действия: нажатие уходит боту конвертом `bot_callback`. -->
      <div v-if="msg.botUiBroken" class="bot-ui-broken">
        <Icon name="ban" :size="13" /> {{ t('bot_ui_broken_message') }}
      </div>
      <div v-else-if="msg.botUi && msg.botUi.buttons && msg.botUi.buttons.length" class="bot-ui-actions">
        <button
          v-for="b in msg.botUi.buttons"
          :key="b.id"
          class="bot-ui-btn"
          :disabled="!!msg.botUiBusy"
          @click.stop="$emit('bot-callback', { msg, button: b })"
        >{{ b.label }}</button>
      </div>
      <!-- Голосование: карточка вместо текста (poll-конверт) -->
      <div v-else-if="msg.poll" class="poll-card">
        <div class="poll-title"><Icon name="bar-chart" :size="14" /> {{ msg.poll.question }}</div>
        <button v-for="(opt, i) in msg.poll.options" :key="i"
                class="poll-option"
                :class="{ 'poll-option-mine': msg.poll.myVote === i, 'poll-option-lead': pollLead(msg.poll) === i }"
                :disabled="msg.poll.closed || msg.poll.myVote !== null"
                @click.stop="$emit('poll-vote', msg, i)">
          <span class="poll-option-label">{{ opt }}</span>
          <span class="poll-option-count" v-if="pollVotes(msg.poll).total">{{ pollOptionCount(msg.poll, i) }}</span>
          <span class="poll-check" v-if="msg.poll.myVote === i">✓</span>
        </button>
        <div class="poll-footer" v-if="pollVotes(msg.poll).total">
          {{ pollVotes(msg.poll).voters }} {{ t('poll_voted') }} · {{ pollLeadLabel(msg.poll) }}
        </div>
      </div>
      <span v-else-if="!msg.miniapp && !msg.miniappBroken" v-html="linkify(replyBody(msg.content))" @click="$emit('text-click')"></span>
      <span v-if="msg.edited" class="message-edited-badge" :title="t('edited')">✎</span>
      <!-- ADR-001 fix: DoD-карточка живёт только ПОКА данных нет.
           Раньше условие было `msg.attachment.isDod`, а fetchDodAttachment
           выставляет isImage/data/dodStatus='ready', но НЕ снимает isDod
           (он нужен как признак способа доставки и для кэша dodCache).
           Ветка DoD стояла выше ветки isImage, поэтому скачанная картинка
           навсегда оставалась именем файла. Теперь после докачки data есть →
           falls through в обычную ветку изображения/аудио/текста. -->
      <div v-else-if="msg.attachment && msg.attachment.isDod && !msg.attachment.data" class="attachment-preview attachment-dod">
        <div class="attachment-file" @click.stop="$emit('dod-download', msg, msg.attachment)">
          <Icon :name="msg.attachment.isImage ? 'image' : 'file'" :size="13" />
          {{ msg.attachment.name }} ({{ dodSizeLabel(msg.attachment) }})
          <span v-if="msg.attachment.dodStatus === 'loading'" class="attachment-dl-btn"><Icon name="download" :size="13" /> {{ t('dod_loading') }}</span>
          <span v-else-if="msg.attachment.dodStatus === 'error'" class="attachment-dl-btn dod-error"><Icon name="download" :size="13" /> {{ t('dod_retry') }}</span>
          <span v-else class="attachment-dl-btn"><Icon name="download" :size="13" /> {{ t('dod_download') }}</span>
        </div>
      </div>
      <div v-else-if="msg.attachment && msg.attachment.isImage" class="attachment-preview">
        <img :src="'data:' + msg.attachment.type + ';base64,' + msg.attachment.data"
             :alt="msg.attachment.name"
             class="attachment-image"
             @click="$emit('open-image', msg.attachment)" />
        <button class="attachment-dl-btn" @click.stop="$emit('download', msg.attachment)"><Icon name="download" :size="13" /> {{ t('download') }}</button>
      </div>
      <div v-else-if="msg.attachment && msg.attachment.isAudio" class="attachment-preview">
        <!-- Android: фоновый плеер (t_c1c44344) — <audio> в WebView глохнет
             при сворачивании, трек играет нативный MediaPlayer сервиса.
             Desktop (WebKitGTK): инлайн-плеер, свёрнутое окно не останавливает. -->
        <template v-if="isAndroidClient">
          <button class="voicenote-btn" :class="{ playing: voicePlayingId === msg.id }"
                  :title="voicePlayingId === msg.id ? (t('voice_stop')) : (t('voice_play'))"
                  @click.stop="$emit('voice-play', msg, msg.attachment)">
            <Icon :name="voicePlayingId === msg.id ? 'square' : 'play'" :size="15" />
            <span class="voicenote-label">{{ t('voice_message') }}</span>
          </button>
        </template>
        <audio v-else controls class="attachment-audio"
               :src="'data:' + msg.attachment.type + ';base64,' + msg.attachment.data"></audio>
        <button class="attachment-dl-btn" @click.stop="$emit('download', msg.attachment)"><Icon name="download" :size="13" /> {{ t('download') }}</button>
      </div>
      <div v-else-if="msg.attachment && msg.attachment.isText" class="attachment-preview">
        <pre class="attachment-text">{{ msg.attachment.textContent }}</pre>
        <button class="attachment-dl-btn" @click.stop="$emit('download', msg.attachment)"><Icon name="download" :size="13" /> {{ t('download') }}</button>
      </div>
      <div v-else-if="msg.attachment" class="attachment-preview">
        <div class="attachment-file" @click.stop="$emit('download', msg.attachment)">
          <Icon name="file" :size="13" /> {{ msg.attachment.name }} ({{ (msg.attachment.size / 1024).toFixed(1) }}KB)
          <span class="attachment-dl-btn"><Icon name="download" :size="13" /> {{ t('download') }}</span>
        </div>
      </div>
      </template>
      <div v-if="translation" class="message-translation">
        <span class="message-translation-label">{{ t('translate_label') }}</span>{{ translation.text }}
      </div>
    </div>
    <!-- Reply button (visible on hover) -->
    <button class="reply-btn" :title="t('chat_reply_to')" @click.stop="$emit('reply', msg)"><Icon name="reply" :size="13" /></button>
    <!-- Copy button (visible on hover) -->
    <button class="copy-btn" :title="t('copy_text')" @click.stop="$emit('copy-text', msg)"><Icon name="copy" :size="13" /></button>
    <!-- Pin — только админ группы (hover) -->
    <button v-if="isGroup && isAdmin" class="pin-btn" :title="t('pin_message')" @click.stop="$emit('pin', msg)"><Icon name="pin" :size="13" /></button>
    <!-- Edit/Delete — только свои сообщения (видны на hover) -->
    <button v-if="msg.from === 'me' && !msg.deleted" class="edit-btn" :title="t('edit_message')" @click.stop="$emit('edit', msg)"><Icon name="pencil" :size="13" /></button>
    <button v-if="msg.from === 'me' && !msg.deleted" class="delete-btn" :title="t('delete_message')" @click.stop="$emit('delete', msg)"><Icon name="trash" :size="13" /></button>
    <!-- Reactions -->
    <div class="message-reactions" v-if="msg.reactions && msg.reactions.length">
      <span
        v-for="(r, ri) in msg.reactions"
        :key="ri"
        class="reaction-badge"
        @click.stop="$emit('toggle-reaction', msg.id, r)"
      >{{ r }}</span>
    </div>
    <div class="message-footer">
      <!-- Пометка «Избранное»: звёздочка рядом с временем -->
      <Icon v-if="isStarred(msg)" name="star" :size="11" cls="msg-starred-icon" />
      <div class="message-time">{{ msg.time }}</div>
      <!-- Статус — маленький цветной кружок (без текста, чтобы не
           путаться с языками): красный=отправка, жёлтый=отправлено,
           зелёный=доставлено, синий=просмотрено -->
      <span
        v-if="msg.from === 'me'"
        class="message-status-dot"
        :class="msg.status || 'sent'"
        :title="statusTitle(msg)"
      ></span>
    </div>
    <!-- Reaction picker popup -->
    <div
      v-if="reactionPickerId === msg.id"
      class="reaction-picker"
      @click.stop
    >
      <button v-for="emoji in quickReactions" :key="emoji" class="reaction-emoji" @click="$emit('add-reaction', msg.id, emoji)">{{ emoji }}</button>
    </div>
    </template>
  </div>
</template>

<script setup>
import { computed } from 'vue'
import { useI18n } from '../i18n.js'
import Icon from './Icon.vue'
import UserAvatar from './UserAvatar.vue'
import * as MsgFormat from '../message-format.js'
import { chatStore } from '../chat-state.js'
import { uiStore } from '../ui-store.js'
import { sessionStore } from '../session-state.js'
import { groupAccessStore } from '../group-access-state.js'
import { nameOf, avatarOf } from '../profile-service.js'
import { msgSenderEmail } from '../sender-email.js'
import { isStarred } from '../stars.js'
import { callPillIcon, callEventLabel, canCallBack } from '../calls-service.js'
import { pollLead, pollVotes, pollOptionCount, pollLeadLabel } from '../poll-service.js'

// Карточка сообщения (Этап 3 декомпозиции App.vue): презентационный
// компонент — текст/вложения/опросы/reactions/статусы рендерятся здесь,
// вся логика (шифрование, отправка, drag-заметок) остаётся в App +
// features/*.js и дёргается событиями.
const { t } = useI18n()

// Download-on-demand: человекочитаемый размер для карточки (МБ для
// крупных — DoD-файлы всегда >1МБ по порогу отправки).
function dodSizeLabel(att) {
  const mb = (att.size || 0) / 1024 / 1024;
  return mb >= 1 ? mb.toFixed(1) + 'MB' : ((att.size || 0) / 1024).toFixed(1) + 'KB';
}

const props = defineProps({
  msg: { type: Object, required: true },
})
const uiForm = (key) => computed({ get: () => uiStore.getFormField(key), set: (v) => uiStore.setFormField(key, v) })
const activeChatType = computed(() => chatStore.state.activeChatType)
const isGroup = computed(() => activeChatType.value === 'group')
const isAdmin = computed(() => isGroup.value && !!(groupAccessStore.state.access && groupAccessStore.state.access.can_manage))
const notes = computed(() => chatStore.state.activeChat === '__notes__')
const dragOverId = uiForm('dragOverNoteId')
const dragOverPos = uiForm('dragOverPos')
const reactionPickerId = uiForm('reactionPickerMsgId')
const quickReactions = computed(() => sessionStore.state.quickReactions)
const isAndroidClient = /Android/i.test(typeof navigator !== 'undefined' ? navigator.userAgent : '')
const voicePlayingId = uiForm('voicePlayingId')
const translations = uiForm('translations')
const translation = computed(() => (translations.value || {})[props.msg.id] || null)
const senderOf = (msg) => msgSenderEmail(msg)
const linkify = (text) => MsgFormat.linkify(text)
const replyBody = (content) => MsgFormat.replyBody(content)
const replyQuote = (content) => MsgFormat.replyQuote(content)
const hasReplyQuote = (content) => MsgFormat.hasReplyQuote(content)
const statusTitle = (msg) => MsgFormat.statusTitle(msg, (k) => uiStore.tr(k))

/**
 * Подпись автора в человеческом виде. Правило: непроверенный автор — это не
 * «наверное нормально», а явное предупреждение до установки.
 */
/**
 * Имя мини-приложения на языке интерфейса: пакет несёт `names` (ru/en/zh), а
 * `name` — запасной вариант. Без этого карточка в чате оставалась русской при
 * китайском интерфейсе (видно на устройстве).
 */
function miniappName(msg) {
  const meta = (msg && msg.miniapp && msg.miniapp.meta) || {};
  const lang = String(useI18n().currentLocale.value || 'en').slice(0, 2);
  const names = meta.names || {};
  return names[lang] || names.en || meta.name || '';
}

function miniappTrust(msg) {
  const tr = t;
  const t = (msg && msg.miniapp && msg.miniapp.trust) || 'unsigned';
  const fp = (msg && msg.miniapp && msg.miniapp.fingerprint) || '';
  switch (t) {
    case 'self': return { kind: 'ok', text: tr('miniapp_signed_self') };
    case 'known': return { kind: 'ok', text: tr('miniapp_signed_by', { fp }) };
    case 'unknown': return { kind: 'warn', text: tr('miniapp_author_unverified', { fp }) };
    default: return { kind: 'warn', text: tr('miniapp_unsigned') };
  }
}

/** Размер пакета для карточки: «3.1 КБ» вместо голых байт. */
function miniappSize(bytes) {
  const n = Number(bytes) || 0;
  const tr = t;
  if (n < 1024) return tr('size_b', { v: n });
  if (n < 1024 * 1024) return tr('size_kb', { v: (n / 1024).toFixed(1) });
  return tr('size_mb', { v: (n / (1024 * 1024)).toFixed(1) });
}

defineEmits([
  'context-menu', 'toggle-reaction-picker', 'toggle-reaction', 'add-reaction',
  'note-drag-start', 'note-drag-over', 'note-drag-leave', 'note-drop', 'note-drag-end',
  'reply', 'copy-text', 'pin', 'edit', 'delete', 'poll-vote',
  'miniapp-install', 'miniapp-open', 'miniapp-trust',
  'open-image', 'download', 'text-click', 'call-back', 'dod-download', 'voice-play',
])
</script>

<style scoped>
/* Кнопки бота: не «пульт управления», а компактный ряд действий под сообщением.
   Переполнение — переносом строк, а не горизонтальной прокруткой: на телефоне
   горизонтальный скролл внутри пузыря легко принять за обычный текст. */
.bot-ui-actions {
  display: flex; flex-wrap: wrap; gap: 6px; margin-top: 8px;
}
.bot-ui-btn {
  padding: 6px 12px; border-radius: var(--radius-full, 999px);
  border: 1px solid var(--accent, #8b5cf6); background: transparent;
  color: inherit; font-size: 13px; cursor: pointer; line-height: 1.2;
}
.bot-ui-btn:hover:not(:disabled) { background: rgba(139, 92, 246, .16); }
.bot-ui-btn:active:not(:disabled) { transform: scale(.98); }
.bot-ui-btn:disabled { opacity: .5; cursor: default; }
.bot-ui-broken { display: flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted, #8b93a1); }

.miniapp-card {
  border: 1px solid rgba(255, 255, 255, 0.12);
  border-radius: 10px;
  padding: 10px 12px;
  margin: 2px 0;
  background: rgba(255, 255, 255, 0.04);
  max-width: 320px;
}
.miniapp-head { display: flex; align-items: center; gap: 6px; font-size: 14px; }
.miniapp-name { font-weight: 600; }
.miniapp-ver { font-size: 11px; opacity: 0.6; }
.miniapp-sub { font-size: 11px; opacity: 0.6; margin-top: 2px; }
.miniapp-trust { font-size: 11px; margin-top: 4px; }
.miniapp-trust.trust-ok { color: #86c58b; }
.miniapp-trust.trust-warn { color: #f59e0b; }
.miniapp-trust-btn { margin-top: 6px; }
.miniapp-actions { display: flex; align-items: center; gap: 8px; margin-top: 8px; }
.miniapp-btn {
  border: 0; border-radius: 7px; padding: 5px 10px; color: #fff; font-size: 12px; cursor: pointer;
  background: linear-gradient(135deg, var(--accent-primary, #6366f1), var(--accent-secondary, #818cf8));
}
.miniapp-btn:hover { filter: brightness(1.07); }
.miniapp-btn.ghost { background: none; border: 1px solid rgba(255, 255, 255, 0.18); color: inherit; }
.miniapp-broken { border-color: rgba(242, 119, 122, 0.5); }
 .message-translation {
  margin-top: 6px;
  padding-top: 6px;
  border-top: 1px dashed rgba(148, 163, 184, 0.35);
  font-size: 13px;
  color: var(--text-secondary, #94a3b8);
  white-space: pre-wrap;
}
.message-translation-label {
  margin-right: 6px;
  font-size: 10px;
  text-transform: uppercase;
  letter-spacing: 0.4px;
  color: var(--text-muted, #64748b);
}
</style>

<!-- Стили карточки (.message*, call-pill, attachment*, reaction*, poll-card
     внутри сообщения) — scoped здесь; глобально в App.vue пока остаются
     правила media/touch, трогающие .message-content (перейдут с поздними
     шагами). -->
