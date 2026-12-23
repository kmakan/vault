// Апплет в iframe на локальном сервере — мобильный путь.
//
// Почему так. На Android второй WebView голодит IPC главного окна (t_85b4bfa2),
// а навигация главного WebView отдаёт апплету IPC приложения — песочница
// пробита. Отдельный origin нужен по-настоящему, поэтому Rust поднимает
// локальный сервер на 127.0.0.1 (свой порт и токен на апплет), а окно
// показывает его iframe'ом.
//
// Решения о доверии здесь не принимаются: URL, версию и признак оплаты считает
// Rust и присылает событием. Модуль только показывает и передаёт данные.
import { listen } from '@tauri-apps/api/event';
import { invoke } from '@tauri-apps/api/core';
import { reactive } from 'vue';

export const appletFrame = reactive({
  open: false,
  id: '',
  url: '',
  version: '',
  paid: false,
});

let frameEl = null;
let unlistenOpen = null;
let unlistenDeliver = null;

/** Компонент сообщает свой <iframe>, чтобы можно было доставлять данные внутрь. */
export function setFrameElement(el) {
  frameEl = el;
}

function forwardToApplet(entry) {
  const win = frameEl && frameEl.contentWindow;
  if (!win) return;
  // Апплет получает данные обычным DOM-событием: window.addEventListener('message').
  win.postMessage({ source: 'vault', payload: entry && entry.payload }, '*');
}

/** Сообщает Rust язык интерфейса: по нему выбираются имена апплетов и ctx.locale. */
export async function syncUiLocale(locale) {
  const value = String(locale || 'en').trim().toLowerCase();
  try {
    await invoke('set_ui_locale', { locale: value });
  } catch (e) {
    console.warn('set_ui_locale:', e);
  }
}

/** Подписка на открытие апплета и доставку данных внутрь него. */
export async function startAppletFrame() {
  if (unlistenOpen || unlistenDeliver) return;
  unlistenOpen = await listen('applet-open', (evt) => {
    const p = evt.payload || {};
    if (!p.url) return;
    appletFrame.id = p.id || '';
    appletFrame.url = p.url;
    appletFrame.version = p.version || '';
    appletFrame.paid = !!p.paid;
    appletFrame.open = true;
  });
  unlistenDeliver = await listen('applet-deliver', (evt) => {
    const p = evt.payload || {};
    if (!appletFrame.open || p.id !== appletFrame.id) return;
    forwardToApplet(p);
  });
}

export async function stopAppletFrame() {
  if (unlistenOpen) {
    unlistenOpen();
    unlistenOpen = null;
  }
  if (unlistenDeliver) {
    unlistenDeliver();
    unlistenDeliver = null;
  }
}

/** Закрыть апплет: окно снимаем сразу, привязку и порт гасит Rust. */
export async function closeAppletFrame() {
  const id = appletFrame.id;
  appletFrame.open = false;
  appletFrame.id = '';
  appletFrame.url = '';
  frameEl = null;
  if (!id) return;
  try {
    await invoke('applet_close', { id });
  } catch (e) {
    // Окно уже закрыто — ошибка привязки не должна оставлять оверлей на экране.
    console.warn('applet_close:', e);
  }
}

// ── Обвязка кадра/локали (вынесено из App.vue) ──
export function initAppletFrame(deps) {
  if (deps.isReady()) return false;
  deps.setReady(true);
  startAppletFrame().catch(() => { /* остаётся путь окна */ });
  return true;
}

export function initAppletBridge(deps) {
  if (deps.hasUnsub()) return false;
  deps.subscribe((m) => deps.handler(m))
    .then((un) => { deps.setUnsub(un); })
    .catch(() => { /* мост недоступен — апплет просто не сможет писать в чат */ });
  return true;
}

export async function onLocaleChanged(evt) {
  const locale = (evt && evt.detail && evt.detail.locale) || 'en';
  // Сначала сообщаем язык ядру, и только потом объявляем, что он применён.
  await syncUiLocale(locale);
  try {
    window.dispatchEvent(new CustomEvent('vault:locale-applied', { detail: { locale } }));
  } catch (e) {
    /* не в браузерном окружении */
  }
  return locale;
}

export function syncStoredUiLocale(explicitLocale) {
  try {
    // Язык берём у интерфейса (он уже учёл язык системы и сохранённый выбор):
    // иначе Rust получил бы «en» при русском экране.
    const locale = explicitLocale
      || (typeof localStorage !== 'undefined' && localStorage.getItem('vault-locale'))
      || 'en';
    return syncUiLocale(locale);
  } catch (e) {
    /* язык интерфейса не критичен для работы приложения */
    return Promise.resolve();
  }
}
