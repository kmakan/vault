// Права апплетов (M3.3): тонкие обёртки над командами Rust.
//
// Решение «можно ли» принимает ядро (vault_client::vault::applet_permissions)
// и хранит приложение в permissions.json. Здесь — только вызовы: ни списков
// прав, ни проверок в JS, иначе появятся две правды и одна из них устареет.
import { invoke } from '@tauri-apps/api/core';
import { fail } from '../lib/errors.js';

/** Что апплет просит, что выдано и чего не хватает. */
export async function permissionStatus(id) {
  if (!id) throw fail('applet.no_id');
  return invoke('applet_permissions_status', { id });
}

/** Выдать права. Rust откажет, если пакет их не заявлял. */
export async function grantPermissions(id, perms) {
  if (!id) throw fail('applet.no_id');
  if (!Array.isArray(perms) || !perms.length) throw fail('applet.no_perms');
  return invoke('applet_permissions_grant', { id, perms });
}

/** Оплачен ли запуск апплета (M3.5). Нужно панели, чтобы показать демо заранее. */
export async function isAppletPaid(id) {
  if (!id) throw fail('applet.no_id');
  return invoke('applet_is_paid', { id });
}

/** Снять все права апплета. */
export async function revokePermissions(id) {
  if (!id) throw fail('applet.no_id');
  return invoke('applet_permissions_revoke', { id });
}

/**
 * Человекочитаемое название права. Текст живёт рядом с интерфейсом, а не в
 * ядре: ядро знает машинные имена, а формулировки меняются без миграций.
 */
export function permissionLabel(key) {
  // Подписи только для тех прав, которые платформа реально принуждает.
  // Выдумывать подписи для несуществующих прав — значит обещать пользователю
  // ограничение, которого нет.
  // Текста здесь нет: подпись приходит из локалей (см. permissionLabelWith).
  // Модуль логики не должен знать язык интерфейса.
  return key;
}

/**
 * Подпись права с переводом. `t` передаёт интерфейс: сам модуль не тянет i18n,
 * чтобы оставаться проверяемым в смоуке без DOM и localStorage.
 * Если перевода нет (или он вернул сам ключ), отдаём русскую подпись — она
 * лучше, чем машинное имя `chat.send` на экране.
 */
export function permissionLabelWith(key, t) {
  const ids = { 'chat.send': 'perm_chat_send' };
  const id = ids[key];
  if (id && typeof t === 'function') {
    const translated = t(id);
    if (translated && translated !== id) return translated;
  }
  return permissionLabel(key);
}
