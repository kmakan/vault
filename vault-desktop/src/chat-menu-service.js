// Root-адаптер действий контекстного меню чата для компонентов.
export { flagKey, chatFlagOf, setChatFolder, createChatFolder, toggleArchive, toggleMute } from './features/folders.js';
export { channelById, copyChannelLinkById, deleteChannelConfirmed, renameChannel } from './channels-service.js';
export { toggleIgnoreContact } from './contact-block-service.js';
export { closeChatMenu } from './chat-ui-service.js';
export { isMuted } from './unread-service.js';
export { chatFoldersList } from './sidebar-service.js';
import { isIgnored as isIgnoredRule } from './ignore-rules.js';
import { contactsStore } from './contacts-state.js';
import { identityStore } from './identity-state.js';
export function isIgnored(email) {
  return isIgnoredRule(contactsStore.state.ignoredUsers, identityStore.state.peerKeys, email);
}
