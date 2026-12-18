// Root-адаптер действий правки/отмены для компонентов.
import { cancelEdit as featureCancelEdit, startEditMessage as featureStartEditMessage } from './features/edits.js';
export function cancelEdit() { return featureCancelEdit(null); }

export function startEditMessage(msg) { return featureStartEditMessage(null, msg); }
