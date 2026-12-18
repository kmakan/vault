// Root-адаптер вложений/голосовых для компонентов.
import { downloadAttachmentFile, toggleVoiceNote as featureToggleVoiceNote } from './features/attachments.js';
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
