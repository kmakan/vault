// Root-адаптер опросов для компонентов.
import { castPollVote as featureCast, sendPoll as featureSend } from './features/poll.js';
import { saveCurrentHistory as featureSaveHistory } from './features/history.js';
import { sessionStore } from './features/session-store.js';
import { chatComposer } from './chat-runtime.js';
import { sendingStore } from './sending-runtime.js';

export { pollVotes, pollOptionCount, pollLead, pollLeadLabel } from './features/poll.js';

function saveCurrentHistory(chatKey) {
  return featureSaveHistory(sessionStore.getCurrentEmail(), chatKey, chatComposer);
}

export function castPollVote(msg, option) {
  return featureCast({ saveCurrentHistory }, msg, option);
}

export async function sendPoll(question, options) {
  return featureSend({ setSending: (v) => sendingStore.setSending(v), saveCurrentHistory }, question, options);
}
