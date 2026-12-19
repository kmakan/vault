// Feature module: ключи и крипто-инициализация.
//
// ADR-005 W3 (`t_b1bdbb99`), партия 9: логика уехала из App.vue. Ключи пиров
// — у владельца идентичности (identity-store), своя пара и отпечаток — тоже
// там (ADR-004), сама пара ключей — в Rust (crypto.js → Tauri-мост).
import { invoke } from '@tauri-apps/api/core';
import api from '../api.js';
import crypto from '../crypto.js';
import { resetAccountNamespaceCache, ensureAccountNamespace } from '../identity.js';
import { identityStore } from './identity-store.js';
import { uiStore } from '../ui-store.js';
import { sessionStore } from '../session-state.js';
import { chatStore } from '../chat-state.js';
import { contactsStore } from './contacts-store.js';

const emailOf = (deps) => (deps && typeof deps.email === 'function' ? deps.email() : sessionStore.getCurrentEmail()) || '';
const setPublicKey = (deps, v) => (deps && typeof deps.setPublicKey === 'function' ? deps.setPublicKey(v) : identityStore.setPublicKey(v));
const setCryptoReady = (deps, v) => (deps && typeof deps.setCryptoReady === 'function' ? deps.setCryptoReady(v) : identityStore.setCryptoReady(v));
const setFingerprint = (deps, v) => (deps && typeof deps.setFingerprint === 'function' ? deps.setFingerprint(v) : identityStore.setFingerprint(v));
const getFingerprint = (deps) => (deps && typeof deps.fingerprint === 'function' ? deps.fingerprint() : identityStore.state.fingerprint);
const getPublicKey = (deps) => (deps && typeof deps.publicKey === 'function' ? deps.publicKey() : identityStore.state.publicKey);
const getCryptoReady = (deps) => (deps && typeof deps.cryptoReady === 'function' ? deps.cryptoReady() : identityStore.state.cryptoReady);
const getContacts = (deps) => (deps && typeof deps.contacts === 'function' ? deps.contacts() : (contactsStore.state.contacts || []));
const alertFn = (hooks, msg) => { if (hooks && typeof hooks.alert === 'function') hooks.alert(msg); else if (typeof alert === 'function') alert(msg); };
const promptFn = (hooks, msg) => (hooks && typeof hooks.prompt === 'function') ? hooks.prompt(msg) : (typeof window !== 'undefined' && window.prompt ? window.prompt(msg) : '');

// Инициализация своей крипто-пары. Без сохранённого ключа и без
// allowCreate — ничего не создаём: вызывающий обязан показать форму
// входа/восстановления.
//
// deps: { email(), setPublicKey(v), setCryptoReady(v), setFingerprint(v),
//         loadStoredPeerKeys() }
export async function initCrypto(deps, { allowCreate = false } = {}) {
  const hooks = deps || {};
  try {
    const result = await crypto.initFromStorage();
    if (result.loaded) {
      setPublicKey(deps, result.keypair.public_key);
    } else if (allowCreate) {
      const keypair = await crypto.generateKeypair();
      setPublicKey(deps, keypair.public_key);
      await crypto.saveToStorage();
    } else {
      // Ключа нет, а генерировать нельзя: сбрасываем готовность и НЕ
      // создаём пару.
      console.warn('[crypto] нет сохранённого ключа, генерация запрещена (allowCreate=false)');
      setCryptoReady(deps, false);
      setPublicKey(deps, null);
      return false;
    }
    setFingerprint(deps, await crypto.fingerprint());
    // Fire-and-forget: заполняем свой fingerprint у участников групп, которые
    // ещё никто не открывал в UI (там fp заполняется лениво при открытии) —
    // иначе fp-only фильтр «моих групп» их не находит. Вход не блокируем.
    invoke('groups_backfill_my_fingerprint', {
      email: emailOf(deps),
      fingerprint: String(getFingerprint(deps) || ''),
    }).catch(() => {});
    setCryptoReady(deps, true);
    await (typeof hooks.loadStoredPeerKeys === 'function' ? hooks.loadStoredPeerKeys() : loadStoredPeerKeys(hooks));
    // Ключ теперь есть → пересчитываем namespace на fp:<fingerprint> и
    // ОДИН раз переносим накопленные email-строки. Без сброса кэша
    // резолвер остался бы на legacy-емейле (fp закэширован как '' до
    // загрузки ключа), и весь трек fp-идентичности был бы мёртвым.
    resetAccountNamespaceCache();
    if (emailOf(deps)) {
      try { await ensureAccountNamespace(emailOf(deps)); }
      catch (e) { console.warn('[identity] namespace bootstrap failed:', e); }
    }
    return true;
  } catch (error) {
    console.error('Crypto init failed:', error);
    setCryptoReady(deps, false);
    return false;
  }
}

// Загрузка сохранённых ключей пиров в владельца идентичности.
//
// deps: { openChatByKey(key), isMobile }
export async function loadStoredPeerKeys(deps = {}) {
  try {
    // Сбрасываем перед загрузкой: удалённые в Rust ключи должны
    // пропасть из памяти.
    identityStore.clearPeerKeys();
    const stored = await crypto.loadPeerKeys();
    identityStore.loadPeerKeys(stored);
    // M2.4: отложенные ntfy-клики (холодный старт) — ключи загружены,
    // можно открывать чаты. Drain также доступен глобально (__vaultOpenChat).
    try {
      window.__VAULT_DRAIN = () => {
        const q = window.__VAULT_CHAT_QUEUE || [];
        // Холодный старт: Kotlin держит выбранный чат в native-мосте
        // VaultDeepLink.take() (localStorage мог быть недоступен до
        // загрузки страницы). Забираем его оттуда...
        try {
          const native = window.VaultDeepLink && window.VaultDeepLink.take && window.VaultDeepLink.take();
          if (native) q.push(native);
        } catch (e) { /* не Android / моста нет */ }
        // ...и из localStorage (запасной путь).
        try {
          const pending = localStorage.getItem('vault-pending-chat');
          if (pending) {
            localStorage.removeItem('vault-pending-chat');
            q.push(pending);
          }
        } catch (e) { /* ignore */ }
        while (q.length) {
          const chat = q.shift();
          if (typeof deps.openChatByKey === 'function') deps.openChatByKey(chat);
          if (deps.isMobile) uiStore.setModal('mobileChatOpen', true);
        }
      };
      window.__VAULT_DRAIN();
    } catch (e) { /* ignore */ }
  } catch (error) {
    console.error('Failed to load peer keys:', error);
  }
}

