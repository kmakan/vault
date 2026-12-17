// Ignore-лист (E2E-блокировка отправителя) — ADR-003/ADR-005.
// Реализация хранения и правил — в root-модуле ../ignore-list.js, чтобы
// features/block-user.js могла её использовать без импорта фичи (ADR-004).
export { loadIgnoredUsers, saveIgnoredUsers, ignoreUser, unignoreUser, isAddressIgnored } from '../ignore-list.js';
