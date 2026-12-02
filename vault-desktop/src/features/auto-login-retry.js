// Авто-вход после обновления/перезапуска: повтор при ПЕРЕХОДНОМ отказе.
//
// ЗАЧЕМ. Сразу после установки обновления система заново поднимает процесс,
// пока сеть ещё пересобирается (радио/вифи после смены пакета, VPN, первый
// DNS-запрос). Одна неудачная попытка IMAP в этот момент показывала человеку
// ФОРМУ ВХОДА — хотя сохранённый пароль цел и вход вернулся бы сам через
// секунду. Это и есть «обновление, которое не встаёт бесшовно».
//
// ЧТО РЕШАЕМ. Какой отказ повторяем, а какой — окончательный. Это решение по
// причине, а не по тексту ошибки: причину даёт ядро (`vault::login_failure`,
// мутация `rust-login-failure`) и `features/restore-failure.js`.
//
//   · network / unknown / none — ПЕРЕХОДНЫЕ: сеть ещё не готова, провайдер
//     ответил таймаутом, классификатор не распознал строку. Повторяем с
//     паузой; сохранённые креды при этом НЕ трогаются вообще (их удаляет
//     только человек: `logout`/удаление ящика).
//   · auth — ОКОНЧАТЕЛЬНЫЙ: пароль приложения отозван, IMAP выключен,
//     провайдер отказал по учётным данным. Повтор ничего не изменит, а лишние
//     попытки входа у Яндекс ID — прямой путь к блокировке (`throttled`).
//   · throttled — ОКОНЧАТЕЛЬНЫЙ: «слишком много попыток» — повтор как раз
//     усугубляет.
//   · recovery-pending — НЕ вход вообще: идёт незавершённое восстановление,
//     автоматический вход запрещён (см. fix/recovery-resilience).
//
// МОДУЛЬ ЧИСТЫЙ: ни api, ни Vue, ни таймеров — attempt(), reasonOf() и sleep()
// приходят аргументами, поэтому поведение измеряется без сети и без устройства.
//
// Паузы: первая короткая (сеть обычно успевает за 1–2 с), вторая длиннее.
// Три попытки всего — не «бесконечный ретрай»: после них человек видит форму
// с причиной и кнопкой, а не пустой экран.

export const RETRY_DELAYS_MS = [1500, 5000];

// Причина отказа → повторяем ли. Неизвестное/пустое — повторяем: «не знаю»
// безопаснее показать как «попробуем ещё раз», чем выбросить человека на форму
// входа при живых кредах.
const FINAL_REASONS = new Set(['auth', 'throttled', 'recovery-pending']);

export function isRetryableReason(reason) {
  if (reason === null || reason === undefined || reason === '') return true;
  return !FINAL_REASONS.has(String(reason));
}

// Одна попытка + до RETRY_DELAYS_MS.length повторов по переходным причинам.
// Возвращает { ok, attempts, reason }: attempts — сколько попыток реально
// сделано (для лога), reason — последняя причина отказа.
export async function restoreWithRetry({ attempt, reasonOf = () => null, sleep, delays = RETRY_DELAYS_MS }) {
  let attempts = 0;
  let ok = false;
  let reason = null;
  for (let i = 0; i <= delays.length; i++) {
    attempts++;
    ok = !!(await attempt());
    if (ok) return { ok: true, attempts, reason: null };
    reason = typeof reasonOf === 'function' ? reasonOf() : null;
    if (!isRetryableReason(reason)) return { ok: false, attempts, reason };
    if (i === delays.length) break;
    if (typeof sleep === 'function') await sleep(delays[i]);
  }
  return { ok: false, attempts, reason };
}
