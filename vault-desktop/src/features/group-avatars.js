// Feature module: аватары групп — самовосстановление (heal-протокол).
// Реализация правил вынесена в root-примитив ../avatar-heal.js, чтобы
// features/group-meta.js мог использовать healFromMessage/replyHeal без
// импорта фичи (ADR-004, feature-import-gate). Здесь — прежний публичный контракт.
export { healFromMessage, replyHeal, requestHeal } from '../avatar-heal.js';
