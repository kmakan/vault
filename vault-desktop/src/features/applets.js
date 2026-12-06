// Мини-приложения (M3.1): тонкие обёртки над командами Rust.
//
// Всё, что связано с безопасностью, живёт в Rust: валидация ZIP, распаковка,
// протокол applet://, права окна. Здесь только вызовы и подготовка данных.
import { invoke } from '@tauri-apps/api/core';

/** Лимит совпадает с applets::MAX_ZIP_BYTES в Rust. */
export const MAX_APPLET_ZIP = 2 * 1024 * 1024;

/** Список установленных апплетов (последняя версия каждого). */
export async function listApplets() {
  return invoke('applets_list');
}

/**
 * Удаляет установленный апплет: все версии, выдачи прав и подсказку моста.
 * Квитанции остаются — покупка принадлежит человеку, а не установленной версии.
 */
export async function uninstallApplet(id) {
  const value = String(id || '').trim();
  if (!value) throw new Error('не указан апплет для удаления');
  return invoke('applets_uninstall', { id: value });
}

function bytesToBase64(bytes) {
  // По 0x8000, чтобы не переполнить стек на больших пакетах.
  let binary = '';
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

/**
 * Устанавливает апплет из файла, выбранного пользователем.
 * Проверки размера/структуры делает Rust — здесь только ранний отказ по размеру,
 * чтобы не гонять лишние мегабайты через IPC.
 */
export async function installAppletFromFile(file) {
  if (!file) throw new Error('файл не выбран');
  if (!/\.zip$/i.test(file.name || '')) {
    throw new Error('нужен файл .zip с manifest.json внутри');
  }
  if (file.size > MAX_APPLET_ZIP) {
    throw new Error(`пакет больше 2 МиБ (${Math.round(file.size / 1024)} КиБ)`);
  }
  const bytes = new Uint8Array(await file.arrayBuffer());
  const manifest = await invoke('applets_install', { dataB64: bytesToBase64(bytes) });
  return manifest;
}

/**
 * Устанавливает апплет из base64 (пакет пришёл сообщением или скачан из каталога).
 *
 * `expected` — что обещал источник (`{sha256, size}`). Если он задан, Rust
 * сверит отпечаток и размер до распаковки: подмена архива не должна проходить
 * только потому, что внутри пакета всё согласовано само с собой.
 */
export async function installAppletFromBase64(dataB64, expected = {}) {
  if (!dataB64) throw new Error('нет данных пакета');
  return invoke('applets_install', {
    dataB64,
    expectedSha256: expected.sha256 || null,
    expectedSize: expected.size ? Number(expected.size) : null,
    // Цена из каталога сверяется в Rust с манифестом: обещать одну цену и
    // брать другую нельзя. `undefined` не отправляем — иначе на старых
    // вызовах в Rust пришло бы «нет значения» вместо «не проверять».
    expectedPrice: typeof expected.price === 'number' ? Number(expected.price) : null,
  });
}

/** Открывает апплет в отдельном окне без прав Tauri. */
export async function openApplet(id, chatId) {
  return invoke('applet_open', { id, chatId: chatId || 'local' });
}

/** Доставляет данные из чата в открытый апплет. */
export async function deliverToApplet(id, payload) {
  return invoke('applet_deliver', { id, payload });
}

export async function closeApplet(id) {
  return invoke('applet_close', { id });
}

/**
 * Подписка на сообщения из апплетов (мост `__vault/send`).
 * Возвращает функцию отписки — вызывающий должен её сохранить и вызвать при размонтировании.
 */
export async function onAppletMessage(handler) {
  // Импорт события — ленивый: панель и карточки не тянут event-модуль на
  // старте (vite предупреждал о INEFFECTIVE_DYNAMIC_IMPORT у duress.js).
  const { listen } = await import('@tauri-apps/api/event');
  const un = await listen('applet-message', (evt) => handler(evt.payload));
  return un;
}
