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
  // Ядро (Rust) отдаёт `код|деталь`: код переводится, деталь нужна разработчику
  // в консоли — пользователю она ничего не объясняет и на русском выглядела бы
  // как обрывок чужой фразы.
  const bar = raw.indexOf('|');
  const code = bar >= 0 ? raw.slice(0, bar) : raw;
  if (bar >= 0) {
    const detail = raw.slice(bar + 1);
    if (typeof console !== 'undefined' && console.warn) console.warn(`[core] ${code}: ${detail}`);
  }
  if (isErrorCode(code) && typeof t === 'function') {
    const key = errorKey(code);
    const params = (e && e.params) || {};
    // Деталь вида `count=7` подставляется в текст, если ключ этого ждёт.
    for (const pair of (bar >= 0 ? raw.slice(bar + 1).split(' ') : [])) {
      const [k, v] = pair.split('=');
      if (k && v && !(k in params)) params[k] = v;
    }
    const text = t(key, params);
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
