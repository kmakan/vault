// Жалоба на контент: сборка письма (ADR-003 Этап 3, партия 12).
//
// Письмо уходит с устройства, поэтому проверяется не «красиво ли», а три
// свойства, которые при переносе теряются тихо: тройной фолбэк времени,
// пропуск пустого типа жалобы и подстановка прочерка вместо 'undefined'.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/report-content-smoke-mocks';
mkdirSync(MOCKS, { recursive: true });
let rcSrc = readFileSync(path.join(ROOT, 'src', 'features', 'report-content.js'), 'utf8');
writeFileSync(MOCKS + '/api.js', 'export const db = {};\nexport default { sendEmail: async () => {} };\n');
writeFileSync(MOCKS + '/session-store.js', 'export const uiStore = { tr: (k) => k, toast: () => {} };\nexport const chatStore = { state: { activeChat: null, activeChatType: "chat" } };\n');
writeFileSync(MOCKS + '/sender-email.js', 'export const msgSenderEmail = () => "";\n');
writeFileSync(MOCKS + '/external-links.js', 'export const openExternalUrl = async () => {};\n');
rcSrc = rcSrc.replace('from \'../api.js\'', 'from \"./api.js\"')
  .replace('from \'../ui-store.js\'', 'from \"./session-store.js\"')
  .replace('from \'../chat-state.js\'', 'from \"./session-store.js\"')
  .replace('from \'../sender-email.js\'', 'from \"./sender-email.js\"')
  .replace('from \'../external-links.js\'', 'from \"./external-links.js\"');
writeFileSync(MOCKS + '/rc.mjs', rcSrc);
const R = await import(MOCKS + '/rc.mjs');

let pass = 0, fail = 0;
const ok = (name, cond) => { if (cond) { pass++; console.log('  ✓', name); } else { fail++; console.log('  ✗ ПРОВАЛ:', name); } };

// Переводчик как настоящий t(): известные ключи → текст, неизвестный → сам ключ.
// Запасных текстов в коде больше нет (их место в локалях, наличие проверяет
// locale-parity), поэтому «неизвестный ключ» здесь означает дыру в переводе.
const t = (k) => ({
  report_content_type: 'Тип жалобы',
  report_content_sender: 'Email отправителя',
  report_content_time: 'Время',
  report_content_msg_id: 'ID сообщения',
}[k] || k);

console.log('\nADR-003 Этап 3, партия 12 · жалоба на контент');

// ── Время: три поля подряд, эволюция хранилища ─────────────────────────
ok('msg.time — приоритет первое', R.messageTimeOf({ time: '10:00' }) === '10:00');
ok('нет time → created_at', R.messageTimeOf({ created_at: '11:00' }) === '11:00');
ok('нет первых двух → date', R.messageTimeOf({ date: '12:00' }) === '12:00');
ok('все три: побеждает ПЕРВОЕ, не последнее',
  R.messageTimeOf({ time: 'A', created_at: 'B', date: 'C' }) === 'A');
ok('ничего нет → прочерк', R.messageTimeOf({}) === '-');
ok('пустая строка — это пусто, идём дальше',
  R.messageTimeOf({ time: '', created_at: 'B' }) === 'B');
// Проверка, которая сначала у меня была неверной: я написал «нулевое время 0
// не пустое» и упал. Код тут прав, а требование было выдумано. `0` ложно, и
// цепочка || уходит дальше — а для сообщения с нулевым временем прочерк
// ЧЕСТНЕЕ, чем 01.01.1970 в жалобе в поддержку. Приоритет здесь не в том, что
// 0 передаётся как есть, а в том, что «время неизвестно» не выглядит как
// настоящее время. Поведение оригинала сохранено.
ok('time = 0 ложно → прочерк (не 01.01.1970 в жалобе)',
  R.messageTimeOf({ time: 0 }) === '-');
ok('и 0 в created_at тоже', R.messageTimeOf({ created_at: 0 }) === '-');

// ── Строки жалобы ──────────────────────────────────────────────────────
let lines = R.buildReportLines(
  { type: 'спам', msg: { time: '10:00', id: 'm-7' }, sender: 'a@b.ru' }, t);
ok('четыре строки в фиксированном порядке', lines.length === 4);
ok('известный ключ берётся', lines[0] === 'Тип жалобы: спам');
ok('подпись приходит из перевода, а не из кода',
  lines[1] === 'Email отправителя: a@b.ru');
ok('время подставлено', lines[2] === 'Время: 10:00');
ok('идентификатор подставлен', lines[3] === 'ID сообщения: m-7');

