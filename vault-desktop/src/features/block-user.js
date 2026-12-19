// Блокировка отправителя (E2E) из разных мест UI — ADR-005 W3.
// Владельцы: chatStore (активный чат/группа), uiStore (меню, тосты, tr),
// root-модули ../ignore-list.js (правила/хранение) и ../sender-email.js.
// Единственный эффект App-уровня — перерисовка открытого чата: hooks.loadMessages(chat).
import { isAddressIgnored, ignoreUser, unignoreUser } from '../ignore-list.js';
import { msgSenderEmail } from '../sender-email.js';
import { chatStore } from '../chat-state.js';
import { uiStore } from '../ui-store.js';

const activeChat = () => chatStore.state.activeChat;
const activeChatType = () => chatStore.state.activeChatType;
const currentGroup = () => chatStore.state.currentGroup;
function toastKey(key) { uiStore.toast(uiStore.tr(key)); }
function closeChatMenu() { uiStore.setFormField('chatMenu', { show: false, target: null }); }
function menuTarget() {
  const m = uiStore.getFormField('chatMenu');
  return (m && m.target && m.target.email) || '';
}
async function redraw(deps, chat) {
  if (deps && typeof deps.loadMessages === 'function') await deps.loadMessages(chat);
}

export async function toggleIgnoreContact(deps = {}) {
  const email = menuTarget();
  if (!email) return;
  const wasIgnored = isAddressIgnored(email);
  if (wasIgnored) {
    await unignoreUser(email);
    toastKey('ignore_off_toast');
  } else {
    await ignoreUser(email);
    // Открытый чат с ним: чистим экран от НОВЫХ (старые остаются),
    // иначе выглядело бы, что блок не работает.
    if (activeChatType() === 'chat' && activeChat() === email) {
      await redraw(deps, activeChat());
    }
    toastKey('ignore_on_toast');
  }
  closeChatMenu();
}

export async function unblockActiveChat(deps = {}) {
  if (activeChatType() !== 'chat' || !activeChat()) return;
  await unignoreUser(activeChat());
  toastKey('ignore_off_toast');
  await redraw(deps, activeChat());
}

export async function blockSenderOfMessage(deps, msg) {
  if (!msg || msg.from === 'me') return;
  const sender = msgSenderEmail(msg)
    || (activeChatType() === 'chat' ? activeChat() : '');
  if (!sender) return;
  if (isAddressIgnored(sender)) {
    await unignoreUser(sender);
    toastKey('ignore_off_toast');
  } else {
    await ignoreUser(sender);
    // Перестраиваем чат, если открыт с ним (1:1) — новые уже скрыты.
    if (activeChatType() === 'chat' && activeChat() === sender) {
      await redraw(deps, activeChat());
    }
    toastKey('ignore_on_toast');
  }
}

export async function blockUser(_deps, email) {
  const addr = arguments.length === 2 ? email : _deps;
  if (!currentGroup() || !addr) return;
  await ignoreUser(addr);
  toastKey('ignore_on_toast');
}

export async function unblockUser(_deps, email) {
  const addr = arguments.length === 2 ? email : _deps;
  if (!addr) return;
  await unignoreUser(addr);
  toastKey('ignore_off_toast');
}
