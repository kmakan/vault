// Root-адаптер полного обновления группы для компонентов.
import { refreshGroupFull as featureRefresh } from './features/group-management.js';
export async function refreshGroupFull() { return featureRefresh(null); }
