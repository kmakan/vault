// Root-адаптер списка целей пересылки для компонентов.
import { forwardTargets as buildForwardTargets, startForward as featureStartForward, doForward as featureDoForward } from './features/forward.js';
import { contactsStore } from './contacts-state.js';
import { groupsStore } from './groups-runtime.js';
import { chatStore } from './chat-state.js';
import { uiStore } from './ui-store.js';
import { nameOf } from './profile-service.js';

export function forwardTargets() {
  return buildForwardTargets({
    contacts: contactsStore.state.contacts,
    groups: groupsStore.state.groups,
    activeChat: chatStore.state.activeChat,
    activeChatType: chatStore.state.activeChatType,
    currentGroup: chatStore.state.currentGroup,
    nameOf,
    t: (k) => uiStore.tr(k),
  });
}

export function startForward(msg) { return featureStartForward(null, msg); }

export function doForward(key) { return featureDoForward(null, key); }
