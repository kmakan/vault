// Runtime-оболочка владельца инвайтов: реактивный singleton для приложения.
import { reactive } from 'vue';
import { createInvitesStore } from './features/invites-store.js';

export const invitesStore = reactive(createInvitesStore());
