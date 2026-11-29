// Набор мутаций: rust-relay-license — кто вправе получить лицензию проекта.
//
// ЗАЧЕМ. Лицензия одна на аккаунт и открывает платные возможности в ДВУХ
// приложениях. Здесь решается, кому сервер её отдаёт: подпись должна быть
// свежей, одноразовой, привязанной к аккаунту И устройству, а сертификат
// устройства — действующим и выданным именно этим аккаунтом. Ошибка в любом
// из этих условий не видна «на глаз»: тест с валидной подписью зеленеет и на
// сломанной проверке.
//
// Мутируем: обе границы окна метки времени, одноразовость nonce и его чистку,
// отзыв и домен сертификата, привязку подписи к аккаунту/устройству/времени,
// а также то, что подписывает именно ключ УСТРОЙСТВА из сертификата.
//
// Что осталось неизмеримым осознанно: сравнение `device_pub` с ключом аккаунта
// (`ForeignDevice`) — это защита от бессмысленного сертификата «сам себе», а не
// граница доступа: подпись аккаунта и так проходит по первой ветке. Форма
// ключей (`BadKey`) — её ловит сам парсер, а не тест-сценарий.
export default {
  id: 'rust-relay-license',
  crate: 'vault-relay',
  pkg: 'vault-relay',
  kind: 'lib',
  file: 'vault-relay/src/license.rs',
  smoke: 'cargo test -p vault-relay --lib license',
  timeoutMs: 600_000,
  mutations: [
    { name: 'старое сообщение принимается (перехваченная подпись живёт вечно)',
      pattern: '    ts <= now.saturating_add(CLOCK_SKEW_SECS) && ts.saturating_add(CLOCK_SKEW_SECS) >= now',
      replacement: '    ts <= now.saturating_add(CLOCK_SKEW_SECS)' },
    { name: 'nonce не сжигается — один запрос можно повторять',
      pattern: '        if nonce.trim().is_empty() || self.seen.contains_key(nonce) {',
      replacement: '        if nonce.trim().is_empty() {' },
    { name: 'пустой nonce принимается (повтор ничем не отличим от первого запроса)',
      pattern: '        if nonce.trim().is_empty() || self.seen.contains_key(nonce) {',
      replacement: '        if self.seen.contains_key(nonce) {' },
    { name: 'окно nonce чистится целиком (повтор сразу после любого запроса)',
      pattern: '        self.seen.retain(|_, ts| *ts >= horizon);',
      replacement: '        self.seen.clear();' },
    { name: 'отозванная подписка считается живой лицензией',
      pattern: '    if revoked || paid_until <= now {',
      replacement: '    if paid_until <= now {' },
    { name: 'устройство проверяется ключом аккаунта (сертификат ничего не разрешает)',
      pattern: '            verify_signature(&device_pub, &message, sig_hex)?;',
      replacement: '            verify_signature(account_pub, &message, sig_hex)?;' },
    { name: 'отозванный сертификат устройства принимается',
      pattern: '        if self.payload.revoked {',
      replacement: '        if false {' },
    { name: 'сертификат проверяется доменом лицензии (подписи двух протоколов смешались)',
      pattern: '        input.extend_from_slice(DEVICE_DOMAIN);',
      replacement: '        input.extend_from_slice(LICENSE_DOMAIN);' },
    { name: 'подпись не привязана к устройству (fp не входит в сообщение)',
      pattern: '    buf.extend_from_slice(device_fp.trim().to_ascii_lowercase().as_bytes());',
      replacement: '    buf.push(0);' },
    { name: 'подпись не привязана к аккаунту (одной подписью можно назваться другим)',
      pattern: '    buf.extend_from_slice(account_pub.trim().to_ascii_lowercase().as_bytes());',
      replacement: '    buf.push(0);' },
    { name: 'метка времени не входит в сообщение (свежесть проверять не на чем)',
      pattern: '    buf.extend_from_slice(ts.to_string().as_bytes());',
      replacement: '    buf.push(0);' },
  ],
};
