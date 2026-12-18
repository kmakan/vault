// Root-адаптер вычислений списка чатов боковой панели.
import { contactsStore } from './contacts-state.js';
import { groupsStore } from './groups-runtime.js';
import { foldersStore } from './features/folders-store.js';
import { sortedFolderNames } from './features/folders.js';
import { uiStore } from './ui-store.js';
import { nameOf } from './profile-service.js';
import { isRecentlySeen as featureIsRecentlySeen } from './features/profiles.js';
import { isOnline as featureIsOnline } from './features/presence.js';

export function filteredContacts() {
  let list = (contactsStore.state.contacts || []).filter((c) =>
    !!(foldersStore.state.chatFlags[c.email.toLowerCase()] || {}).archived === !!uiStore.getModal('showArchived'));
  const activeFolder = uiStore.getFormField('activeFolder') || '';
  if (activeFolder) {
    list = list.filter((c) => (foldersStore.state.chatFlags[c.email.toLowerCase()] || {}).folder === activeFolder);
  }
  const q = uiStore.getSearchQuery();
  if (!q) return list;
  const query = String(q).toLowerCase();
  return list.filter((c) => c.email.toLowerCase().includes(query) || nameOf(c.email).toLowerCase().includes(query));
}

export function filteredGroups() {
  const activeFolder = uiStore.getFormField('activeFolder') || '';
  const showArchived = !!uiStore.getModal('showArchived');
  let list = (groupsStore.state.groups || []).filter((g) =>
    !!(foldersStore.state.chatFlags['group:' + g.id] || {}).archived === showArchived);
  if (activeFolder) {
    list = list.filter((g) => (foldersStore.state.chatFlags['group:' + g.id] || {}).folder === activeFolder);
  }
  return list;
}

export function hasArchivedChats() {
  return Object.values(foldersStore.state.chatFlags || {}).some((f) => f && f.archived);
}

export function chatFoldersList() {
  return sortedFolderNames(foldersStore.state.chatFoldersNames || []);
}

export function isRecentlySeen(email) {
  return featureIsRecentlySeen(contactsStore.state.lastSeenMap || {}, email);
}

export function isOnline(email) {
  return featureIsOnline(contactsStore.state.lastSeenMap || {}, email);
}
