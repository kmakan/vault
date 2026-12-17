// Варианты TTL исчезающих сообщений (v + ключ локали).
export const EPHEMERAL_OPTIONS = [
  { v: 0, labelKey: 'ephemeral_ttl_off' },
  { v: 300, labelKey: 'ephemeral_ttl_5m' },
  { v: 3600, labelKey: 'ephemeral_ttl_1h' },
  { v: 86400, labelKey: 'ephemeral_ttl_1d' },
  { v: 604800, labelKey: 'ephemeral_ttl_1w' },
];
