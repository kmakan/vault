// Root-адаптер подписи TTL исчезающих сообщений для компонентов.
import { ephemeralLabel as featureLabel, applyEphemeral as featureApplyEphemeral } from './features/ephemeral.js';
export function ephemeralLabel(sec) { return featureLabel(null, sec); }

export async function applyEphemeral(seconds) { return featureApplyEphemeral(null, seconds); }
