// Root-адаптеры чистых помощников звонка для компонентов.
import { callEventLabel as labelRule, callPillIcon as iconRule, canCallBack as canBackRule, startCall as featureStartCall, callBack as featureCallBack } from './features/calls.js';
import { useSession } from './features/call-session.js';
import { chatStore } from './chat-state.js';
import { identityStore } from './identity-state.js';
import { uiStore } from './ui-store.js';
import { useI18n } from './i18n.js';

export function callEventLabel(msg) { return labelRule(useI18n().t, msg); }
export function callPillIcon(msg) { return iconRule(msg); }
export function canCallBack(msg) {
  return canBackRule({
    expCalls: !!uiStore.getFormField('expCalls'),
    callState: useSession().callState,
    activeChatType: chatStore.state.activeChatType,
    peerKeys: identityStore.state.peerKeys,
    activeChat: chatStore.state.activeChat,
  }, msg);
}

export async function startCall() { return featureStartCall(null); }
export function callBack() { return featureCallBack(null); }
