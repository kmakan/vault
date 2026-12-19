// Root-адаптер действий композера/прокрутки чата для компонентов.
export { insertEmoji } from './features/chat-ui-rules.js';
import { closeMobileChat as featureCloseMobileChat, jumpToBottom as featureJumpToBottom, onMessagesScroll as featureOnMessagesScroll, openMessageMenu as featureOpenMessageMenu, onMessageTextClick as featureOnMessageTextClick, closeChatMenu as featureCloseChatMenu } from './features/chat-ui.js';

export function closeMobileChat() { return featureCloseMobileChat(null); }
export function jumpToBottom() { return featureJumpToBottom(null); }

export function onMessagesScroll() { return featureOnMessagesScroll(null); }
export function openMessageMenu(event, msg) { return featureOpenMessageMenu(null, event, msg); }
export function onMessageTextClick(e) { return featureOnMessageTextClick(null, e); }

export function closeChatMenu() { return featureCloseChatMenu(null); }
