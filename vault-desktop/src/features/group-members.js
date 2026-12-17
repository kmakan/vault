// Управление участниками группы — ADR-005 W3.
//
// Логика вынесена из App.vue: состав группы и роли — это правила, а не
// поведение компонента. Здесь шесть операций: открыть попап выбора, отметить
// участника, ввести адрес вручную, добавить, удалить, сменить роль.
//
// ЗАЩИТА ОТ ОБХОДА UI (это важно): удаление участников и смена ролей — только
// у админов. «Я админ» здесь — значение, пришедшее из моста (`groups_access`,
// поле `can_manage`), а не сравнение адресов: у фронта нет ни формы адреса
// ядра, ни отпечатка, поэтому своё сравнение путало регистр и не узнавало
// участника, опознанного по ключу после смены почты.
//
// СОЗДАТЕЛЬ НЕПРИКОСНОВЕНЕН: удалить его нельзя — может только выйти сам
// («Покинуть группу»). Страж — в мосте (`group_rules::may_remove_member`),
// здесь только перевод его отказа.
//
// deps (ADR-001 R3): всё, что нужно снаружи, — явными параметрами:
//   group() / isGroupAdmin() — что открыто и наши ли мы админ;
//   api.removeGroupMember / api.setGroupMemberRole / api.groupHasMember —
//     вопросы и изменения на стороне моста;
//   refreshGroupMembers() — перечитать состав после изменения;
//   refreshGroupAccess() — перечитать права (ответ моста изменился);
//   getFormField / setFormField — поля формы выбора участников (uiStore);
//   setModal(name, value) — флаги модалок (uiStore);
//   alert(msg) / toast(msg) / tr(key) — обратная связь;
//   createGroup() / closeCreateGroup() — создание группы (для «создать и закрыть»).

import api from '../api.js';
import { uiStore } from './session-store.js';
import { isGroupAdmin, currentGroup } from '../group-admin.js';

const getForm = (deps, k) => (deps && typeof deps.getFormField === 'function' ? deps.getFormField(k) : uiStore.getFormField(k));
const setForm = (deps, k, v) => (deps && typeof deps.setFormField === 'function' ? deps.setFormField(k, v) : uiStore.setFormField(k, v));
const setModal = (deps, k, v) => (deps && typeof deps.setModal === 'function' ? deps.setModal(k, v) : uiStore.setModal(k, v));
const alertFn = (deps, msg) => (deps && typeof deps.alert === 'function' ? deps.alert(msg) : (typeof alert === 'function' ? alert(msg) : void 0));
const trFn = (deps, k) => (deps && typeof deps.tr === 'function' ? deps.tr(k) : uiStore.tr(k));
const groupOf = (deps) => (deps && typeof deps.group === 'function' ? deps.group() : currentGroup());
const adminOf = (deps) => (deps && typeof deps.isGroupAdmin === 'function' ? deps.isGroupAdmin() : isGroupAdmin());
const apiOf = (deps) => (deps && deps.api ? deps.api : api);

// Открыть попап выбора участников.
export function openAddMemberPopup(deps) {
  setForm(deps, 'addMemberQuery', '');
  setForm(deps, 'addMemberSelected', []);
  setModal(deps, 'showAddMemberPopup', true);
}

// Отметить/снять отметку участника в выбранных.
export function toggleAddMember(deps, email) {
  const selected = getForm(deps, 'addMemberSelected') || [];
  const next = selected.slice();
  const i = next.indexOf(email);
  if (i >= 0) next.splice(i, 1);
  else next.push(email);
  setForm(deps, 'addMemberSelected', next);
}

// Ввести email вручную: добавляем в выборку, отправка — кнопкой «Пригласить».
export async function addManualEmail(deps) {
  const email = (getForm(deps, 'addMemberQuery') || '').trim();
  if (!email || !email.includes('@')) return false;
  const group = groupOf(deps);
  // «Уже в группе» — вопрос формы адреса, и решает его мост: сравнение в JS
  // не срезает обрамление и не складывает регистр кириллицы, поэтому
  // «Боб@X» и «боб@x» проходили как два разных человека.
  if (group && await apiOf(deps).groupHasMember(group.id, email)) {
    alertFn(deps, trFn(deps, 'already_in_group'));
    return false;
  }
  const selected = getForm(deps, 'addMemberSelected') || [];
  if (!selected.includes(email)) setForm(deps, 'addMemberSelected', selected.concat([email]));
  setForm(deps, 'addMemberQuery', '');
  return true;
}

// Основной UX добавления участника — попап выбора контактов.
export function addMember(deps, email) {
  if (deps && typeof deps.openAddMemberPopup === 'function') deps.openAddMemberPopup();
  else openAddMemberPopup(deps);
}

// Удалить участника. Только админ, и не создателя.
export async function removeMember(deps, email) {
  const group = groupOf(deps);
  if (!group) return false;
  if (!adminOf(deps)) return false;
  try {
    await apiOf(deps).removeGroupMember(group.id, email);
    // refreshGroupMembers перечитывает и состав, и права (ответ моста).
    if (deps && typeof deps.refreshGroupMembers === 'function') await deps.refreshGroupMembers();
    return true;
  } catch (e) {
    // Отказ «создателя удалить нельзя» приходит из моста: там единственный
    // носитель правила, и он сравнивает адрес по форме ядра. Здесь — перевод
    // этого отказа; остальные ошибки показываем как есть.
    const msg = String((e && e.message) || e);
    alertFn(deps, msg.includes('creator')
      ? trFn(deps, 'cannot_remove_creator')
      : msg);
    return false;
  }
}

// Сменить роль участника. Только админ: участники пользуются чатом, но
// ролями и составом не управляют.
export async function changeMemberRole(deps, email, role) {
  const group = groupOf(deps);
  if (!group) return false;
  if (!adminOf(deps)) return false;
  try {
    await apiOf(deps).setGroupMemberRole(group.id, email, role);
    const m = (group.members || []).find((x) => x.email === email);
    if (m) m.role = role;
    // Роль могла измениться и у МЕНЯ (понижение назначенного админа) —
    // ответ моста о правах больше не верен, перечитываем его.
    if (deps && typeof deps.refreshGroupAccess === 'function') await deps.refreshGroupAccess();
    return true;
  } catch (e) {
    alertFn(deps, 'Failed to set role: ' + e.message);
    return false;
  }
}

// Создать группу и закрыть окно создания.
export function createGroupAndClose(deps = {}) {
  if (typeof deps.createGroup === 'function') deps.createGroup();
  setModal(deps, 'showCreateGroup', false);
}