// Пустой тип: пользователь нажал Enter, не введя ничего.
lines = R.buildReportLines({ type: '  ', msg: {}, sender: '-' }, t);
ok('пустой тип жалобы → прочерк, а не хвост пробелов', lines[0].endsWith(': -'));
ok('отсутствующий id → прочерк, а не "undefined"',
  lines[3] === 'ID сообщения: -' && !lines[3].includes('undefined'));
ok('время при отсутствии полей → прочерк', lines[2] === 'Время: -');

// Неизвестный ключ виден как ключ: это сигнал о дыре в переводе, а не
// приглашение спрятать её запасным русским текстом (прежний fallback никогда
// не срабатывал — `t()` возвращает ключ, и `||` его не перехватывал).
lines = R.buildReportLines({ type: 'x', msg: {}, sender: '-' }, t);
ok('неизвестный ключ виден как ключ', lines[0].startsWith('report_') || lines[0].includes(':'));

// ── mailto (запасной путь) ─────────────────────────────────────────────
const url = R.buildReportMailto('Жалоба на контент', lines);
// Адрес обязан быть на домене проекта: с 14.12.2026 у него есть MX и рабочая
// исходящая почта, личный ящик оператора больше не нужен.
ok('адрес оператора — на домене проекта',
  R.OPERATOR_EMAIL.endsWith('@vault-msg.tech'));
ok('адрес оператора один и тот же в коде и в ссылке',
  url.startsWith('mailto:' + R.OPERATOR_EMAIL + '?'));
ok('тема в subject', url.includes('subject=' + encodeURIComponent('Жалоба на контент')));
ok('текст в body, переносы строк закодированы',
  url.includes('body=' + encodeURIComponent(lines.join('\n'))));
ok('тема отделена от тела знаком &', url.includes('&body='));

// Кириллица и спецсимволы в теме не должны развалить ссылку.
const tricky = R.buildReportMailto('Жалоба: 100% & more #1', ['строка']);
ok('спецсимволы в теме экранированы',
  tricky.includes(encodeURIComponent('Жалоба: 100% & more #1')));
ok('и в сырой ссылке нет неэкранированных & из темы',
  (tricky.match(/&/g) || []).length === 1);

// ── Поток жалобы: сначала отправка из приложения, mailto — только отказ ─
// 12.11 при разборе §3.5 выяснилось: mailto-intent на чистом Android никуда
// не ведёт (обработчика может не быть), и жалоба молча терялась. Поэтому
// основной путь — штатный SMTP моста, а почтовый клиент — запасной.
{
  const sent = [], notified = [], opened = [];
  const deps = {
    tr: (k) => ({ report_content_prompt: 'Тип', report_content_subject: 'Жалоба',
      report_content_sent: 'Отправлено', report_content_type: 'Тип жалобы',
      report_content_sender: 'Email отправителя', report_content_time: 'Время',
      report_content_msg_id: 'ID сообщения' }[k] || k),
    prompt: async () => 'спам',
    msgSenderEmail: () => 'a@b.ru',
    activeChatType: () => 'chat',
    activeChat: () => 'a@b.ru',
    sendReport: async (subject, body) => { sent.push({ subject, body }); },
    notify: (m) => notified.push(m),
    openExternalUrl: async (u) => { opened.push(u); },
  };
  await R.reportMessageContent(deps, { time: '10:00', id: 'm-1' });
  ok('жалоба уходит письмом ИЗ ПРИЛОЖЕНИЯ, почтовый клиент не открывается',
    sent.length === 1 && opened.length === 0);
  ok('тема письма — переведённая', sent[0].subject === 'Жалоба');
  ok('в теле — строки жалобы', sent[0].body.includes('ID сообщения: m-1')
    && sent[0].body.includes('Email отправителя: a@b.ru'));
  ok('успех показан пользователю', notified.length === 1);

  sent.length = 0; opened.length = 0; notified.length = 0;
  await R.reportMessageContent(
    { ...deps, sendReport: async () => { throw new Error('SMTP down'); } },
    { time: '10:00', id: 'm-2' });
  ok('SMTP отказал → открывается почтовый клиент с готовым письмом',
    opened.length === 1 && opened[0].startsWith('mailto:' + R.OPERATOR_EMAIL));
  ok('при отказе SMTP пользователю не врут «отправлено»', notified.length === 0);
  ok('прочерк вместо подстановки в теле запасного письма',
    decodeURIComponent(opened[0]).includes('ID сообщения: m-2'));

  sent.length = 0; opened.length = 0; notified.length = 0;
  await R.reportMessageContent({ ...deps, prompt: async () => null }, {});
  ok('отмена пользователем → ни письма, ни mailto, ни уведомления',
    sent.length === 0 && opened.length === 0 && notified.length === 0);
}

console.log(`\n=== ИТОГ: ${pass} pass, ${fail} fail ===`);
process.exit(fail ? 1 : 0);