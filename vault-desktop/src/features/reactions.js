// Feature module: реакции на сообщения. Этап 5 декомпозиции App.vue —
// инкапсуляция фич-доменов (ctx-паттерн Этапа 1/4: чистые функции,
// получают компонент как `ctx`, все зависимости явные).
//
// Хранилище: localStorage "vault-reactions-<email>" {chatKey:{msg_id:[{emoji,user}]}}
// — поллинг перерисовывает сообщения из почты, без хранилища реакции
// исчезали через 30 сек даже у отправителя.
// Wire: сигнал-письмо {react:1, msg_id, emoji, action} (как голоса poll).
//
// ADR-001: зависимости в сигнатуре — email/чат/релей/api/crypto явно,
// а не `ctx` целиком. Функции мутируют переданный chat/msg-объекты
// и localStorage; setReactionPickerMsgId — setter для UI-состояния.

import { chatComposer as chatOwner } from '../chat-runtime.js';
import api from '../api.js';
import crypto from '../crypto.js';
import { sessionStore } from '../session-state.js';
import { chatStore } from '../chat-state.js';
import { uiStore } from '../ui-store.js';
import { groupsStore } from '../groups-runtime.js';
import { identityStore } from './identity-store.js';

const rEmail = (deps) => (deps && typeof deps.email === 'function' ? deps.email() : (deps && typeof deps.email === 'string' ? deps.email : sessionStore.getCurrentEmail()));
const rActiveChat = (deps) => (deps && typeof deps.activeChat === 'function' ? deps.activeChat() : (deps && typeof deps.activeChat === 'string' ? deps.activeChat : chatStore.state.activeChat));
const rPicker = (deps) => (deps && typeof deps.reactionPickerMsgId === 'function' ? deps.reactionPickerMsgId() : uiStore.getFormField('reactionPickerMsgId'));
const rSetPicker = (deps, v) => (deps && typeof deps.setReactionPickerMsgId === 'function' ? deps.setReactionPickerMsgId(v) : uiStore.setFormField('reactionPickerMsgId', v));
const defaultCtx = () => ({
  activeChatType: chatStore.state.activeChatType || '1:1',
  currentGroup: chatStore.state.currentGroup,
  groupKeys: groupsStore.state.groupKeys || {},
  peerKeys: identityStore.state.peerKeys || {},
  peerPqKeys: identityStore.state.peerPqKeys || {},
  activeChat: chatStore.state.activeChat,
});
const rSend = (deps, msgId, emoji, action) => (
  deps && typeof deps.sendReactionEmail === 'function'
    ? deps.sendReactionEmail(msgId, emoji, action)
    : sendReactionEmail(defaultCtx(), msgId, emoji, action)
);

export function reactionsStorageKey(email) {
  return 'vault-reactions-' + (email || 'anon');
}

export function loadStoredReactions(email) {
  try {
    return JSON.parse(localStorage.getItem(reactionsStorageKey(email)) || '{}');
  } catch (e) {
    return {};
  }
}

export function saveStoredReactions(email, data) {
  try {
    localStorage.setItem(reactionsStorageKey(email), JSON.stringify(data));
  } catch (e) {
    console.error('Failed to save reactions:', e);
  }
}

// Мерж сохранённых реакций + реакций из писем (wireReactions: msg_id ->
// [{emoji, user, action}]). Результат пишется в хранилище и в msg.reactions.
export function applyReactions({ email }, list, chatKey, wireReactions) {
  const stored = loadStoredReactions(email);
  const chatReactions = stored[chatKey] || {};
  if (wireReactions && Object.keys(wireReactions).length) {
    for (const [msgId, reactions] of Object.entries(wireReactions)) {
      const cur = chatReactions[msgId] || [];
      for (const r of reactions) {
        const idx = cur.findIndex(x => x.emoji === r.emoji && x.user === r.user);
        if (r.action === 'remove') {
          if (idx >= 0) cur.splice(idx, 1);
        } else if (idx < 0) {
          cur.push({ emoji: r.emoji, user: r.user });
        }
      }
      if (cur.length) chatReactions[msgId] = cur;
      else delete chatReactions[msgId];
    }
    stored[chatKey] = chatReactions;
    saveStoredReactions(email, stored);
  }
  for (const msg of list) {
    const rs = chatReactions[msg.id];
    msg.reactions = rs ? [...new Set(rs.map(r => r.emoji))] : [];
  }
}

