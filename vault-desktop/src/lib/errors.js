// Тексты ошибок: логика отдаёт КОД, интерфейс переводит.
//
// Зачем так. Раньше фичи бросали готовые русские строки (`throw new Error('файл
// не выбран')`), и они попадали в интерфейс на любом языке — отсюда «кнопки
// китайские, ошибка русская». Текст — часть интерфейса, значит его место в
// файлах локализации, а логика должна быть от языка свободна.
//
// Соглашение: код ошибки — `область.причина` (`applet.no_file`). В локалях код
// превращается в ключ `err_<код с подчёркиваниями>`: `err_applet_no_file`.
// Неизвестный код показываем как есть — это баг, и его видно сразу.
//
// Модуль НЕ импортирует i18n: переводчик передаёт интерфейс. Иначе логику нельзя
// проверить без DOM и localStorage, и она зависит от слоя интерфейса.

/** Код → ключ локали. Один список: и для фич, и для тестов. */
export function errorKey(code) {
  return 'err_' + String(code).replace(/[.\-]/g, '_');
}

/**
 * Текст ошибки для интерфейса. `e` может быть строкой (код), Error с кодом в
 * `message` или обычной ошибкой (например, от Rust) — тогда отдаём её текст.
 * `t` можно передать явно (в Options API это `this.t`).
 */
export function isErrorCode(value) {
  return typeof value === 'string' && /^[a-z][a-z0-9]*(\.[a-z0-9_]+)+$/i.test(value);
}

export function errorText(e, t) {
  const raw = typeof e === 'string' ? e : (e && e.message) || '';
  if (!raw) return '';
  if (isErrorCode(raw) && typeof t === 'function') {
    const key = errorKey(raw);
    const text = t(key, (e && e.params) || undefined);
    if (text && text !== key) return text;
    // Перевода нет: код заметнее пустого экрана и виден на приёмке.
    return raw;
  }
  return raw;
}

/** Ошибка с кодом и данными подстановки: удобно бросать из фич. */
export function fail(code, params) {
  const err = new Error(code);
  err.code = code;
  if (params) err.params = params;
  return err;
}
