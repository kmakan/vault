// Root-адаптер действий правки/отмены для компонентов.
import { cancelEdit as featureCancelEdit } from './features/edits.js';
export function cancelEdit() { return featureCancelEdit(null); }
