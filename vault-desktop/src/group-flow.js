// Дефолтные зависимости потоков группы (создание, клонирование, переименование).
// Состояние — у владельцев (session/chat/ui/groups/identity), UI-эффекты —
// через bindings App (только то, что нельзя взять у владельца).
import { sessionStore, chatStore, uiStore } from './features/session-store.js';
import { groupsStore } from './groups-runtime.js';
import { identityStore } from './features/identity-store.js';

let bindings = {};
export function setGroupFlowBindings(b) { bindings = Object.assign({}, bindings, b || {}); }

export function defaultGroupDeps() {
  const alertFn = (m) => { if (typeof alert === 'function') alert(m); };
  return {
    cryptoReady: () => identityStore.state.cryptoReady,
    email: () => sessionStore.getCurrentEmail(),
    peerKeys: () => identityStore.state.peerKeys,
    publicKey: () => identityStore.state.publicKey,
    groupKeys: () => groupsStore.state.groupKeys,
    refreshGroupAccess: () => (bindings.refreshGroupAccess ? bindings.refreshGroupAccess() : null),
    applyCreated: ({ group: g, avatar: av }) => {
      if (av) groupsStore.setGroupAvatar(g.id, av);
      groupsStore.state.groups.push(g);
      chatStore.setCurrentGroup(g);
      if (g.group_key) groupsStore.setGroupKey(g.id, g.group_key);
    },
    saveGroupKey: (id, key) => groupsStore.setGroupKey(id, key),
    resetDialog: () => {
      uiStore.setFormField('newGroupAvatar', '');
      uiStore.setModal('showGroupSettings', true);
      uiStore.setFormField('newGroupName', '');
    },
    onError: (error) => {
      console.error('Failed to create group:', error);
      alertFn('Failed to create group: ' + error.message);
    },
    promptName: (def) => (typeof window !== 'undefined' && window.prompt ? window.prompt(uiStore.tr('group_clone_prompt'), def) : null),
    closeSettings: () => uiStore.setModal('showGroupSettings', false),
    onDone: (invited, skipped) => {
      const msg = (uiStore.tr('group_clone_done'))
        + (invited.length ? ': ' + uiStore.tr('group_clone_invited') + ' ' + invited.join(', ') : '')
        + (skipped.length ? '\n' + (uiStore.tr('group_clone_skipped')) + ': ' + skipped.join(', ') : '');
      alertFn(msg);
    },
    onCloneError: (e) => {
      console.error('cloneGroup failed:', e);
      alertFn((uiStore.tr('group_clone_failed')) + ': ' + e.message);
    },
    applyLocalName: (groupId, name) => {
      const g = groupsStore.state.groups.find((x) => x.id === groupId);
      if (g) g.name = name;
      const cg = chatStore.state.currentGroup;
      if (cg && cg.id === groupId) cg.name = name;
    },
    logSent: (groupId, name) => console.log('[group] renamed', groupId, '→', name),
    logNoKey: (groupId) => console.warn('[group] rename broadcast skipped, no group key:', groupId),
    logFailed: (groupId, error) => console.warn('[group] rename broadcast failed:', error),
  };
}
