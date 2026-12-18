// Feature module: «звёзды» сообщений (избранное в чате).
//
// ADR-005 W3 (`t_b1bdbb99`), партия 7: логика уехала из App.vue. Состояние —
// у владельца форм (uiStore: карта «чат → id сообщений»), персист — в sqlite
// kv ('starred:<chatKey>'), счётчик — производный от карты.
import { db } from './api.js';
import { accountNamespace } from './identity.js';
import { uiStore, sessionStore, chatStore } from './features/session-store.js';

const starredMap = () => uiStore.getFormField('starredMap') || {};
const setStarredMap = (v) => uiStore.setFormField('starredMap', v);
const currentChatKey = () => {
  if (!chatStore.state.activeChat) return '';
  return chatStore.state.activeChatType === 'group' && chatStore.state.currentGroup
    ? 'group:' + chatStore.state.currentGroup.id
    : chatStore.state.activeChat;
};
const email = () => sessionStore.getCurrentEmail();

// Отмечено ли сообщение звездой.
export function isStarred(msg) {
  const key = currentChatKey();
  const set = new Set((key && starredMap()[key]) || []);
  return !!(msg && msg.id && set.has(msg.id));
}

// Переключить звезду: состояние обновляется сразу (новый объект — иначе Vue
// не увидит изменение), персист — следом.
export async function toggleStar(msg) {
  if (!msg || !msg.id) return;
  const key = currentChatKey();
  if (!key || key === '__notes__') return;
  const list = new Set(starredMap()[key] || []);
  if (list.has(msg.id)) list.delete(msg.id);
  else list.add(msg.id);
  // Реактивность: новый объект массива, иначе Vue не увидит изменение.
  setStarredMap({ ...starredMap(), [key]: Array.from(list) });
  try {
    const ns = await accountNamespace(email());
    if (list.size) await db.kvSet(ns, 'starred:' + key, JSON.stringify(Array.from(list)));
    else await db.kvDelete(ns, 'starred:' + key);
  } catch (e) { /* kv недоступен — живёт в памяти до перезапуска */ }
}

// Загрузить звёзды чата из kv.
export async function loadStarredFor(chatKey) {
  if (!chatKey || chatKey === '__notes__') return;
  try {
    const ns = await accountNamespace(email());
    const raw = await db.kvGet(ns, 'starred:' + chatKey);
    const arr = raw ? JSON.parse(raw) : [];
    setStarredMap({ ...starredMap(), [chatKey]: Array.isArray(arr) ? arr : [] });
  } catch (e) { /* тихо */ }
}
