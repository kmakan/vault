// Root-адаптер callback-кнопок бота для компонентов.
import { onBotCallback as featureBotCallback } from './features/bot-ui.js';
import { chatStore } from './chat-state.js';
import { groupsStore } from './groups-runtime.js';
import { identityStore } from './identity-state.js';
import { uiStore } from './ui-store.js';
import { useI18n } from './i18n.js';

export async function onBotCallback({ msg, button }) {
  const t = useI18n().t;
  return featureBotCallback({
    msg, button,
    deps: {
      activeChat: () => chatStore.state.activeChat,
      activeChatType: () => chatStore.state.activeChatType,
      currentGroup: () => chatStore.state.currentGroup,
      groupKeys: () => groupsStore.state.groupKeys,
      peerKeys: () => identityStore.state.peerKeys,
      peerPqKeys: () => identityStore.state.peerPqKeys,
      toast: (m, ms) => uiStore.toast(m, ms),
      t: (k) => t(k),
    },
  });
}
