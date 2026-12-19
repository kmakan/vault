// Копирование и экспорт переписки — ADR-005 W3.
//
// Логика вынесена из App.vue: «скопировать сообщение» и «выгрузить чат» —
// это операции над данными, а не поведение компонента. Пять входных точек
// (копировать текст, копировать с цитатой, копировать целиком, экспорт в
// JSON, экспорт в TXT) отличаются только источником данных и форматом.
//
// Владельцы: chatStore (messages/activeChat), uiStore (меню экспорта, переводы).
// Буфер — src/clipboard.js; сборка — src/chatExport.js; цитата — message-format.
import * as Clipboard from '../clipboard.js';
import * as MsgFormat from '../message-format.js';
import { exportChatJSON, exportChatTXT, downloadFile } from '../chatExport.js';
import { uiStore } from '../ui-store.js';
import { chatStore } from '../chat-state.js';
const showAlert = (m) => { if (typeof alert === 'function') alert(m); };
const closeMenu = () => uiStore.setModal('showExportMenu', false);

// Скопировать текст в буфер обмена. Возвращает true, если скопировано.
export async function copyText(_deps, text) {
  if (await Clipboard.copyTextToClipboard(text)) {
    showAlert(uiStore.tr('copied'));
    return true;
  }
  showAlert(uiStore.tr('copy_failed'));
  return false;
}

// Скопировать сообщение с цитатой (как оно выглядит в чате).
export async function copyMessageText(_deps, msg) {
  if (!msg) return false;
  return copyText(null, MsgFormat.replyBody(msg.content || ''));
}

// Скопировать сообщение целиком (без цитаты).
export async function copyMessageAll(_deps, msg) {
  if (!msg) return false;
  return copyText(null, msg.content || '');
}

// Выгрузить чат в JSON.
export function exportAsJSON(_deps) {
  const chat = chatStore.state.activeChat;
  const json = exportChatJSON(chatStore.state.messages, chat);
  downloadFile(json, `vault-${chat}-${Date.now()}.json`, 'application/json');
  closeMenu();
}

// Выгрузить чат в TXT.
export function exportAsTXT(_deps) {
  const chat = chatStore.state.activeChat;
  const txt = exportChatTXT(chatStore.state.messages, chat);
  downloadFile(txt, `vault-${chat}-${Date.now()}.txt`, 'text/plain');
  closeMenu();
}
