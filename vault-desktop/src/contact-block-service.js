// Root-адаптер блокировки отправителя для компонентов.
// Эффект App-уровня (перерисовка открытого чата) — через bindings.
import { unblockActiveChat as featureUnblock, blockSenderOfMessage as featureBlock } from './features/block-user.js';

let bindings = {};
export function setContactBlockBindings(b) { bindings = Object.assign({}, bindings, b || {}); }
function deps() {
  return { loadMessages: (chat) => (bindings.loadMessages ? bindings.loadMessages(chat) : undefined) };
}
export async function unblockActiveChat() { return featureUnblock(deps()); }
export async function blockSenderOfMessage(msg) { return featureBlock(deps(), msg); }
