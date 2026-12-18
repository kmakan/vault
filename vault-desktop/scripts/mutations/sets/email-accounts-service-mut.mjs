// Набор мутаций: email-accounts-service-mut
// Цель: убедиться, что смоук email-accounts-service-smoke.mjs ловит поломки.
export default {
  id: 'email-accounts-service-mut',
  file: 'src/email-accounts-service.js',
  smoke: 'email-accounts-service-smoke.mjs',
  mutations: [
    { name: "список аккаунтов не запрашивается",
      pattern: "  return api.getEmailAccounts();",
      replacement: "  return [];" },
    { name: "аккаунт не создаётся",
      pattern: "  return api.createEmailAccount(form);",
      replacement: "  return null;" },
    { name: "аккаунт не удаляется",
      pattern: "  return api.deleteEmailAccount(id);",
      replacement: "  return undefined;" },
    { name: "письмо не отправляется",
      pattern: "  return api.sendEmail(accountId, payload);",
      replacement: "  return { ok: true };" },
  ],
};
