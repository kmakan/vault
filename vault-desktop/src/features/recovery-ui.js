// Экран восстановления: выбор файла, разбор причины отказа, отправка
// эскроу-письма — ADR-005 W3.
// Владельцы: sessionStore (email/loginError), uiStore (поля формы/тосты/tr/api
// не нужен — api.email), root restore-failure, RecoveryEscrow.
import api from '../api.js';
import { uiStore } from '../ui-store.js';
import { sessionStore } from '../session-state.js';
import { buildRestoreFailureState } from '../restore-failure.js';
import * as RecoveryEscrow from '../recovery-escrow.js';

export async function onRecoveryFilePicked(event) {
  const file = event.target.files && event.target.files[0];
  if (!file) return;
  uiStore.setFormField('recoveryFileJson', await file.text());
  uiStore.setFormField('recoveryFileName', file.name);
}

export function showRestoreFailure() {
  sessionStore.setCurrentEmail(api.email || sessionStore.getCurrentEmail());
  const st = buildRestoreFailureState(
    api.lastRestoreError, api.savedConfig, (k) => uiStore.tr(k),
  );
  sessionStore.state.loginError = st.loginError;
  uiStore.setFormField('imapServer', st.imapServer);
  uiStore.setFormField('imapPort', st.imapPort);
  uiStore.setFormField('smtpServer', st.smtpServer);
  uiStore.setFormField('smtpPort', st.smtpPort);
  uiStore.setModal('showServerSettings', st.showServerSettings);
  uiStore.setFormField('mailProvider', st.mailProvider);
}

export async function onRecoveryCreated({ mnemonic }) {
  console.log('[recovery] onRecoveryCreated, words len =', mnemonic ? mnemonic.split(/\s+/).length : 0);
  try {
    const r = await RecoveryEscrow.sendEscrowEmail(
      sessionStore.getCurrentEmail(), mnemonic, 'recovery_spam_toast');
    uiStore.toast(uiStore.tr(r.spamToastKey), 10000);
    RecoveryEscrow.locateEscrowFlow(r.wrappedJson);
  } catch (e) {
    console.error('escrow send failed:', e);
    uiStore.toast((uiStore.tr('recovery_escrow_failed')) + (e.message || e));
  }
}
