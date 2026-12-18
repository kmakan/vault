// Runtime-оболочка владельца отправки: реактивный singleton для приложения.
import { reactive } from 'vue';
import { createSendingStore } from './features/sending-store.js';

export const sendingStore = reactive(createSendingStore());
