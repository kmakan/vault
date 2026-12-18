// Root-адаптер Pro-оффера/триала для компонентов.
import { openProOffer as featureOpenProOffer, startTrial as featureStartTrial } from './features/settings-ui.js';
import { uiStore } from './ui-store.js';
import { relayState } from './relay-state.js';
import { sessionStore } from './features/session-store.js';
import * as relay from './relay-client.js';
import { useI18n } from './i18n.js';

export function openProOffer() {
  return featureOpenProOffer({
    setSettingsStartSection: (v) => uiStore.setFormField('settingsStartSection', v),
    setShowSettings: (v) => uiStore.setModal('showSettings', v),
  });
}

export async function startTrial() {
  const t = useI18n().t;
  return featureStartTrial({
    isBusy: () => !!uiStore.getFormField('trialBusy'),
    setBusy: (v) => uiStore.setFormField('trialBusy', !!v),
    email: () => sessionStore.getCurrentEmail(),
    relayTrialStart: (e) => relay.relayTrialStart(e),
    proState: (e) => relay.proState(e),
    fetchTokenInfo: (e) => relay.fetchTokenInfo(e),
    setRelayLimitReached: (v) => relayState.setRelayLimitReached(v),
    setProState: (v) => relayState.setProState(v),
    toast: (m) => uiStore.toast(m),
    t: (k, p) => t(k, p),
  });
}
