// Root-адаптер палитры команд бота для компонентов.
import { botCmdHintsState } from './bot-commands-runtime.js';
import { visibleHints } from './features/bot-commands.js';

export function botCommandPalette(newMessage) {
  return visibleHints(newMessage, botCmdHintsState.hints);
}
