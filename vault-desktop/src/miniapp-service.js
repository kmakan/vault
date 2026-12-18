// Root-адаптер действий мини-аппов из сообщения для компонентов.
import { trustMiniAppAuthor as featureTrust } from './features/miniapp.js';
import { installMiniappFromMessage, openMiniappFromMessage } from './features/applets.js';
import { uiStore } from './ui-store.js';
import { chatStore } from './chat-state.js';
import { useI18n } from './i18n.js';

export async function trustMiniAppAuthor(msg) {
  const t = useI18n().t;
  return featureTrust(msg, { toast: (m, ms) => uiStore.toast(m, ms), t: (k) => t(k) });
}
export async function installMiniapp(msg) {
  const t = useI18n().t;
  return installMiniappFromMessage(msg, {
    confirm: (m) => window.confirm(m), toast: (m, ms) => uiStore.toast(m, ms), t: (k, p) => t(k, p),
  });
}
export async function openMiniapp(msg) {
  const t = useI18n().t;
  return openMiniappFromMessage(msg, {
    confirm: (m) => window.confirm(m), toast: (m, ms) => uiStore.toast(m, ms), t: (k, p) => t(k, p),
    activeChat: () => chatStore.state.activeChat,
  });
}
