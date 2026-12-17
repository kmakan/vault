// Singleton-владелец карты профилей и локальных переопределений (ADR-004).
// Профили — данные аккаунта; UI-формы карточки/правки остаются в uiStore.
import { reactive } from 'vue';
export const profilesState = reactive({ profiles: {}, localProfiles: {}, displayName: '', userAvatarUrl: '' });
