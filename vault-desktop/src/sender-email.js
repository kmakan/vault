// Root-адаптер: msg-объект → чистый адрес отправителя (через message-format).
import { senderEmail } from './message-format.js';
export function msgSenderEmail(msg) {
  if (msg == null) return '';
  const raw = typeof msg === 'string' ? msg : msg.sender_id || '';
  return senderEmail(raw);
}
