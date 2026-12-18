// Root-адаптер действий правки/отмены для компонентов.
import { cancelEdit as featureCancelEdit, startEditMessage as featureStartEditMessage, deleteMessage as featureDeleteMessage, deleteMessageForMe as featureDeleteMessageForMe } from './features/edits.js';
export function cancelEdit() { return featureCancelEdit(null); }

export function startEditMessage(msg) { return featureStartEditMessage(null, msg); }

export async function deleteMessage(msg) { return featureDeleteMessage(null, msg); }
export async function deleteMessageForMe(msg) { return featureDeleteMessageForMe(null, msg); }
