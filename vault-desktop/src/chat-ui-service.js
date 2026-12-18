// Root-адаптер действий композера/прокрутки чата для компонентов.
export { insertEmoji } from './features/chat-ui-rules.js';
import { closeMobileChat as featureCloseMobileChat, jumpToBottom as featureJumpToBottom } from './features/chat-ui.js';

export function closeMobileChat() { return featureCloseMobileChat(null); }
export function jumpToBottom() { return featureJumpToBottom(null); }
