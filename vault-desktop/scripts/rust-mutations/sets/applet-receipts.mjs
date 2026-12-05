// Набор мутаций: applet-receipts (квитанции на платные апплеты).
//
// Вопрос к тестам: поймают ли они правдоподобную поломку? Квитанция — это
// деньги, поэтому проверяем самые опасные упрощения: поле выпадает из подписи,
// проверка подписи отключена, квитанция открывает чужой major или чужого
// покупателя, дешёвые проверки полей сняты.
export default {
  id: 'applet-receipts',
  file: 'vault-client/src/vault/applet_receipts.rs',
  smoke: 'cargo test -p vault-client --lib applet_receipts',
  crate: 'vault-client',
  pkg: 'vault-client',
  kind: 'lib',
  mutations: [
    {
      name: 'мажорная версия выпала из подписи',
      pattern: '            self.applet_id, self.major, self.payment_id, self.buyer_pubkey',
      replacement: '            self.applet_id, 1, self.payment_id, self.buyer_pubkey',
    },
    {
      name: 'ключ покупателя выпал из подписи',
      pattern: '            self.applet_id, self.major, self.payment_id, self.buyer_pubkey',
      replacement: '            self.applet_id, self.major, self.payment_id, ""',
    },
    {
      name: 'подпись квитанции не проверяется',
      pattern: `    verifying
        .verify(receipt.signing_input().as_bytes(), &signature)
        .map_err(|_| "подпись квитанции не совпадает с содержимым".to_string())`,
      replacement: '    let _ = (verifying, signature);\n    Ok(())',
    },
    {
      name: 'квитанция открывает любой major',
      pattern: '    if receipt.major != major {',
      replacement: '    if false {',
    },
    {
      name: 'квитанция открывает любого покупателя',
      pattern: '    if !receipt.buyer_pubkey.eq_ignore_ascii_case(buyer_pubkey) {',
      replacement: '    if false {',
    },
    {
      name: 'длина идентификатора платежа не проверяется',
      pattern: '        if pid.len() < 6 || pid.len() > MAX_PAYMENT_ID {',
      replacement: '        if false {',
    },
    {
      name: 'мажор всегда 1 (покупка 2.x открывала бы 1.x)',
      pattern: '        .and_then(|m| m.parse::<u32>().ok())',
      replacement: '        .and_then(|_| Some(1u32))',
    },
  ],
};
