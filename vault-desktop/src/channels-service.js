// Root-адаптер действий канала для компонентов.
import { copyChannelLink as featureCopyChannelLink, channelById as featureChannelById, copyChannelLinkById as featureCopyChannelLinkById, deleteChannelConfirmed as featureDeleteChannelConfirmed, renameChannel as featureRenameChannel, selectChannel as featureSelectChannel, createChannelAndClose as featureCreateChannelAndClose, joinChannelAndClose as featureJoinChannelAndClose } from './features/channels.js';
export function copyChannelLink() { return featureCopyChannelLink(null); }

export function channelById(id) { return featureChannelById(id); }
export function copyChannelLinkById(id) { return featureCopyChannelLinkById(null, id); }
export async function deleteChannelConfirmed() { return featureDeleteChannelConfirmed(null); }
export async function renameChannel(id) { return featureRenameChannel(null, id); }

export async function selectChannel(ch) { return featureSelectChannel(ch, null); }
export async function createChannelAndClose() { return featureCreateChannelAndClose(null); }
export async function joinChannelAndClose() { return featureJoinChannelAndClose(null); }
