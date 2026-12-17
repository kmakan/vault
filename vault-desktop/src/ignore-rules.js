// Чистые правила ignore-листа: «кто скрыт у нас» с учётом алиасов peer-ключа.
// Вынесены из features/contacts.js в root-примитив, чтобы features/ignored-users.js
// не импортировала другую фичу (ADR-004, feature-import-gate).

export function isIgnored(ignoredUsers, peerKeys, email) {
  const key = String(email || '').toLowerCase();
  if (!key || !ignoredUsers) return false;
  if (ignoredUsers[key]) return true;
  const pk = peerKeys && (peerKeys[key] || peerKeys[email]);
  if (!pk) return false;
  for (const k of Object.keys(ignoredUsers)) {
    if (peerKeys[k] === pk) return true;
  }
  return false;
}

export function addIgnored(ignoredUsers, key, ts) {
  const k = String(key || '').toLowerCase().trim();
  const out = { ...(ignoredUsers || {}) };
  if (!k) return out;
  out[k] = ts;
  return out;
}

export function removeIgnored(ignoredUsers, email, peerKeys) {
  const key = String(email || '').toLowerCase().trim();
  const src = ignoredUsers || {};
  if (!key) return { ...src };
  const pk = peerKeys && (peerKeys[key] || peerKeys[email]);
  const out = {};
  for (const k of Object.keys(src)) {
    if (k === key || (pk && peerKeys[k] === pk)) continue;
    out[k] = src[k];
  }
  return out;
}
