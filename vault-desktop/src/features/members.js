// Feature module: приглашение выбранных участников в группу.
// ADR-001 домен 2. Собирает group_key (ECDH с публичным ключом участника или
// из уже расшифрованного), шифрует приглашение (AAD="VAULT") и отправляет
// api.addGroupMember.
//
// ADR-005 W2 (`t_bcb8927a`), партия 12: модуль больше НЕ читает компонент.
// Текущая группа — владелец chatStore (J.3a); форма «добавить участника»
// (выбранные, запрос, попап) — владелец форм/модалок uiStore; ключи пиров —
// владелец identity-store. В deps остаются эффекты и признаки компонента:
// публичный ключ, перечитывание групп/каналов, сверка отпечатков.

import { uiStore, chatStore } from "./session-store.js";
import { invoke } from '@tauri-apps/api/core';
import api from '../api.js';
import crypto from '../crypto.js';
import { identityStore } from './identity-store.js';
import { emailsShareFingerprint } from '../fingerprint-rule.js';

export async function inviteSelectedMembers(deps) {
  const r = await inviteSelectedInternal(deps);
  try {
    if (deps && typeof deps.loadGroups === 'function') await deps.loadGroups();
    try {
      if (deps && typeof deps.loadChannels === 'function') await deps.loadChannels();
    } catch (e) { /* не критично */ }
  } catch (e) { /* не критично */ }
  return r;
}

async function inviteSelectedInternal(_deps) {
      // Попап закрываем СРАЗУ — отправка идёт в фоне, итог сообщаем alert'ом.
      // отправлено приглашение или нет.
      const emails = [...(uiStore.getFormField('addMemberSelected') || [])];
      const group = chatStore.state.currentGroup;
      if (!group || !emails.length) return;
      uiStore.setModal('showAddMemberPopup', false);
      uiStore.setFormField('addMemberSelected', []);
      uiStore.setFormField('addMemberQuery', '');
      const sent = [];
      const failed = [];
      const skipped = [];
      const pending = [];
      for (const email of emails) {
        try {
          // Уже участник ПОД ЭТИМ адресом — явный skip (не тихий continue:
          // «штатный» попап без отправки маскировал недоставленные инвайты).
          // Отложенный инвайт (ждём ключ) — тоже участник, но скип другой
          // формулировкой: повторный запрос только спамит.
          const already = (group.members || []).find(m => m.email === email);
          if (already) {
            skipped.push(email + ' — ' + (already.invited && !already.key_shared
              ? (uiStore.tr('invite_await_key'))
              : (uiStore.tr('already_in_group'))));
            continue;
          }
          // Участник ПОД ДРУГИМ адресом с тем же fingerprint (смена почты):
          // мигрируем адрес в составе группы и шлём инвайт на новый адрес —
          // а повторный инвайт тихо скипался.
          const stale = (group.members || []).find(
            m => m.email !== email && emailsShareFingerprint(identityStore.state.peerKeys, m.email, email));
          if (stale) {
            await invoke('groups_rename_member', {
              groupId: group.id, oldEmail: stale.email, newEmail: email,
            });
            stale.email = email;
            stale.key_shared = true;
          }
          // Ключ группы шифруем на публичном ключе ПОЛУЧАТЕЛЯ (ECDH X25519).
          // Ключа ещё нет — НЕ тупик: ядро откладывает приглашение (invited в
          // groups.json), а мы сразу просим рукопожатие — письмо-инвайт
          // контакта.
          // Когда ключ будет получен, features/group-invite-queue.js пришлёт
          // ключ группы сам, без участия пользователя.
          const peerPub = identityStore.state.peerKeys[email] || null;
          if (!peerPub) {
            await api.sendContactInvite(email, identityStore.state.publicKey);
            await invoke('groups_mark_invited', { groupId: group.id, email });
            pending.push(email);
            continue;
          }
          const groupKeys = await api.getGroupKeys(group.id);
          if (!groupKeys.length) throw new Error('No group key');
          const enc = await crypto.encryptGroupKeyForUser(groupKeys[0], peerPub);
          await api.inviteGroupMember(group.id, email, enc, identityStore.state.publicKey);
          // «Приглашён» фиксируем НА ДИСКЕ (groups.json), а не только в массиве
          // в памяти: следующий loadGroups() перечитывает файл и стирал
          // добавленного в память участника — после перезапуска группа снова
          // оказывалась с одним человеком (проверено 17.11 на эмуляторе:
          // пригласили, перезапустили — участник исчез). mark_invited
          // идемпотентен и создаёт запись, если её нет.
          try {
            await invoke('groups_mark_invited', { groupId: group.id, email });
          } catch (e) {
            console.warn('mark_invited failed:', e);
          }
          sent.push(email);
        } catch (e) {
          failed.push(email + ' — ' + ((e && e.message) || e));
        }
      }
      // Перечитывание групп/каналов с диска — эффект App-уровня
      // (App.inviteSelectedMembers после возврата модуля).
      const parts = [];
      if (sent.length) parts.push((uiStore.tr('invite_sent')) + ': ' + sent.join(', '));
      if (skipped.length) parts.push((uiStore.tr('invite_skipped')) + ':\n' + skipped.join('\n'));
      if (pending.length) parts.push((uiStore.tr('invite_queued')) + ':\n' + pending.join('\n'));
      if (failed.length) parts.push((uiStore.tr('add_member_failed')) + ':\n' + failed.join('\n'));
      alert(parts.join('\n\n') || (uiStore.tr('add_member_nothing')));
}
