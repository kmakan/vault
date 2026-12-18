// Root-адаптер подписи TTL исчезающих сообщений для компонентов.
import { ephemeralLabel as featureLabel } from './features/ephemeral.js';
export function ephemeralLabel(sec) { return featureLabel(null, sec); }
