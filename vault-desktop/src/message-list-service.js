// Root-правило фильтрации сообщений активного чата (поиск/избранное).
import { chatStore } from './chat-state.js';
import { chatComposer } from './chat-runtime.js';
import { uiStore } from './ui-store.js';

export function filteredMessages() {
  let list = chatComposer.state.messages || [];
  if (uiStore.getModal('showStarredOnly')) {
    const activeChat = chatStore.state.activeChat;
    const activeChatType = chatStore.state.activeChatType;
    const currentGroup = chatStore.state.currentGroup;
    const key = activeChat
      ? (activeChatType === 'group' && currentGroup ? 'group:' + currentGroup.id : activeChat)
      : '';
    const set = new Set((key && (uiStore.getFormField('starredMap') || {})[key]) || []);
    list = list.filter((m) => set.has(m.id));
  }
  const chatSearchQuery = uiStore.getFormField('chatSearchQuery');
  if (!chatSearchQuery) return list;
  const q = String(chatSearchQuery).toLowerCase();
  return list.filter((m) => m.content && m.content.toLowerCase().includes(q));
}
