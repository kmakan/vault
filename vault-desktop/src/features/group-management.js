// Управление группой: перечитывание, аватар, отпечатки, выход и удаление —
// ADR-005 W3.
//
// Логика вынесена из App.vue. Восемь операций, которые меняют или читают
// состояние группы; между собой они связаны тем, что все работают с ОДНОЙ
// группой (текущей) и одним её составом.
//
// ПРАВИЛО ПРО ОТПЕЧАТКИ (emailSharesFingerprint): два адреса могут указывать
// на одного и того же человека — смена почты оставляет старый адрес в
// peer_keys с тем же публичным ключом. Поэтому «участник группы» и
// «адрес» — не одно и то же: сравнивать надо ключи, а не строки.
// Сам отпечаток участника и его починку считает мост: здесь остаётся только
// вопрос «один ли это человек по двум адресам» для списка контактов.
//
// deps (ADR-001 R3): всё, что нужно снаружи, — явными параметрами:
//   group() / groups() / activeChat() — что открыто;
//   setGroups(list) / setCurrentGroup(v) / setActiveChat(v) / setGroupSettings(v)
//     — запись состояния (владельцы состояния — ADR-004);
//   chat.set([]) — очистка чата;
//   peerKeys / groupKeys / cryptoReady — ключи;
//   api.* — серверные операции; db.kvSet — локальное хранилище;
//   broadcastGroupMeta(groupId, payload) — рассылка мета-писем участникам
//     (features/group-meta-broadcast.js — приходит через deps: фича не знает
//     про фичу);
//   (починка отпечатков — команда моста groups_backfill_member_fingerprints);
//   fileToAvatarDataUrl(file, kind) / avatarTooBig(size) — обработка картинки;
//   alert(msg) / tr(key) — обратная связь.
import { chatComposer as chatOwner } from '../chat-runtime.js';
import { emailsShareFingerprint } from '../fingerprint-rule.js';
import { invoke } from '@tauri-apps/api/core';
import api, { db } from '../api.js';
import * as AvatarImage from '../avatar-image.js';
import { chatStore } from '../chat-state.js';
import { uiStore } from '../ui-store.js';
import { groupsStore } from '../groups-runtime.js';
import { identityStore } from './identity-store.js';

let gmBindings = {};
export function setGroupManagementBindings(b) { gmBindings = Object.assign({}, gmBindings, b || {}); }
const gcall = (name, ...args) => (gmBindings[name] ? gmBindings[name](...args) : undefined);

export function defaultGroupManagementDeps() {
  return {
    group: () => chatStore.state.currentGroup,
    groups: () => groupsStore.state.groups,
    setGroups: (list) => { groupsStore.state.groups = list || []; },
    setCurrentGroup: (v) => chatStore.setCurrentGroup(v),
    setGroupSettings: (v) => uiStore.setModal('showGroupSettings', v),
    activeChat: () => chatStore.state.activeChat,
    setActiveChat: (v) => chatStore.setActiveChat(v),
    peerKeys: () => identityStore.state.peerKeys,
    groupKeys: () => groupsStore.state.groupKeys,
    cryptoReady: () => identityStore.state.cryptoReady,
    api,
    db,
    refreshGroupAccess: () => gcall('refreshGroupAccess'),
    loadGroupMessages: (id, force) => gcall('loadGroupMessages', id, force),
    scrollToBottom: (smooth) => gcall('scrollToBottom', smooth),
    setGroupAvatar: (id, av) => groupsStore.setGroupAvatar(id, av),
    setNewGroupAvatar: (av) => uiStore.setFormField('newGroupAvatar', av),
    avatarTooBig: (size) => AvatarImage.avatarTooBig(size),
    fileToAvatarDataUrl: (file, kind) => AvatarImage.fileToAvatarDataUrl(file, kind),
    GROUP_AVATAR: AvatarImage.GROUP_AVATAR,
    broadcastGroupMeta: (groupId, payload, context) => gcall('broadcastGroupMeta', groupId, payload, context),
    alert: (msg) => { if (typeof alert === 'function') alert(msg); },
    tr: (key) => uiStore.tr(key),
  };
}

// Перечитать сообщения группы (с полным пересканированием) и прокрутить вниз.
export async function refreshGroupFull(deps) {
  deps = Object.assign(defaultGroupManagementDeps(), deps || {});
  const group = deps.group();
  if (!group) return;
  await deps.loadGroupMessages(group.id, true);
  deps.scrollToBottom(false);
}

// Перечитать состав участников.
export async function refreshGroupMembers(deps) {
  deps = Object.assign(defaultGroupManagementDeps(), deps || {});
  const group = deps.group();
  if (!group) return;
  try {
    group.members = await deps.api.getGroupMembers(group.id);
    // Состав перечитан — права могли измениться (принят новый участник,
    // роль из свежего инвайта). Вопрос «что мне можно» — к мосту.
    await deps.refreshGroupAccess();
  } catch (e) {
    console.error('refreshGroupMembers failed:', e);
  }
}

