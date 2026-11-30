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
// отзыв и домен сертификата, версию формы, состав подписываемого сообщения
// (домен, JSON, нормализация полей) и то, что подписывает именно ключ
// УСТРОЙСТВА из сертификата.
//
// Что осталось неизмеримым осознанно: сравнение `device_pub` с ключом аккаунта
// (`ForeignDevice`) — защита от бессмысленного сертификата «сам себе», а не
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
      replacement: '            verify_signature(&payload.account, &message, sig_hex)?;' },
    { name: 'отозванный сертификат устройства принимается',
      pattern: '        if self.payload.revoked {',
      replacement: '        if false {' },
    { name: 'сертификат проверяется доменом лицензии (подписи двух протоколов смешались)',
      pattern: '        input.extend_from_slice(DEVICE_DOMAIN);',
      replacement: '        input.extend_from_slice(LICENSE_DOMAIN);' },
    { name: 'версия формы не проверяется (запрос чужой версии разбирается наугад)',
      pattern: '    if payload.v != LICENSE_VERSION {',
      replacement: '    if false {' },
    { name: 'домен не входит в сообщение (подпись лицензии = подпись любого другого запроса)',
      pattern: '    buf.extend_from_slice(LICENSE_DOMAIN);',
      replacement: '    buf.clear();' },
    { name: 'полезная нагрузка не входит в сообщение (подписывается пустота)',
      pattern: '    buf.extend_from_slice(&json);',
      replacement: '    let _ = &json;' },
    { name: 'ключ аккаунта не нормализуется (тот же аккаунт в верхнем регистре — другая форма)',
      pattern: '            account: account.trim().to_ascii_lowercase(),',
      replacement: '            account: account.trim().to_string(),' },
    { name: 'устройство не нормализуется (fp в другом регистре не проходит)',
      pattern: '            device: device.trim().to_ascii_lowercase(),',
      replacement: '            device: device.trim().to_string(),' },
  ],
};
