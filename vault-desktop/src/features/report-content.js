// Жалоба на контент: сборка письма (ADR-003 Этап 3, партия 12).
//
// В App.vue остаётся диалог ввода и открытие ссылки — это UI. Здесь только
// текст жалобы, и он уходит по почте на vault-msg@ya.ru, то есть покидает
// устройство, поэтому его форма — тоже контракт, а не черновик.
//
// АДРЕС: vault-msg@ya.ru (ящик оператора на Яндексе). НЕ support@vault-msg.ru:
// у домена vault-msg.ru нет MX, письма на него не доходят — решение владельца
// от 29.10.2026 (Notes/Projects/mailcipher/next.md): почтовый сервер не
// поднимаем, домен-мейл отложен до выручки, работаем через ящик оператора.
//
// ТРИ ФАКТА, КОТОРЫЕ ЛЕГКО ПОТЕРЯТЬ ПРИ ПЕРЕНОСЕ:
//
// 1. ВРЕМЯ ИЩЕТСЯ ПО ТРЁМ ПОЛЯМ ПОДРЯД: msg.time, затем msg.created_at, затем
//    msg.date. Это не избыточность, а эволюция хранилища: письма, написанные
//    в разные годы, лежат с разными именами поля. Жалоба без времени («-»)
//    бесполезна сама по себе, поэтому подстановка сделана в момент жалобы, а не
//    в момент сохранения.
//
// 2. ПУСТОЕ ЗНАЧЕНИЕ ТИПА ЖАЛОБЫ → ПРОПУСК: пользователь нажал Enter, не
//    введя ничего, и строка «Тип: -» честнее строки «Тип: » с хвостом.
//
// 3. ПУСТОЙ ИДЕНТИФИКАТОР НЕ ПОДСТАВЛЯЕТСЯ: msg.id || '-'. В идентификаторе
//    прочерк честнее, чем 'undefined'.

// Время сообщения для жалобы: три поля подряд, последнее — прочерк.
export function messageTimeOf(msg) {
  return msg.time || msg.created_at || msg.date || '-';
}

// Строки жалобы. t — переводчик компонента; он может вернуть undefined на
// незнакомый ключ, поэтому у каждой строки есть запасной русский текст: это
// поведение оригинала, и молчаливая подмена на пустую строку сделала бы письмо
// бессмысленным.
export function buildReportLines({ type, msg, sender }, t) {
  // Запасные тексты убраны: `t()` возвращает сам ключ, и `|| fallback` никогда
  // не срабатывал — в письме оказывался ключ вместо подписи. Полноту ключей
  // теперь гарантирует гейт locale-parity, а не подстраховка в коде.
  return [
    t('report_content_type') + ': ' + (String(type).trim() || '-'),
    t('report_content_sender') + ': ' + sender,
    t('report_content_time') + ': ' + messageTimeOf(msg),
    t('report_content_msg_id') + ': ' + (msg.id || '-'),
  ];
}

// Ящик оператора (тот же, что в «Помощи» и в блоке «Данные и ПДн»): жалоба
// уходит туда, а не в личную почту владельца. Адрес зашит в коде — он не
// зависит от пользователя и не должен приходить из настроек.
//
// С 14.12.2026 это ящик на домене проекта: у домена есть MX и работающая
// исходящая почта (Gmail-псевдоним + DKIM домена), поэтому личный ящик
// оператора больше не нужен.
import api from '../api.js';
import { uiStore } from '../ui-store.js';
import { chatStore } from '../chat-state.js';
import { msgSenderEmail as rootMsgSenderEmail } from '../sender-email.js';
import * as ExtLinks from '../external-links.js';

export const OPERATOR_EMAIL = 'support@vault-msg.tech';

export function defaultReportDeps() {
  return {
    tr: (k) => uiStore.tr(k),
    prompt: (msg, def) => (typeof window !== 'undefined' && window.prompt ? window.prompt(msg, def) : null),
    activeChat: () => chatStore.state.activeChat,
    activeChatType: () => chatStore.state.activeChatType,
    msgSenderEmail: (msg) => rootMsgSenderEmail(msg),
    sendReport: (subject, body) => api.sendEmail('local', { to: OPERATOR_EMAIL, subject, body }),
    notify: (text) => uiStore.toast(text),
    openExternalUrl: (url) => ExtLinks.openExternalUrl(url),
  };
}

// mailto со собранным текстом — ЗАПАСНОЙ путь, когда письмо из приложения
// отправить не удалось (нет соединения с SMTP). Адрес здесь тот же самый.
export function buildReportMailto(subject, lines) {
  return 'mailto:' + OPERATOR_EMAIL + '?subject=' + encodeURIComponent(subject)
    + '&body=' + encodeURIComponent(lines.join('\n'));
}

// Поток жалобы на контент: спрашиваем тип, собираем письмо и ОТПРАВЛЯЕМ ЕГО
// ИЗ ПРИЛОЖЕНИЯ через штатный SMTP-мост. Внешний почтовый клиент не нужен:
// 12.11 при разборе жалоб для RuStore §3.5 выяснилось, что mailto-intent на
// чистом Android никуда не ведёт (обработчика может не быть вовсе), и жалоба
// молча терялась. На телефоне это выглядело как «нажал — ничего не произошло».
//
// mailto остаётся запасным путём: если SMTP недоступен (нет сети, сессия
// разорвана), письмо всё равно можно отправить вручную — лучше, чем потерять
// жалобу. Отмена пользователя (null из prompt) — не ошибка.
export async function reportMessageContent(deps, msg) {
  deps = Object.assign(defaultReportDeps(), deps || {});
  const type = await deps.prompt(
    deps.tr('report_content_prompt'),
    deps.tr('report_type_spam_default'));
  if (type === null) return; // отмена
  const sender = deps.msgSenderEmail(msg)
    || (deps.activeChatType() === 'chat' ? deps.activeChat() : '')
    || '-';
  const lines = buildReportLines({ type, msg, sender }, deps.tr);
  const subject = deps.tr('report_content_subject');
  try {
    await deps.sendReport(subject, lines.join('\n'));
    if (deps.notify) deps.notify(deps.tr('report_content_sent'));
    return;
  } catch (e) {
    console.warn('[report] in-app send failed, falling back to mailto:', e);
  }
  await deps.openExternalUrl(buildReportMailto(subject, lines));
}
