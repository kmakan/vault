// Хранение и применение ignore-листа (E2E-блокировка отправителя).
// Root-модуль: его используют features/ignored-users.js (реэкспорт), App и
// features/block-user.js без импорта фичи в фичу (ADR-004).
import { db } from './api.js';
import { accountNamespace } from './identity.js';
import { contactsStore } from './features/contacts-store.js';
import { sessionStore } from './features/session-store.js';
import { identityStore } from './features/identity-store.js';
import { isIgnored, addIgnored, removeIgnored } from './ignore-rules.js';

const email = () => sessionStore.getCurrentEmail();
const peerKeys = () => identityStore.state.peerKeys;

export function isAddressIgnored(address) {
  return isIgnored(contactsStore.state.ignoredUsers, peerKeys(), address);
}

export async function loadIgnoredUsers() {
  try {
    const raw = await db.kvGet(await accountNamespace(email()), 'ignored-users');
    contactsStore.setIgnored(raw ? (JSON.parse(raw) || {}) : {});
  } catch (e) {
    contactsStore.clearIgnored();
  }
}

export async function saveIgnoredUsers() {
  try {
    await db.kvSet(
      await accountNamespace(email()),
      'ignored-users',
      JSON.stringify(contactsStore.state.ignoredUsers),
    );
  } catch (e) { /* kv недоступен — список живёт в памяти до перезапуска */ }
}

export async function ignoreUser(address) {
  const key = String(address || '').toLowerCase().trim();
  if (!key || key === (email() || '').toLowerCase()) return false;
  if (!isIgnored(contactsStore.state.ignoredUsers, peerKeys(), key)) {
    contactsStore.setIgnored(
      addIgnored(contactsStore.state.ignoredUsers, key, Date.now()),
    );
    await saveIgnoredUsers();
  }
  return true;
}

export async function unignoreUser(address) {
  if (!String(address || '').trim()) return;
  contactsStore.setIgnored(
    removeIgnored(contactsStore.state.ignoredUsers, address, peerKeys()),
  );
  await saveIgnoredUsers();
}
