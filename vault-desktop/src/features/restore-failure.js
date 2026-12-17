// Восстановление сессии: разбор причины отказа (ADR-003, партия 16).
// Реализация — в root-модуле ../restore-failure.js, чтобы features/recovery-ui.js
// могла использовать его без импорта фичи (ADR-004).
export { restoreErrorMessage, restoreConfigFields, buildRestoreFailureState } from '../restore-failure.js';