// Выбран файл аватара НОВОЙ группы (черновик) — в превью.
export async function onNewGroupAvatarSelected(deps, e) {
  deps = Object.assign(defaultGroupManagementDeps(), deps || {});
  const file = e.target.files && e.target.files[0];
  if (!file) return;
  if (deps.avatarTooBig(file.size)) {
    deps.alert(deps.tr('err_file_too_big_500'));
    e.target.value = '';
    return;
  }
  e.target.value = '';
  try {
    deps.setNewGroupAvatar(await deps.fileToAvatarDataUrl(file, deps.GROUP_AVATAR));
  } catch (err) {
    // Раньше обработчиков отказа не было вовсе: битый файл оставлял промес
    // навечно, и сообщения об этом не было нигде.
    console.warn('[avatar] draft image failed:', err && err.message || err);
    deps.alert(deps.tr('err_image_decode'));
  }
}

// Аватар группы обновлён: сохранить локально и разослать участникам.
export async function onGroupAvatarUpdate(deps, { groupId, avatar }) {
  deps = Object.assign(defaultGroupManagementDeps(), deps || {});
  deps.setGroupAvatar(groupId, avatar);
  await deps.db.kvSet('anon', 'group-avatar:' + groupId, avatar || '');
  if (!avatar) return;
  // Ключ группы мог быть ещё не загружен (настройки открыты без чата) —
  // тогда рассылка МОЛЧА пропускалась и у участников аватар не появлялся
  // никогда. Правило догрузки ключа — в features/group-meta-broadcast.js.
  const r = await deps.broadcastGroupMeta(groupId, { avatar },
    { groupKeys: deps.groupKeys(), cryptoReady: deps.cryptoReady() });
  if (!r.sent) {
    console.error('Failed to broadcast group avatar:', r.error || r.reason);
  }
}

// Один и тот же ли человек за двумя адресами (смена почты).
export function emailSharesFingerprint(deps, emailA, emailB) {
  deps = Object.assign(defaultGroupManagementDeps(), deps || {});
  return emailsShareFingerprint(deps.peerKeys(), emailA, emailB);
}

// Восстановить/починить отпечатки участников по peer_keys.
//
// РЕШЕНИЕ — В МОСТЕ. Раньше здесь перебирались `deps.peerKeys()` (это
// ПУБЛИЧНЫЕ ключи, не отпечатки) и значение писалось в поле `fingerprint`:
// в живом groups.json появились две формы одного поля — отпечаток и 64-hex
// ключ, и fp-матчинг для второй записи не работал. Теперь мост сам читает
// ключи, считает отпечаток ядром и чинит запись; фронт только просит и
// принимает обновлённый состав.
export async function backfillGroupFingerprints(deps, group) {
  deps = Object.assign(defaultGroupManagementDeps(), deps || {});
  if (!group || !group.id) return;
  try {
    const updated = await invoke('groups_backfill_member_fingerprints', {
      groupId: group.id,
    });
    if (updated && Array.isArray(updated.members)) {
      group.members = updated.members;
    }
  } catch (e) { /* тихо: поле некритично для матчинга, идёт по peer_keys */ }
}

// Покинуть группу: мы больше не участник — группа исчезает из списка.
export async function leaveGroup(deps) {
  deps = Object.assign(defaultGroupManagementDeps(), deps || {});
  const group = deps.group();
  if (!group) return;
  const gid = group.id;
  try {
    await deps.api.leaveGroup(gid);
  } catch (e) {
    console.error('leaveGroup failed:', e);
  }
  deps.setGroups(deps.groups().filter((g) => g.id !== gid));
  deps.setGroupSettings(false);
  deps.setCurrentGroup(null);
  if (deps.activeChat() === `group:${gid}`) {
    deps.setActiveChat(null);
    chatOwner.set([]);
  }
}

// Удалить группу (у администратора) — то же, что выход, но группа исчезает
// у всех.
export async function deleteGroup(deps) {
  deps = Object.assign(defaultGroupManagementDeps(), deps || {});
  const group = deps.group();
  if (!group) return;
  const gid = group.id;
  try {
    await deps.api.deleteGroup(gid);
  } catch (e) {
    console.error('deleteGroup failed:', e);
  }
  deps.setGroups(deps.groups().filter((g) => g.id !== gid));
  deps.setGroupSettings(false);
  deps.setCurrentGroup(null);
  if (deps.activeChat() === `group:${gid}`) {
    deps.setActiveChat(null);
    chatOwner.set([]);
  }
}
