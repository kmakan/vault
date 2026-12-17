// Правило «я админ текущей группы» и текущая группа — root-примитив.
import { chatStore } from './features/session-store.js';
import { groupAccessStore } from './features/group-access.js';

export function isGroupAdmin() {
  return chatStore.state.activeChatType === 'group'
    && !!(groupAccessStore.state.access && groupAccessStore.state.access.can_manage);
}
export function currentGroup() { return chatStore.state.currentGroup; }
