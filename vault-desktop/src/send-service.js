// Root-адаптер отправки сообщений/файлов/аудио для компонентов.
// Владельцы состояния — root-сторы; App-эффекты (эфимеры/последняя отправка/watchdog) — через bindings.
import { sendMessage as featureSendMessage } from './features/send.js';
import { handleFileSelect as featureHandleFileSelect, sendAudioMessage as featureSendAudioMessage, encryptPeerVaultEnvelope } from './features/attachments.js';
import { resolveChatKey, isRecentDuplicate, buildReplyPayload, buildNoteMessage, buildSendingMessage } from './features/chat.js';
import { isPeerEncrypted } from './features/contacts.js';
import { buildEnvelope as featureBuildEnvelope } from './features/envelope-build.js';
import { markPending as featureMarkPending } from './features/history.js';
import { saveCurrentHistory as featureSaveHistory } from './features/history.js';
import { recordLocalEdit as featureRecordLocalEdit, sendEditEmail as featureSendEditEmail } from './features/edits.js';
import { publishChannelPost } from './features/channels.js';
import { saveDraft as featureSaveDraft } from './features/drafts.js';
import { compressImage as featureCompressImage } from './features/profiles.js';
import { chatComposer } from './chat-runtime.js';
import { chatStore } from './chat-state.js';
import { groupsStore } from './groups-runtime.js';
import { identityStore } from './identity-state.js';
import { contactsStore } from './contacts-state.js';
import { sendingStore } from './sending-runtime.js';
import { notesStore } from './notes-runtime.js';
import { sessionStore } from './features/session-store.js';
import { uiStore } from './ui-store.js';
import { isIgnored as isIgnoredRule } from './ignore-rules.js';
import { cancelEdit } from './edits-service.js';

let bindings = {};
export function setSendBindings(b) { bindings = Object.assign({}, bindings, b || {}); }

function saveHistory(chatKey) {
  return featureSaveHistory(sessionStore.getCurrentEmail(), chatKey, chatComposer);
}
function markPending(chatKey, msg) {
  return featureMarkPending({ setPendingOutgoing: (k, m) => sendingStore.setPendingOutgoing(k, m) }, chatKey, msg);
}
function currentEmail() { return sessionStore.getCurrentEmail(); }
function peerKeys() { return identityStore.state.peerKeys; }
function peerPqKeys() { return identityStore.state.peerPqKeys; }
function isIgnored(email) { return isIgnoredRule(contactsStore.state.ignoredUsers, peerKeys(), email); }
function sendEditEmail(msgId, text, action) {
  return featureSendEditEmail({
    activeChat: chatStore.state.activeChat,
    activeChatType: chatStore.state.activeChatType,
    currentGroup: chatStore.state.currentGroup,
    groupKeys: groupsStore.state.groupKeys,
    peerKeys: peerKeys(),
    peerPqKeys: peerPqKeys(),
    email: currentEmail(),
  }, msgId, text, action);
}
function scheduleEphemeral(msg, chatId) {
  return bindings.scheduleEphemeral ? bindings.scheduleEphemeral(msg, chatId) : undefined;
}

export async function sendMessage() {
  return featureSendMessage({
    resolveChatKey,
    isRecentDuplicate,
    buildReplyPayload,
    buildNoteMessage,
    buildSendingMessage,
    isPeerEncrypted,
    encryptPeerVaultEnvelope,
    sending: sendingStore,
    notes: notesStore,
    groupKeys: groupsStore.state.groupKeys,
    setGroupKey: (id, k) => groupsStore.setGroupKey(id, k),
    cryptoReady: identityStore.state.cryptoReady,
    getLastSend: () => (bindings.getLastSend ? bindings.getLastSend() : null),
    setLastSend: (v) => (bindings.setLastSend ? bindings.setLastSend(v) : undefined),
    getWatchdog: () => (bindings.getWatchdog ? bindings.getWatchdog() : null),
    setWatchdog: (t) => (bindings.setWatchdog ? bindings.setWatchdog(t) : undefined),
    editingMessage: uiStore.getFormField('editingMessage'),
    replyTo: uiStore.getFormField('replyTo'),
    cancelEdit: () => cancelEdit(),
    cancelReply: () => uiStore.setFormField('replyTo', null),
    saveDraft: () => featureSaveDraft(),
    isIgnored,
    buildEnvelope: (text, ttl) => featureBuildEnvelope(text, ttl),
    markPending,
    saveCurrentHistory: saveHistory,
    recordLocalEdit: (k, id, t, a) => featureRecordLocalEdit(currentEmail(), k, id, t, a),
    sendEditEmail,
    scheduleEphemeral,
    sendChannelPost: () => publishChannelPost(null),
  });
}

export async function sendAudioMessage(audioData) {
  return featureSendAudioMessage({
    resolveChatKey,
    notes: notesStore,
    groupKeys: groupsStore.state.groupKeys,
    cryptoReady: identityStore.state.cryptoReady,
    buildEnvelope: (p) => featureBuildEnvelope(p),
    markPending,
    saveCurrentHistory: saveHistory,
    hideAudioRecorder: () => uiStore.setModal('showAudioRecorder', false),
  }, audioData);
}

export async function handleFileSelect(event, options) {
  return featureHandleFileSelect({
    resolveChatKey,
    notes: notesStore,
    groupKeys: groupsStore.state.groupKeys,
    cryptoReady: identityStore.state.cryptoReady,
    buildEnvelope: (p, ttl, mt) => featureBuildEnvelope(p, ttl, mt),
    markPending,
    saveCurrentHistory: saveHistory,
    compressImage: (d, s, q) => featureCompressImage(d, s, q),
  }, event, options);
}
