// Правила закрепления сообщений группы — root-модуль (ADR-004).
// Состояние баннера — uiStore (pinnedMsgId/pinnedPreview), хранилище — kv
// ('pinned:<gid>'), форма pin-письма — примитив features/group-pin-wire.js.
import api, { db } from './api.js';
import crypto from './crypto.js';
import * as PinWire from './features/group-pin-wire.js';
import { readPinned } from './message-store.js';
import { uiStore, chatStore } from './features/session-store.js';
import { groupsStore } from './groups-runtime.js';
import { groupAccessStore } from './features/group-access.js';

export { readPinned };

export function pinnedMsgId() { return uiStore.getFormField('pinnedMsgId') || null; }
export function pinnedPreview() { return uiStore.getFormField('pinnedPreview') || ''; }
export function setPinned(msgId, preview) {
  uiStore.setFormField('pinnedMsgId', msgId || null);
  uiStore.setFormField('pinnedPreview', preview || '');
}
function isGroupAdmin() {
  return chatStore.state.activeChatType === 'group'
    && !!(groupAccessStore.state.access && groupAccessStore.state.access.can_manage);
}
function currentGroup() { return chatStore.state.currentGroup; }

export async function setPinnedState(groupId, pin) {
  if (pin && pin.msg_id) {
    await db.kvSet('anon', 'pinned:' + groupId, JSON.stringify({ msg_id: pin.msg_id, preview: pin.preview || '', ts: pin.ts || Date.now() }));
    setPinned(pin.msg_id, pin.preview || '');
  } else {
    await db.kvDelete('anon', 'pinned:' + groupId);
    setPinned(null, '');
  }
}

// Последний по дате pin-письмо авторитетно (unpin = пустой pin.msg_id).
export async function applyPinFromWire(groupId, pin) {
  const cur = await readPinned(groupId);
  if (pin.ts && cur && cur.ts && Number(pin.ts) < Number(cur.ts)) return;
  if (!pin.msg_id) {
    await setPinnedState(groupId, null);
  } else {
    await setPinnedState(groupId, { msg_id: pin.msg_id, preview: pin.preview, ts: pin.ts });
  }
}

export async function pinGroupMessage(msg) {
  if (!isGroupAdmin() || !currentGroup() || !msg || !msg.id) return;
  const gid = currentGroup().id;
  const currentlyPinned = await readPinned(gid);
  const decision = PinWire.buildPinDecision(msg, currentlyPinned);
  await setPinnedState(gid,
    decision.action === PinWire.PIN_ACTION.PIN ? decision : null);
  try {
    const groupKey = groupsStore.state.groupKeys[gid] || (await api.getMyGroupKey(gid))?.group_key;
    if (!groupKey) return;
    const content = await crypto.encryptWithGroupKey(
      JSON.stringify(PinWire.buildPinWirePayload(decision)), groupKey);
    await api.sendGroupMeta(gid, content);
  } catch (e) {
    console.error('pinGroupMessage failed:', e);
  }
}

export async function unpinGroupMessage() {
  if (!isGroupAdmin() || !currentGroup()) return;
  await pinGroupMessage({ id: pinnedMsgId(), content: '' });
}

export function scrollPinnedToView() {
  const el = typeof document !== 'undefined' ? document.querySelector('.messages') : null;
  if (!el) return;
  const t = el.querySelector('[data-msg-id="' + CSS.escape(String(pinnedMsgId() || '')) + '"]');
  if (!t) { el.scrollTo({ top: el.scrollHeight, behavior: 'smooth' }); return; }
  el.scrollTo({ top: t.offsetTop - 24, behavior: 'smooth' });
}
