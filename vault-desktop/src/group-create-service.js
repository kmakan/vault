// Root-адаптер создания группы и выбора аватара новой группы.
import { createGroupFlow } from './features/groups-create.js';
import { createGroupAndClose as featureCreateGroupAndClose } from './features/group-members.js';
import { onNewGroupAvatarSelected as featureOnAvatar } from './features/group-management.js';
import { uiStore } from './ui-store.js';

export async function createGroup() {
  return createGroupFlow(null, {
    name: uiStore.getFormField('newGroupName') || '',
    avatar: uiStore.getFormField('newGroupAvatar') || '',
  });
}
export function createGroupAndClose() {
  return featureCreateGroupAndClose({ createGroup: () => createGroup() });
}
export async function onNewGroupAvatarSelected(e) {
  return featureOnAvatar(null, e);
}