// Отправить реакцию письмом (транспорт E2E). Ошибки — не критичны.
export function sendReactionEmail(context, msgId, emoji, action) {
  const { activeChatType, currentGroup, groupKeys, peerKeys, peerPqKeys, activeChat } = Object.assign({}, defaultCtx(), context || {});
  const payload = JSON.stringify({ react: 1, msg_id: msgId, emoji, action });
  (async () => {
    try {
      if (activeChatType === 'group' && currentGroup) {
        const groupKey = (groupKeys || {})[currentGroup.id];
        if (!groupKey) return;
        const content = await crypto.encryptWithGroupKey(payload, groupKey);
        await api.sendGroupReact(currentGroup.id, content);
      } else if (activeChat && (peerKeys || {})[activeChat]) {
        crypto.setPeerPublicKey(peerKeys[activeChat], peerPqKeys && peerPqKeys[activeChat]);
        const content = await crypto.encryptVault(payload);
        await api.sendReaction(activeChat, content);
      }
    } catch (e) {
      console.error('Failed to send reaction email:', e);
    }
  })();
}

// deps: { chat, reactionPickerMsgId(), setReactionPickerMsgId(v) }
// Состояние пикера — у владельца форм (uiStore), ADR-005 W3 п.3. Сеттер
// вызывается ЗДЕСЬ: обработчик события в Vue отбрасывает возвращаемое значение,
// поэтому «вернуть и надеяться» = пикер никогда не откроется (регрессия
// рефакторинга 49861f5).
export function toggleReactionPicker(deps, msgId) {
  const chat = chatOwner;
  const current = rPicker(deps);
  // Пилюли звонков — не сообщения: реакции на них не нужны.
  // chat.byId возвращает null/undefined вне активного чата — optional access.
  const m = chat && typeof chat.byId === 'function' ? chat.byId(msgId) : null;
  if (m && m.callEvent) return current;
  // Если пользователь выделял текст (копирование) — клик не открывает пикер.
  try {
    const sel = window.getSelection && window.getSelection();
    if (sel && String(sel).length > 0) return current;
  } catch (e) { /* ignore */ }
  const next = current === msgId ? null : msgId;
  // Сеттер вызывается ЗДЕСЬ: обработчик @click отбрасывает возврат функции.
  if (deps && typeof deps.setReactionPickerMsgId === 'function') {
    deps.setReactionPickerMsgId(next);
  } else {
    uiStore.setFormField('reactionPickerMsgId', next);
  }
  return next;
}

// deps: { email(), chat, activeChat(), sendReactionEmail, setReactionPickerMsgId(v) }
export function addReaction(deps, msgId, emoji) {
  const email = rEmail(deps);
  const chat = chatOwner;
  const activeChat = rActiveChat(deps);
  const sendReactionEmail = (m, e, a) => rSend(deps, m, e, a);
  const setReactionPickerMsgId = (v) => rSetPicker(deps, v);
  if (chat && typeof chat.patch === 'function') {
    chat.patch(msgId, (msg) => {
      if (!msg.reactions) msg.reactions = [];
      if (!msg.reactions.includes(emoji)) msg.reactions.push(emoji);
    });
  }
  const chatKey = activeChat;
  const stored = loadStoredReactions(email);
  const chatReactions = stored[chatKey] || {};
  const cur = chatReactions[msgId] || [];
  if (!cur.some(r => r.emoji === emoji && r.user === email)) {
    cur.push({ emoji, user: email });
  }
  chatReactions[msgId] = cur;
  stored[chatKey] = chatReactions;
  saveStoredReactions(email, stored);
  sendReactionEmail(msgId, emoji, 'add');
  if (typeof setReactionPickerMsgId === 'function') setReactionPickerMsgId(null);
}

export function toggleReaction(deps, msgId, emoji) {
  const email = rEmail(deps);
  const activeChat = rActiveChat(deps);
  const sendReactionEmail = (m, e, a) => rSend(deps, m, e, a);
  const chat = chatOwner;
  if (chat && typeof chat.patch === 'function') {
    chat.patch(msgId, (msg) => {
      if (!msg.reactions) return;
      const idx = msg.reactions.indexOf(emoji);
      if (idx >= 0) msg.reactions.splice(idx, 1);
    });
  }
  const chatKey = activeChat;
  const stored = loadStoredReactions(email);
  const chatReactions = stored[chatKey] || {};
  const cur = chatReactions[msgId] || [];
  const ri = cur.findIndex(r => r.emoji === emoji && r.user === email);
  if (ri >= 0) {
    cur.splice(ri, 1);
    if (cur.length) chatReactions[msgId] = cur;
    else delete chatReactions[msgId];
    stored[chatKey] = chatReactions;
    saveStoredReactions(email, stored);
    sendReactionEmail(msgId, emoji, 'remove');
  }
}
