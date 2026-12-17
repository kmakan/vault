// Чистое правило отпечатков: два адреса — один человек, если у них общий
// публичный ключ (смена почты оставляет старый адрес в peer_keys).
// Root-примитив, чтобы features/members.js и features/group-management.js
// не импортировали друг друга (ADR-004, feature-import-gate).
export function emailsShareFingerprint(peerKeys, emailA, emailB) {
  const keys = peerKeys || {};
  const ka = keys[emailA || ''] || keys[String(emailA || '').toLowerCase()];
  const kb = keys[emailB || ''] || keys[String(emailB || '').toLowerCase()];
  return !!(ka && kb && ka === kb);
}
