// Root-адаптер палитры команд бота для компонентов.
import { botCmdHintsState } from './bot-commands-runtime.js';
import { visibleHints, applyCommandTo, onComposerTab as featureOnComposerTab } from './features/bot-commands.js';
import { chatComposer } from './chat-runtime.js';

export function botCommandPalette(newMessage) {
  return visibleHints(newMessage, botCmdHintsState.hints);
}

export function applyBotCommand(cmd, focus) {
  return applyCommandTo({ setDraft: (v) => chatComposer.setDraft(v), focus }, cmd);
}
export function onComposerTab(palette, apply) {
  return featureOnComposerTab(palette, apply);
}
