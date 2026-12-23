// Root-адаптер действий экрана входа для компонентов.
import { sessionStore } from './session-state.js';
import { uiStore } from './ui-store.js';
import { useI18n } from './i18n.js';
import * as PdnNotice from './features/pdn-notice.js';
import * as AuthFlowFeature from './features/auth-flow.js';
import * as RecoveryFeature from './features/recovery.js';
import * as RecoveryUiFeature from './features/recovery-ui.js';
import * as SettingsUiFeature from './features/settings-ui.js';
import { findProvider, providerHintId, MAIL_PROVIDERS, CUSTOM_PROVIDER_ID } from './mailProviders.js';

export { MAIL_PROVIDERS, CUSTOM_PROVIDER_ID };

export function pdnConsentDocs() { return PdnNotice.consentDocs(useI18n().t); }
export function pdnConsentItems() { return PdnNotice.processedItems(useI18n().t); }

export function mailProviderHint() {
  const t = useI18n().t;
  const id = providerHintId(uiStore.getFormField('mailProvider'), uiStore.getFormField('imapServer'));
  const p = findProvider(id);
  if (!p) return '';
  return p.hint_key ? t(p.hint_key) : (p.hint || '');
}

export async function login() {
  const t = useI18n().t;
  return PdnNotice.loginWithConsent({
    consentAccepted: () => !!uiStore.getFormField('pdnConsent'),
    setLoginError: (m) => { sessionStore.state.loginError = m; },
    tr: (k) => t(k),
    runLogin: () => AuthFlowFeature.login(null),
  });
}

export function onPdnConsentChange(e) {
  return PdnNotice.acceptConsent({
    storage: (typeof localStorage !== 'undefined') ? localStorage : null,
    setConsent: (v) => { uiStore.setFormField('pdnConsent', !!v); },
  }, e.target.checked);
}

export function onMailProviderChange() { return SettingsUiFeature.onMailProviderChange(); }
export async function onRecoveryFilePicked(e) { return RecoveryUiFeature.onRecoveryFilePicked(e); }

export async function loginWithRecovery() {
  const t = useI18n().t;
  return PdnNotice.loginWithConsent({
    consentAccepted: () => !!uiStore.getFormField('pdnConsent'),
    setLoginError: (m) => { sessionStore.state.loginError = m; },
    tr: (k) => t(k),
    runLogin: () => RecoveryFeature.loginWithRecovery(null),
  });
}
