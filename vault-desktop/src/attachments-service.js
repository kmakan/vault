// Root-адаптер вложений/голосовых для компонентов.
import { downloadAttachmentFile, toggleVoiceNote as featureToggleVoiceNote, downloadDodAttachment as featureDownloadDodAttachment } from './features/attachments.js';
import { resolveChatKey } from './features/chat.js';
import { groupsStore } from './groups-runtime.js';
import { dodCacheState } from './dod-cache-runtime.js';
import { saveCurrentHistory as featureSaveHistory } from './features/history.js';
import { sessionStore } from './features/session-store.js';
import { chatComposer } from './chat-runtime.js';
import { uiStore } from './ui-store.js';

export { downloadAttachmentFile };

export async function toggleVoiceNote(msg, attachment) {
  const isAndroidClient = typeof navigator !== 'undefined' && /Android/i.test(navigator.userAgent || '');
  const voicePlayingId = uiStore.getFormField('voicePlayingId') || '';
  const next = await featureToggleVoiceNote({
    isAndroidClient,
    voicePlayingId,
    showToast: (m, ms) => uiStore.toast(m, ms),
    t: uiStore.tr,
  }, msg, attachment);
  uiStore.setFormField('voicePlayingId', next || '');
}

export async function downloadDodAttachment(msg, attachment, forceUpdate) {
  return featureDownloadDodAttachment({
    resolveChatKey,
    groupKeys: groupsStore.state.groupKeys,
    dodCache: dodCacheState.cache,
    forceUpdate: forceUpdate || (() => {}),
    saveCurrentHistory: (k) => featureSaveHistory(sessionStore.getCurrentEmail(), k, chatComposer),
  }, msg, attachment);
}
