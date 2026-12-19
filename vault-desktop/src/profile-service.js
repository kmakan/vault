// Root-service резолверов профиля (имя/аватар) для компонентов.
// Чистые правила остаются в features/profiles.js; здесь — сбор владельцев.
import { profilesState } from './profiles-runtime.js';
import { identityStore } from './identity-state.js';
import { nameOf as profileNameOf, avatarOf as profileAvatarOf, openContactCard as featureOpenContactCard, openContactEdit as featureOpenContactEdit } from './features/profiles.js';

function owners() {
  return {
    profiles: profilesState.profiles,
    localProfiles: profilesState.localProfiles,
    peerKeys: identityStore.state.peerKeys,
  };
}

export function nameOf(email) { return profileNameOf(owners(), email); }
export function avatarOf(email) { return profileAvatarOf(owners(), email); }

export async function openContactCard(email) { return featureOpenContactCard(email); }
export function openContactEdit(email) { return featureOpenContactEdit(email); }

export function mergedProfiles() {
  const merged = { ...(profilesState.profiles || {}) };
  for (const [email, lp] of Object.entries(profilesState.localProfiles || {})) {
    merged[email] = { ...(merged[email] || {}), ...lp };
  }
  return merged;
}
