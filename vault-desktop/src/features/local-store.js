// Локальное хранилище состояния — ADR-005 W3 (App.vue → только вызовы).
//
//   * cursors — курсоры синхронизации (кэш в памяти + sqlite kv);
//   * sent reads — «прочитано»-отметки, которые мы ОТПРАВИЛИ (localStorage,
//     отдельный ключ на аккаунт).
//
// Владельцы: email — session-store, db — api.js, localStorage — глобальный
// (в Node может отсутствовать). Кэш курсоров — состояние этого модуля:
// его наполняет initLocalDb (setCursorsCache) и потом читает loadCursors.
import { db } from '../api.js';
import { sessionStore } from '../session-state.js';

let cursorsCache = {};

export function setCursorsCache(v) {
  cursorsCache = v || {};
  return cursorsCache;
}

export function loadCursors(accountId) {
  return cursorsCache || {};
}

export function saveCursors(accountId, cursors) {
  try {
    if (cursors && Object.keys(cursors).length) {
      setCursorsCache(cursors);
      db.cursorsSave(accountId, JSON.stringify(cursors));
    }
  } catch (e) {
    console.error('saveCursors failed:', e);
  }
}

const currentEmail = () => sessionStore.getCurrentEmail() || 'anon';
const storage = () => (typeof localStorage !== 'undefined' ? localStorage : null);

// Ключ хранения отметок «прочитано», которые мы отправили. На аккаунт.
export function readsSentStorageKey() {
  return 'vault-reads-sent-' + currentEmail();
}

export function loadSentReads() {
  const st = storage();
  if (!st) return {};
  try {
    return JSON.parse(st.getItem(readsSentStorageKey()) || '{}');
  } catch (e) {
    return {};
  }
}

export function saveSentReads(data) {
  const st = storage();
  if (!st) return;
  try {
    st.setItem(readsSentStorageKey(), JSON.stringify(data));
  } catch (e) {
    console.error('Failed to save read receipts:', e);
  }
}
