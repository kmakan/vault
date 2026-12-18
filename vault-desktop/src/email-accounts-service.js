// Сервис почтовых аккаунтов и отправки писем (root-адаптер над api).
// Компоненты не импортируют api напрямую.
import api from './api.js';

export async function listEmailAccounts() {
  return api.getEmailAccounts();
}

export async function createEmailAccount(form) {
  return api.createEmailAccount(form);
}

export async function deleteEmailAccount(id) {
  return api.deleteEmailAccount(id);
}

export async function sendEmailFromAccount(accountId, payload) {
  return api.sendEmail(accountId, payload);
}
