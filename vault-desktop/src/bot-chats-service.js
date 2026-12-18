// Root-адаптер проверки «чат — бот» для компонентов.
import { botChatsState } from './bot-chats-runtime.js';
import { isBot } from './features/bot-chats.js';

export function isBotChat(chatKey) {
  return isBot(botChatsState.chats, chatKey);
}
