// Ignore-лист (E2E-блокировка отправителя) — ADR-003 Этап 3, ADR-005 W3.
//
// Логика вынесена из App.vue: правило «кто скрыт у нас» и его хранение —
// не то, что должен делать компонент. Компонент теперь только зовёт.
//
// Хранение: sqlite kv_store, ключ 'ignored-users', в пространстве аккаунта
// (accountNamespace) — иначе список одного аккаунта уезжает другому.
//
// ВАЖНО: правило «заблокирован ли отправитель» (сам email И ВСЕ АЛИАСЫ того же
// peer-ключа) — чистые функции features/contacts.js. Сюда они приходят через
// deps: фича не знает про фичу (ADR-004, гейт feature-import-gate). Здесь
// только хранение и применение: собрать карту, записать, отдать владельцу
// (contactsStore) — обход setIgnored нарушал бы ADR-004 (состояние — у
// владельца, запись в обход него — мимо наблюдателей).
//
// deps (явный контракт, ADR-001 R3):
//   email          — наш адрес (для пространства kv и проверки «это мы сами»)
//   peerKeys       — карта peer-ключей (алиасы того же человека)
//   contactsStore  — владелец ignore-листа
//   db             — kv-хранилище
//   accountNamespace(email) — пространство аккаунта
//   isIgnored / addIgnored / removeIgnored — чистые правила карты
//     (features/contacts.js, приходят через deps)

import { db } from '../api.js';
import { accountNamespace } from '../identity.js';
import { contactsStore } from './contacts-store.js';
import { sessionStore } from './session-store.js';
import { identityStore } from './identity-store.js';
import { isIgnored, addIgnored, removeIgnored } from '../ignore-rules.js';

const email = () => sessionStore.getCurrentEmail();
const peerKeys = () => identityStore.state.peerKeys;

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

// Заблокировать отправителя: с этого момента его новые сообщения, звонки и
// уведомления скрыты у получателя. Возвращает false, если email пустой или
// это наш собственный адрес.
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

// Снять блокировку: новые сообщения снова показываются. Прошлое (то, что
// скрылось, пока блок был активен) не возвращается — его не было в истории.
// Снимаем и сам адрес, и алиасы того же ключа.
export async function unignoreUser(address) {
  if (!String(address || '').trim()) return;
  contactsStore.setIgnored(
    removeIgnored(contactsStore.state.ignoredUsers, address, peerKeys()),
  );
  await saveIgnoredUsers();
}
