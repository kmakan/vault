// Общие действия прокрутки/мобильного чата без привязки к feature-модулю.
// Вынесено из features/chat-ui.js, чтобы features/notes.js не импортировала фичу.
import { nextTick } from 'vue';
import { uiStore } from './features/session-store.js';

export function openMobileChat() {
  const w = typeof window !== 'undefined' ? window : null;
  const mobile = !!w && (w.innerWidth < 768 || w.innerHeight < 480);
  if (mobile) uiStore.setModal('mobileChatOpen', true);
}

export function scrollToBottom(force = false) {
  nextTick(() => {
    const el = typeof document !== 'undefined' ? document.querySelector('.messages') : null;
    if (!el) return;
    const nearBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 150;
    if (force || nearBottom) el.scrollTop = el.scrollHeight;
  });
}
