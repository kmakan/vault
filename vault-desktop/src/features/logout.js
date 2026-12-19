// Выход из аккаунта: глушим фоновые циклы, выходим из IMAP, сбрасываем
// состояние сессии к экрану логина.
//
// ADR-005 W3 (партия 13): метод App.vue уехал целиком — компонент остаётся
// источником состояния, но не владельцем ПОРЯДКА шагов.
//
// ПОРЯДОК ЗНАЧИТ. Сначала глушим фоновые циклы (поллинг реле, heartbeat
// присутствия), потом выходим из IMAP, и только потом сбрасываем состояние.
// Обратный порядок опасен: поллинг успевает ещё раз сходить на сервер с
// уже сброшенными учётными данными.
//
// СБРОС ИДЁТ ПО ВЛАДЕЛЬЦАМ (ADR-004). Почти все поля приложения — прокси к
// session-store / chat-store / groups-store / mailbox-store / invites-store /
// uiStore, поэтому «this.x = []» пишет владельцу, а не компоненту. Здесь
// перечислены ШАГИ сброса (что и в каком порядке обнуляется) — это и есть
// логика выхода.
//
// ОШИБКА IMAP НЕ МЕШАЕТ ВЫХОДУ: пользователь нажимает «выйти» — он должен
// выйти, даже если сервер недоступен. Поэтому logoutApi обёрнут в try/catch.
import api from '../api.js';
import { sessionStore } from '../session-state.js';
import { chatStore } from '../chat-state.js';
import { uiStore } from '../ui-store.js';
import { groupsStore } from '../groups-runtime.js';
import { contactsStore } from './contacts-store.js';
import { identityStore } from './identity-store.js';
import { mailboxState } from './mailbox-store.js';
import { messagesStore } from './messages-store.js';
import { invitesStore } from '../invites-runtime.js';
import { profilesState } from '../profiles-runtime.js';
import { chatComposer as chatOwner } from '../chat-runtime.js';

let logoutBindings = {};
export function setLogoutBindings(b) { logoutBindings = Object.assign({}, logoutBindings, b || {}); }
const lcall = (name, ...args) => (logoutBindings[name] ? logoutBindings[name](...args) : undefined);

export function defaultLogoutDeps() {
  return {
    stopPolling: () => lcall('stopPolling'),
    stopHeartbeats: () => lcall('stopHeartbeats'),
    logoutApi: () => api.logout(),
    resetLogin: () => {
      sessionStore.logout();
      sessionStore.setCurrentEmail('');
      sessionStore.clearPassword();
    },
    resetIdentity: () => lcall('resetIdentity'),
    resetGroups: () => {
      groupsStore.state.groups = [];
      if (groupsStore.clearGroupKeys) groupsStore.clearGroupKeys();
      chatStore.setCurrentGroup(null);
    },
    resetContacts: () => { contactsStore.state.contacts = []; },
    resetChat: () => {
      chatStore.setActiveChat(null);
      chatStore.setActiveChatType('chat');
      chatOwner.set([]);
      messagesStore.reset();
    },
    resetUnread: () => { chatStore.clearAllUnread(); },
    resetMailbox: () => {
      mailboxState.setEmails([]);
      mailboxState.state.emailError = '';
    },
    resetInvites: () => {
      invitesStore.reset();
      uiStore.setModal('showInvitePopup', false);
      uiStore.setModal('showContactPopup', false);
    },
    resetUi: () => {
      uiStore.setModal('showSettings', false);
      uiStore.setModal('showGroupSettings', false);
      uiStore.setModal('showAddMemberPopup', false);
    },
    resetProfile: () => {
      profilesState.profiles = {};
      profilesState.userAvatarUrl = '';
      profilesState.displayName = '';
    },
  };
}

export async function logoutFlow(deps) {
  deps = Object.assign(defaultLogoutDeps(), deps || {});
  const {
    stopPolling, stopHeartbeats, logoutApi,
    resetLogin, resetIdentity, resetGroups, resetContacts, resetChat,
    resetUnread, resetMailbox, resetInvites, resetUi, resetProfile,
  } = deps;
  stopPolling();
  stopHeartbeats();
  try { await logoutApi(); } catch (e) { /* ignore — выход всё равно делаем */ }
  resetLogin();
  resetIdentity();
  resetGroups();
  resetContacts();
  resetChat();
  resetUnread();
  resetMailbox();
  resetInvites();
  resetUi();
  resetProfile();
}
