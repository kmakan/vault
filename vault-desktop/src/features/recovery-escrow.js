// Эскроу ключа восстановления — реализация в root-модуле ../recovery-escrow.js,
// чтобы features/recovery-ui.js могла его использовать без импорта фичи (ADR-004).
export { sendEscrowEmail, locateEscrowFlow, DEFAULT_ESCROW_DEPS } from '../recovery-escrow.js';
