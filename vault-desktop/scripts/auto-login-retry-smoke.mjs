// Авто-вход после обновления: повтор только по ПЕРЕХОДНЫМ причинам.
//
// Человек после установки обновления не должен видеть форму входа, если пароль
// цел. Меряется ровно это: сколько попыток делается и при каких причинах
// повтор прекращается (auth/throttled/recovery-pending — сразу, без повтора).
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const R = await import(path.join(ROOT, 'src', 'features', 'auto-login-retry.js'));

let pass = 0, fail = 0;
const ok = (name, cond) => { if (cond) { pass++; console.log('  ✓', name); } else { fail++; console.log('  ✗ ПРОВАЛ:', name); } };

console.log('\nАвто-вход после обновления · повтор при переходном отказе');

// ── Классификация причин ───────────────────────────────────────────────
ok('network повторяем', R.isRetryableReason('network') === true);
ok('unknown повторяем', R.isRetryableReason('unknown') === true);
ok('пустая причина повторяема (не «не знаю» → на форму входа)', R.isRetryableReason(null) === true && R.isRetryableReason('') === true);
ok('auth не повторяем (пароль отозван — повтор бесполезен)', R.isRetryableReason('auth') === false);
ok('throttled не повторяем (повтор усугубляет блокировку)', R.isRetryableReason('throttled') === false);
ok('recovery-pending не повторяем (идёт восстановление)', R.isRetryableReason('recovery-pending') === false);

// ── Успех с первой попытки ─────────────────────────────────────────────
{
  let calls = 0, slept = [];
  const r = await R.restoreWithRetry({
    attempt: async () => { calls++; return true; },
    reasonOf: () => null,
    sleep: async (ms) => { slept.push(ms); },
  });
  ok('успех с первой попытки: одна попытка, без пауз', r.ok === true && r.attempts === 1 && calls === 1 && slept.length === 0);
}

// ── Переходный отказ → повтор → успех ──────────────────────────────────
{
  let calls = 0, slept = [], reason = 'network';
  const r = await R.restoreWithRetry({
    attempt: async () => { calls++; return calls >= 2; },
    reasonOf: () => reason,
    sleep: async (ms) => { slept.push(ms); },
  });
  ok('network → вторая попытка успешна', r.ok === true && r.attempts === 2);
  ok('пауза перед повтором — первая из RETRY_DELAYS_MS', slept.length === 1 && slept[0] === R.RETRY_DELAYS_MS[0]);
}

// ── Окончательный отказ: НЕ повторяем ──────────────────────────────────
for (const reason of ['auth', 'throttled', 'recovery-pending']) {
  let calls = 0, slept = 0;
  const r = await R.restoreWithRetry({
    attempt: async () => { calls++; return false; },
    reasonOf: () => reason,
    sleep: async () => { slept++; },
  });
  ok(`${reason}: ровно одна попытка, без пауз`, r.ok === false && r.attempts === 1 && calls === 1 && slept === 0 && r.reason === reason);
}

// ── Исчерпание повторов ────────────────────────────────────────────────
{
  let calls = 0, slept = [];
  const r = await R.restoreWithRetry({
    attempt: async () => { calls++; return false; },
    reasonOf: () => 'network',
    sleep: async (ms) => { slept.push(ms); },
  });
  ok('network навсегда: попыток = 1 + длина пауз', r.attempts === R.RETRY_DELAYS_MS.length + 1 && calls === r.attempts);
  ok('использованы ВСЕ паузы по порядку', slept.length === R.RETRY_DELAYS_MS.length && slept.every((v, i) => v === R.RETRY_DELAYS_MS[i]));
  ok('итог — отказ с последней причиной', r.ok === false && r.reason === 'network');
}

// ── Причина меняется между попытками ───────────────────────────────────
{
  // Первый отказ — сеть (повторяем), второй — auth (стоп): повтор не должен
  // продолжаться по «старой» причине.
  const seq = ['network', 'auth'];
  let calls = 0;
  const r = await R.restoreWithRetry({
    attempt: async () => { calls++; return false; },
    reasonOf: () => seq[Math.min(calls - 1, seq.length - 1)],
    sleep: async () => {},
  });
  ok('смена причины на окончательную прекращает повторы', r.attempts === 2 && r.reason === 'auth');
}

// ── Без sleep() модуль не падает (вызывающий не обязан его давать) ─────
{
  const r = await R.restoreWithRetry({ attempt: async () => false, reasonOf: () => 'network' });
  ok('без sleep(): то же число попыток, без исключения', r.ok === false && r.attempts === R.RETRY_DELAYS_MS.length + 1);
}

console.log(`\nИТОГО: ${pass} прошло, ${fail} провалилось`);
process.exit(fail === 0 ? 0 : 1);
