// Загрузка данных аккаунта: контакты, группы, профиль, локальные кэши —
// ADR-005 W3 (финальная партия W3).
//
// Четыре загрузки, которые выполняются при входе и при смене адреса. Раньше
// они жили в компоненте, и каждая писала в его поля напрямую — состояние
// принадлежало компоненту, а не владельцам.
//
// ПРАВИЛО ПРО ГРУППЫ: файлы групп лежат в ~/.vault/groups.json, и адрес в них
// может быть старым (пользователь сменил почту). Если адрес не совпадёт с
// нашим, группа отфильтруется и исчезнет из UI — поэтому при смене почты
// старый адрес переименовывается в группах (migrateOwnGroups).
//
// ПРАВИЛО ПРО КЭШИ: локальные кэши (томбстоуны, курсоры) грузятся в
// компонент, но состояние — у владельцев; здесь только перенос значений.
//
// deps (ADR-001 R3): всё, что нужно снаружи, — явными параметрами.
import { sessionStore } from '../session-state.js';
import { chatStore } from '../chat-state.js';
import { groupsStore } from '../groups-runtime.js';
import { identityStore } from './identity-store.js';
import { contactsStore } from './contacts-store.js';
import { profilesState } from '../profiles-runtime.js';

let accountLoadBindings = {};
export function setAccountLoadBindings(b) { accountLoadBindings = Object.assign({}, accountLoadBindings, b || {}); }
const acall = (name, ...args) => (accountLoadBindings[name] ? accountLoadBindings[name](...args) : undefined);

export function defaultAccountLoadDeps() {
  return {
    email: () => sessionStore.getCurrentEmail(),
    fingerprint: () => identityStore.state.fingerprint,
    aliasesOf: (e) => acall('aliasesOf', e) || [],
    contacts: () => contactsStore.state.contacts,
    groupsStore,
    profiles: () => profilesState.profiles,
    userAvatarUrl: () => profilesState.userAvatarUrl || '',
    contactsStore,
    setContacts: (v) => { contactsStore.state.contacts = v || []; },
    setContactAliases: (v) => { contactsStore.state.contactAliases = v || {}; },
    setGroups: (v) => { groupsStore.state.groups = v || []; },
    groups: () => groupsStore.state.groups,
    currentGroup: () => chatStore.state.currentGroup,
    setCurrentGroup: (g) => (accountLoadBindings.setCurrentGroup ? accountLoadBindings.setCurrentGroup(g) : chatStore.setCurrentGroup(g)),
    setUserAvatarUrl: (v) => { profilesState.userAvatarUrl = v || ''; },
    setTombstonesCache: (v) => acall('setTombstonesCache', v),
    setMidTombstonesCache: (v) => acall('setMidTombstonesCache', v),
    setCursorsCache: (v) => acall('setCursorsCache', v),
    loadGroupsData: (opts) => acall('loadGroupsData', opts),
    requestGroupAvatarHeal: (id) => acall('requestGroupAvatarHeal', id),
    migrateOwnProfileData: (a, b) => acall('migrateOwnProfileData', a, b),
    loadLocalCaches: (email) => acall('loadLocalCaches', email),
  };
}

// Загрузить контакты и их адреса-алиасы (владелец — contactsStore).
export async function loadContacts(deps) {
  deps = Object.assign(defaultAccountLoadDeps(), deps || {});
  // ADR-004 J.5a: proxy на contactsStore singleton owner.
  await deps.contactsStore.loadContacts(deps.email());
  deps.setContacts(deps.contactsStore.state.contacts);
  deps.setContactAliases(deps.contactsStore.state.contactAliases);
}

// Загрузить группы (список, ключи, аватары, иконки) и новые контакты.
export async function loadGroups(deps) {
  deps = Object.assign(defaultAccountLoadDeps(), deps || {});
  const r = await deps.loadGroupsData({
    email: deps.email(),
    fingerprint: deps.fingerprint(),
    aliasesOf: deps.aliasesOf,
    contacts: deps.contacts(),
    requestGroupAvatarHeal: deps.requestGroupAvatarHeal,
  });
  if (r.groups) deps.setGroups(r.groups);
  repointCurrentGroup(deps);
  deps.groupsStore.mergeGroupKeys(r.keys || {});
  deps.groupsStore.mergeGroupAvatars(r.avatars || {});
  deps.groupsStore.mergeGroupIcons(r.icons);
  for (const c of r.newContacts) deps.contacts().push(c);
}

// Перечитывание групп заменяет объекты групп новыми (setGroups). Открытая
// группа осталась бы ссылкой на прежний объект и показывала старый состав:
// приглашённый участник появлялся в groups.json, но счётчик в шапке не менялся
// до повторного открытия чата (приёмка 17.11.2026). Перестановка живёт здесь,
// а не в App.vue: компонент только отдаёт владельцев состояния (ADR-005 W3).
export function repointCurrentGroup(deps) {
  deps = Object.assign(defaultAccountLoadDeps(), deps || {});
  const cur = deps.currentGroup();
  if (!cur) return;
  const fresh = (deps.groups() || []).find((g) => g && g.id === cur.id);
  if (fresh && fresh !== cur) deps.setCurrentGroup(fresh);
}

// Смена СВОЕЙ почты: переименовать старый адрес в группах, где мы участник
// или создатель. Без этого groups.json остаётся со старым адресом, и после
// смены все группы исчезают из UI (фильтр loadGroups сравнивает по email).
// Для ПИРОВ этот путь не нужен — у них он срабатывает автоматически при
// fingerprint-матчинге.
export async function migrateOwnProfile(deps, oldEmail, newEmail) {
  deps = Object.assign(defaultAccountLoadDeps(), deps || {});
  const r = await deps.migrateOwnProfileData(oldEmail, newEmail);
  if (!r) return;
  const profiles = deps.profiles();
  if (profiles && typeof profiles === 'object') profiles[r.key] = r.profile;
  deps.setUserAvatarUrl((r.profile || {}).avatar || deps.userAvatarUrl());
}

// Локальные кэши аккаунта: томбстоуны и курсоры.
export async function initLocalDb(deps) {
  deps = Object.assign(defaultAccountLoadDeps(), deps || {});
  const r = await deps.loadLocalCaches(deps.email());
  if (r.tombstones) deps.setTombstonesCache(r.tombstones);
  if (r.midTombstones) deps.setMidTombstonesCache(r.midTombstones);
  if (r.cursors) deps.setCursorsCache(r.cursors);
}
