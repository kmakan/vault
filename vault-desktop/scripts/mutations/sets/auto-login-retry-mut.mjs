// Набор мутаций: auto-login-retry-mut
// Цель: убедиться, что смоук auto-login-retry-smoke.mjs ЛОВИТ эти поломки.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).
//
// Ломается НЕ текст, а решение «повторять или нет»: границы повторов, паузы и
// список окончательных причин. Именно эти поломки тихие: приложение работает,
// но человек после обновления снова видит форму входа.

export default {
  id: 'auto-login-retry-mut',
  file: 'src/features/auto-login-retry.js',
  smoke: 'auto-login-retry-smoke.mjs',
  mutations: [
    { name: 'auth стал повторяемым (лишние попытки входа при отозванном пароле)',
      pattern: "const FINAL_REASONS = new Set(['auth', 'throttled', 'recovery-pending']);",
      replacement: "const FINAL_REASONS = new Set(['throttled', 'recovery-pending']);" },
    { name: 'throttled стал повторяемым (повтор усугубляет блокировку)',
      pattern: "const FINAL_REASONS = new Set(['auth', 'throttled', 'recovery-pending']);",
      replacement: "const FINAL_REASONS = new Set(['auth', 'recovery-pending']);" },
    { name: 'незавершённое восстановление стало повторяемым входом',
      pattern: "const FINAL_REASONS = new Set(['auth', 'throttled', 'recovery-pending']);",
      replacement: "const FINAL_REASONS = new Set(['auth', 'throttled']);" },
    { name: 'пустая причина считается окончательной (неизвестный отказ → форма входа)',
      pattern: "  if (reason === null || reason === undefined || reason === '') return true;",
      replacement: "  if (reason === null || reason === undefined || reason === '') return false;" },
    { name: 'повторов нет вовсе (сеть не успевает подняться)',
      pattern: "export const RETRY_DELAYS_MS = [1500, 5000];",
      replacement: "export const RETRY_DELAYS_MS = [];" },
    { name: 'пауза перед повтором не выдерживается (шторм попыток входа)',
      pattern: "    if (typeof sleep === 'function') await sleep(delays[i]);",
      replacement: "    if (false) await sleep(delays[i]);" },
    { name: 'повтор прекращается по любой причине (сеть не повторяется)',
      pattern: "    if (!isRetryableReason(reason)) return { ok: false, attempts, reason };",
      replacement: "    if (true) return { ok: false, attempts, reason };" },
    { name: 'отказ выдаётся за успех (форма входа не показывается, чатов нет)',
      pattern: "    ok = !!(await attempt());",
      replacement: "    ok = true;" },
    { name: 'лишний обрыв после второй попытки (третья не делается)',
      pattern: "    if (i === delays.length) break;",
      replacement: "    if (i >= 1) break;" },
    { name: 'причина последнего отказа теряется (лог и форма без объяснения)',
      pattern: "  return { ok: false, attempts, reason };\n}",
      replacement: "  return { ok: false, attempts, reason: null };\n}" },
  ],
};
