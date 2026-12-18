// Root-правило имени активного чата (общее для ChatArea и ChatHeader).
import { chatStore } from './chat-state.js';
import { channelsStore } from './channels-state.js';
import { profilesState } from './profiles-runtime.js';
import { contactsStore } from './contacts-state.js';
import { uiStore } from './ui-store.js';
import { nameOf } from './profile-service.js';

export function activeChatName() {
  const activeChat = chatStore.state.activeChat;
  const activeChatType = chatStore.state.activeChatType;
  const currentGroup = chatStore.state.currentGroup;
  const currentChannel = channelsStore.state.currentChannel;
  if (activeChat === '__notes__') return uiStore.tr('notes_self');
  if (activeChatType === 'group') return currentGroup?.name || activeChat;
  if (activeChatType === 'channel') return currentChannel?.name || activeChat;
  if (!activeChat) return '';
  const lp = (profilesState.localProfiles || {})[activeChat];
  if (lp && lp.name) return lp.name;
  const n = nameOf(activeChat);
  if (n && n !== activeChat) return n;
  const c = (contactsStore.state.contacts || []).find((c) => c.email === activeChat);
  return c ? c.name : activeChat;
}
