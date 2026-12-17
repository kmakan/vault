// Singleton-владелец состояния duress-замка (ADR-004).
// Чистый state.js остаётся без импортов (контракт check-template E1-spread для других мест);
// App и features/duress.js работают с одним реактивным владельцем.
import { reactive } from 'vue';
import { duressState } from './features/duress/state.js';
export const duressStateOwner = reactive(duressState());
