// Root-адаптер жалобы на содержимое сообщения для компонентов.
import { reportMessageContent as featureReport } from './features/report-content.js';
export async function reportMessageContent(msg) { return featureReport(null, msg); }
