// Root-адаптер действий реакций для компонентов.
import { toggleReaction as featureToggle, toggleReactionPicker as featurePicker } from './features/reactions.js';

export function toggleReaction(msgId, emoji) { return featureToggle(null, msgId, emoji); }
export function toggleReactionPicker(msgId) { return featurePicker(null, msgId); }
