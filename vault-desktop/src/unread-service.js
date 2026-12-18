// Root-адаптер правил непрочитанных/ mute для компонентов.
import { isMuted as featureIsMuted } from './features/unread.js';
export function isMuted(key) { return featureIsMuted(key); }