// Запись ключа пира: владелец идентичности + Rust-хранилище.
export function setPeerKey(deps, email, key, pq = null) {
  // Запись — через владельца identity (ADR-004 J.6).
  identityStore.setPeerKey(email, key, pq);
  crypto.setPeerPublicKey(key, identityStore.state.peerPqKeys && identityStore.state.peerPqKeys[email]);
  crypto.savePeerKey(email, key, null, pq || undefined, emailOf(deps)).catch(err => {
    console.error('Failed to save peer key:', err);
  });
}

// Ручная вставка ключа из поля ввода.
export function setPeerKeyFromInput(deps = {}) {
  const input = identityStore.state.peerKeyInput;
  const activeChat = (typeof deps.activeChat === 'function' ? deps.activeChat() : chatStore.state.activeChat);
  if (!input || !activeChat) return;
  setPeerKey(deps, activeChat, input);
  identityStore.setPeerKeyInput('');
}

// Добавление ключа из QR/вставки: сохранить, разослать взаимный инвайт.
//
// deps: { email(), activeChat(), publicKey(), loadContacts(), setShowQRCode(v),
//         alert(msg), prompt(msg) }
export async function addPeerKey(deps, payload) {
  const hooks = deps || {};
  try {
    // QRCodePanel шлёт {publicKey, email} (email из QR v2); старый формат —
    // просто hex-строка (ручная вставка ключа без email).
    const publicKeyHex = typeof payload === 'string' ? payload : (payload && payload.publicKey) || '';
    const knownEmail = (typeof payload === 'object' && payload && payload.email) ? String(payload.email).trim().toLowerCase() : '';
    if (!/^[0-9a-f]{64}$/i.test(publicKeyHex)) {
      alertFn(hooks, 'Invalid public key format');
      return;
    }
    // QR v2 несёт email контакта — ручной ввод не нужен. Для голого ключа
    // (вставка hex) спрашиваем email: peerKeys индексируется по email.
    let email = knownEmail;
    if (!email || !email.includes('@')) {
      email = await promptFn(hooks, uiStore.tr('keys_contact_email_prompt'));
    }
    if (!email || !email.includes('@')) {
      alertFn(hooks, uiStore.tr('err_enter_email'));
      return;
    }
    const normalized = email.trim().toLowerCase();
    await crypto.savePeerKey(normalized, publicKeyHex, null, null, emailOf(deps));
    // ДЕДУП: тот же ключ уже известен под другим адресом (собеседник
    // сменил почту) — удаляем старую запись, чтобы контакт не
    // продублировался (QR от контакта, сменившего почту: одна запись).
    const peerKeys = identityStore.state.peerKeys || {};
    const oldSame = Object.keys(peerKeys).find(
      k => String(k).toLowerCase() !== normalized && peerKeys[k] === publicKeyHex
    );
    if (oldSame) {
      // Удаление — через владельца identity (ADR-004 J.6).
      identityStore.removePeerKey(oldSame);
      try { await crypto.removePeerKey(oldSame); } catch {}
      api.removeContact(oldSame);
    }
    // Запись — через владельца identity (ADR-004 J.6).
    identityStore.setPeerKey(normalized, publicKeyHex);
    identityStore.markLoaded(normalized);
    // ВЗАИМНОСТЬ: после QR-сканирования/вставки ключа отправляем
    // приглашение обратно — иначе у собеседника контакт не появится
    // (мы сохранили его ключ, а он наш — нет).
    if (normalized !== String(emailOf(deps)).toLowerCase()) {
      try {
        await api.sendContactInvite(normalized, getPublicKey(deps));
        console.log('[contact] mutual invite sent to', normalized);
      } catch (e) {
        console.warn('[contact] mutual invite failed:', e);
      }
    }
    if (typeof hooks.loadContacts === 'function') await hooks.loadContacts(); // список чатов обновится из load_peer_keys
    uiStore.setModal('showQRCode', false);
  } catch (error) {
    alertFn(hooks, 'Failed to add peer key: ' + error.message);
  }
}

// Ключи изменились (например, восстановлены) — пересчитать отпечаток.
export async function onKeysChanged(deps = {}) {
  const hooks = deps || {};
  if (identityStore.state.cryptoReady) {
    setFingerprint(deps, await crypto.fingerprint());
  }
  await (typeof hooks.loadStoredPeerKeys === 'function' ? hooks.loadStoredPeerKeys() : loadStoredPeerKeys(hooks));
}

// Канонический адрес по ключу: у контакта могла смениться почта.
export function canonicalOf(email, a2) {
  // поддержка старой формы (deps, email) и новой (email)
  if (typeof email === 'object' && email !== null) email = a2;
  const peerKeys = identityStore.state.peerKeys || {};
  const key = peerKeys[email || ''] || peerKeys[String(email || '').toLowerCase()];
  if (!key) return email;
  const shown = (contactsStore.state.contacts || []).find(c => c.public_key === key);
  return shown ? shown.email : email;
}
