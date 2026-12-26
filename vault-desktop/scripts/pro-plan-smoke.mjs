// Node-смоук features/pro-plan.js — правила экрана платного тарифа Pro.
//
// ЧТО ЛОВИТСЯ. Экран покупки — самое «денежное» место приложения, и ошибки в
// нём двусторонние: можно показать «оплачено» без оплаты (пользователь
// платит и не получает Pro) или показать «Free» при оплаченном Pro (пользователь
// требует возврата). Правила проверяем в чистом виде: вид экрана по состоянию,
// срок, устройства, человеческие тексты ошибок и сам сценарий покупки.
//
// ПРО МОНОТОННОСТЬ. Счёт дней и сравнение сроков — в unix-СЕКУНДАХ (так их
// отдаёт сервер). Проверка с секундами ловит смешение единиц, из-за которого
// «7 дней грейса» превращались в 7000 дней, а срок в 2100 году считался
// вечным.
import { writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';
import { prepareModuleCopy } from './smoke-imports.mjs';

const ROOT = path.resolve(import.meta.dirname, '..');
const MOCKS = '/tmp/pro-plan-smoke-mocks';
mkdirSync(MOCKS, { recursive: true });

// pro-plan.js по умолчанию тянет relay/relayState/sessionStore — двойники на границе копии.
writeFileSync(MOCKS + '/relay-client-mock.mjs',
  'export const purchaseClaim = async () => {};\nexport const fetchTokenInfo = async () => null;\nexport const proState = async () => null;\n');
writeFileSync(MOCKS + '/relay-idle-mock.mjs',
  'export const relayState = { state: { proState: null }, setProState(v) { this.state.proState = v; } };\n');
writeFileSync(MOCKS + '/session-store-mock.mjs',
  'export const sessionStore = { getCurrentEmail: () => "me@x.ru" };\n');
prepareModuleCopy(
  ROOT + '/src/features/pro-plan.js',
  MOCKS + '/pro-plan.mjs',
  {
    '../relay-client.js': 'relay-client-mock.mjs',
    './relay-idle.js': 'relay-idle-mock.mjs',
    './session-store.js': 'session-store-mock.mjs',
  },
  MOCKS,
);
const P = await import(MOCKS + '/pro-plan.mjs');

let pass = 0, fail = 0;
function check(name, cond, extra) {
  if (cond) { pass++; console.log('  ✓ ' + name); }
  else { fail++; console.log('  ✗ ' + name + (extra !== undefined ? ' — ' + JSON.stringify(extra) : '')); }
}

// Подставка перевода. Два варианта:
//   t  — возвращает сам ключ: так проверяется, ЧТО за ключ выбран (текст
//        экрана должен брать именно 'pro_status_free', а не что-то другое);
//   tl — возвращает «локализованную» строку с подстановкой параметров: так
//        проверяется, что причина ошибки ДОШЛА до пользователя (в реальном
//        i18n.js подстановка идёт в значение локали, а не в ключ).
const t = (key, params) => {
  let s = key;
  for (const [k, v] of Object.entries(params || {})) s = s.replace('{' + k + '}', String(v));
  return s;
};
const LOCALES = {
  pro_buy_failed: 'Не удалось оформить покупку: {why}',
  pro_buy_ok: 'Pro активирован',
  pro_err_generic: 'Не удалось оформить покупку ({why})',
  pro_daily: 'действий релея сегодня {used}/{limit}',
};
const tl = (key, params) => {
  let s = LOCALES[key] || key;
  for (const [k, v] of Object.entries(params || {})) s = s.replace('{' + k + '}', String(v));
  return s;
};

const NOW = 1_800_000_000; // фиксированный момент (секунды)
const DAY = 86400;

// ── 1. Вид экрана по состоянию ──────────────────────────────────────────
console.log('1. proView');
{
  check('free: без состояния', P.proView(null, NOW).kind === P.PRO_KIND.FREE);
  check('free: план free', P.proView({ plan: 'free' }, NOW).kind === P.PRO_KIND.FREE);

  const active = P.proView({ plan: 'pro', paid_until: NOW + 30 * DAY }, NOW);
  check('active: оплаченный план в силе', active.kind === P.PRO_KIND.ACTIVE, active);
  check('active: дней осталось 30', active.daysLeft === 30, active);

  const trial = P.proView({ plan: 'trial', paid_until: NOW + 12 * DAY }, NOW);
  check('trial: пробный период', trial.kind === P.PRO_KIND.TRIAL, trial);
  check('trial: дней осталось 12', trial.daysLeft === 12, trial);

  const expired = P.proView({ plan: 'pro', paid_until: NOW - DAY }, NOW);
  check('expired: срок вышел — не active', expired.kind === P.PRO_KIND.EXPIRED, expired);
  check('expired: дней не осталось', expired.daysLeft === 0, expired);

  // Край: срок истёк ровно сейчас → уже не активен.
  const edge = P.proView({ plan: 'pro', paid_until: NOW }, NOW);
  check('edge: срок == сейчас → expired', edge.kind === P.PRO_KIND.EXPIRED, edge);

  // Остаток суток округляется вверх: «осталось 12 дней» должно означать
  // «меньше суток не значит ноль».
  const hour = P.proView({ plan: 'pro', paid_until: NOW + 3600 }, NOW);
  check('дробные сутки округляются вверх', hour.daysLeft === 1, hour);
}

// ── 2. Тексты экрана ────────────────────────────────────────────────────
console.log('2. тексты');
{
  const free = P.proView({ plan: 'free', daily_limit: 100 }, NOW);
  check('free: статус', P.proStatusText(free, t) === 'pro_status_free', P.proStatusText(free, t));
  check('free: кнопка «купить»', P.proActionLabel(free, t) === 'pro_action_buy');
  // У бесплатного тарифа деталей нет: «до <дата>» означала бы срок технического
  // токена, а читалась как «бесплатно до 2036».
  check('free: деталей нет (срок токена ≠ срок оплаченного тарифа)',
    P.proDetailsText(free, t, 'ru') === '', P.proDetailsText(free, t, 'ru'));
  check('free: даже со сроком деталей нет',
    P.proDetailsText(P.proView({ plan: 'free', paid_until: NOW + 30 * DAY }, NOW), t, 'ru') === '');

  const active = P.proView({ plan: 'pro', paid_until: NOW + 30 * DAY, devices: 2, max_devices: 3 }, NOW);
  check('active: статус', P.proStatusText(active, t) === 'pro_status_active', P.proStatusText(active, t));
  check('active: кнопка «продлить»', P.proActionLabel(active, t) === 'pro_action_extend');
  const details = P.proDetailsText(active, t, 'ru');
  check('active: в деталях есть срок', details.includes('pro_until'), details);
  check('active: в деталях есть устройства', details.includes('pro_devices'), details);
  // Без квоты от сервера строку не рисуем: «0/0» выглядело бы как нулевой лимит.
  check('active без квоты: строки pro_daily нет', !details.includes('pro_daily'), details);

  // Действующий тариф с серверной квотой: расход и предел доходят до текста.
  const activeQ = P.proView({ plan: 'pro', paid_until: NOW + 30 * DAY, daily_used: 12, daily_limit: 1000 }, NOW);
  const qDetails = P.proDetailsText(activeQ, t, 'ru');
  check('active с квотой: в деталях есть pro_daily', qDetails.includes('pro_daily'), qDetails);
  check('active с квотой: видны расход и предел',
    P.proDetailsText(activeQ, tl, 'ru').includes('12/1000'), P.proDetailsText(activeQ, tl, 'ru'));

  // У истёкшего тарифа релей уже работает по лимиту Free: остаток оплаченной
  // квоты показывать нельзя.
  const expiredQ = P.proView({ plan: 'pro', paid_until: NOW - DAY, daily_used: 5, daily_limit: 1000 }, NOW);
  check('expired: строки pro_daily нет',
    !P.proDetailsText(expiredQ, t, 'ru').includes('pro_daily'), P.proDetailsText(expiredQ, t, 'ru'));

  // Офлайн-грейс хранит последний известный счётчик без даты: подписывать его
  // «сегодня» нельзя.
  const offlineQ = P.proView({ plan: 'pro', paid_until: NOW + 30 * DAY, daily_used: 5, daily_limit: 1000, offline: true }, NOW);
  check('offline: строки pro_daily нет',
    !P.proDetailsText(offlineQ, t, 'ru').includes('pro_daily'), P.proDetailsText(offlineQ, t, 'ru'));

  const expired = P.proView({ plan: 'pro', paid_until: NOW - DAY }, NOW);
  check('expired: кнопка «продлить»', P.proActionLabel(expired, t) === 'pro_action_extend');
  check('expired: статус с предупреждением', P.proStatusText(expired, t) === 'pro_status_expired');

  const trial = P.proView({ plan: 'trial', paid_until: NOW + 12 * DAY }, NOW);
  check('trial: кнопка «купить»', P.proActionLabel(trial, t) === 'pro_action_buy');
  // Пробный период безлимитен: сервер отдаёт daily_limit = 0 — строки нет.
  check('trial безлимитный: строки pro_daily нет',
    !P.proDetailsText(trial, t, 'ru').includes('pro_daily'), P.proDetailsText(trial, t, 'ru'));

  // ТЕСТОВЫЙ токен (plan=trial в смысле «выдан тестировщику», 10 лет, без
  // лимита) обязан называться тестовым токеном, а не обратным отсчётом:
  // «осталось 3650 дн.» читалось бы как тариф, а «до 2036» — как обещание.
  const test = P.proView({ plan: 'trial', paid_until: NOW + 3650 * DAY, daily_limit: 0 }, NOW);
  check('тестовый без лимита: статус — words про отсутствие лимита',
    P.proStatusText(test, t) === 'pro_status_test', P.proStatusText(test, t));
  check('тестовый без лимита: срок токена не печатается',
    !P.proDetailsText(test, t, 'ru').includes('pro_until'), P.proDetailsText(test, t, 'ru'));
  // Если сервер когда-нибудь отдаст пробному периоду реальную квоту, экран
  // должен вернуться к отсчёту дней, а не врать про безлимит.
  const trialQuota = P.proView({ plan: 'trial', paid_until: NOW + 12 * DAY, daily_limit: 100 }, NOW);
  check('пробный период с квотой: статус — отсчёт дней',
    P.proStatusText(trialQuota, t) === 'pro_status_trial', P.proStatusText(trialQuota, t));
  check('пробный период с квотой: срок печатается',
    P.proDetailsText(trialQuota, t, 'ru').includes('pro_until'), P.proDetailsText(trialQuota, t, 'ru'));
  // Установочный токен (free) от тестового отличается словами и квотой —
  // три вида токена сервера (install/test/paid) обязаны сходиться с экраном.
  const install = P.proView({ plan: 'free', paid_until: NOW + 3650 * DAY, daily_limit: 100 }, NOW);
  check('установочный: статус — бесплатный тариф, не тестовый',
    P.proStatusText(install, t) === 'pro_status_free', P.proStatusText(install, t));
  check('установочный: деталей нет', P.proDetailsText(install, t, 'ru') === '');
}

// ── 3. Человеческие тексты ошибок ───────────────────────────────────────
console.log('3. ошибки');
{
  check('checkout_disabled → pro_err_disabled',
    P.proErrorText('checkout_disabled', t) === 'pro_err_disabled', P.proErrorText('checkout_disabled', t));
  check('device_limit → pro_err_devices',
    P.proErrorText('device_limit', t) === 'pro_err_devices', P.proErrorText('device_limit', t));
  check('неизвестная ошибка → общий текст с причиной',
    P.proErrorText('что-то странное', t) === 'pro_err_generic', P.proErrorText('что-то странное', t));
  check('в тексте есть исходная причина',
    P.proErrorText('что-то странное', tl).includes('что-то странное'),
    P.proErrorText('что-то странное', tl));
}

// ── 4. Сценарий покупки ─────────────────────────────────────────────────
console.log('4. buyPro');
{
  const calls = [];
  const toasts = [];
  const deps = (checkoutRes, verifyRes, months) => {
    const d = {
      checkout: async (plan, m) => { calls.push(['checkout', plan, m]); return checkoutRes; },
      verify: async (id) => { calls.push(['verify', id]); return verifyRes; },
      refresh: async () => { calls.push(['refresh']); },
      toast: (m) => toasts.push(m),
      tr: tl,
    };
    if (months !== undefined) d.months = months;
    return d;
  };

  // Успех: чекаут → верификация → обновление состояния → тост. Год по явным
  // 12 месяцам (выбор человека доходит до кассы как есть).
  let res = await P.buyPro(deps(
    { checkout_id: 'co_1' },
    { token: 'v2', plan: 'pro', paid_until: NOW + 365 * DAY },
    12,
  ));
  check('успех: ok=true', res.ok === true, res);
  check('успех: запрошен pro на выбранные 12 месяцев',
    calls[0][0] === 'checkout' && calls[0][1] === 'pro' && calls[0][2] === 12, calls);
  check('успех: верификация по checkout_id', calls[1][0] === 'verify' && calls[1][1] === 'co_1', calls);
  check('успех: состояние перечитано', calls.some((c) => c[0] === 'refresh'), calls);
  check('успех: тост об активации', toasts.length === 1 && toasts[0] === 'Pro активирован', toasts);

  // Дефолт периода — МЕСЯЦ (дешёвый вход), а не год. Убивает мутацию
  // «PRO_DEFAULT_MONTHS=12».
  calls.length = 0; toasts.length = 0;
  await P.buyPro(deps({ checkout_id: 'co_m' }, { token: 'v2', plan: 'pro', paid_until: NOW + 30 * DAY }));
  check('дефолт периода: месяц (calls[0].months === 1)', calls[0][2] === 1, calls);

  // Пожизненная покупка: срок 0 обязан дойти до кассы как 0. Если клиент
  // подменит его «месяцем по умолчанию», человек заплатит за 30 дней, а
  // увидит «навсегда» — это дороже любой ошибки в цене.
  calls.length = 0; toasts.length = 0;
  await P.buyPro({
    ...deps({ checkout_id: 'co_life' }, { token: 'v2', plan: 'pro', paid_until: NOW + 365 * DAY }),
    months: 0,
    checkout: async (plan, m) => { calls.push(['checkout', plan, m]); return { checkout_id: 'co_life' }; },
    verify: async () => ({ token: 'v2', plan: 'pro', paid_until: NOW + 365 * DAY }),
  });
  check('пожизненный срок доходит до кассы как 0', calls[0][2] === 0, calls);

  // ADR-011: тумблер «бот-профиль» доходит до кассы отдельным полем addon,
  // а без тумблера поле пустое — иначе человек платил бы за надстройку молча.
  calls.length = 0; toasts.length = 0;
  {
    const d = deps({ checkout_id: 'co_bot' }, { token: 'v2', plan: 'pro', paid_until: NOW + 30 * DAY }, 1);
    d.botProfile = true;
    d.checkout = async (plan, m, addon) => { calls.push(['checkout', plan, m, addon]); return { checkout_id: 'co_bot' }; };
    await P.buyPro(d);
    check('бот-профиль: addon доходит до кассы', calls[0] && calls[0][3] === 'bot_profile', calls);
  }
  calls.length = 0; toasts.length = 0;
  {
    // ADR-012: тумблер «платное размещение в каталоге» шлёт addon=featured.
    const d = deps({ checkout_id: 'co_feat' }, { token: 'v2', plan: 'pro', paid_until: NOW + 30 * DAY }, 1);
    d.featuredSlot = true;
    d.checkout = async (plan, m, addon) => { calls.push(['checkout', plan, m, addon]); return { checkout_id: 'co_feat' }; };
    await P.buyPro(d);
    check('featured-слот: addon=featured доходит до кассы', calls[0] && calls[0][3] === 'featured', calls);
  }
  calls.length = 0; toasts.length = 0;
  {
    const d = deps({ checkout_id: 'co_nobot' }, { token: 'v2', plan: 'pro', paid_until: NOW + 30 * DAY }, 1);
    d.checkout = async (plan, m, addon) => { calls.push(['checkout', plan, m, addon]); return { checkout_id: 'co_nobot' }; };
    await P.buyPro(d);
    check('без тумблера addon пустой', calls[0] && calls[0][3] === '', calls);
  }

  // Выбранный срок (6 мес) проходит сквозь buyPro к кассе без подмены.
  calls.length = 0; toasts.length = 0;
  await P.buyPro(deps({ checkout_id: 'co_6' }, { token: 'v2', plan: 'pro', paid_until: NOW + 180 * DAY }, 6));
  check('выбранный период 6 мес доходит до кассы', calls[0][2] === 6, calls);

  // Ошибка чекаута: верификация не вызывается, пользователь видит причину.
  calls.length = 0; toasts.length = 0;
  res = await P.buyPro(deps({ error: 'checkout_disabled' }, { token: 'v2' }));
  check('ошибка чекаута: ok=false', res.ok === false, res);
  check('ошибка чекаута: верификация не вызвана', !calls.some((c) => c[0] === 'verify'), calls);
  check('ошибка чекаута: тост с причиной',
    toasts.length === 1 && toasts[0].includes('pro_err_disabled'), toasts);
  check('ошибка чекаута: тост объясняет, что делать',
    toasts.length === 1 && toasts[0].startsWith('Не удалось оформить покупку'), toasts);

  // Ошибка верификации («оплата ещё не подтверждена»).
  calls.length = 0; toasts.length = 0;
  res = await P.buyPro(deps({ checkout_id: 'co_1' }, { error: 'not_paid_yet' }));
  check('ошибка верификации: ok=false', res.ok === false, res);
  check('ошибка верификации: тост с причиной',
    toasts.length === 1 && toasts[0].includes('pro_err_notpaid'), toasts);
  check('ошибка верификации: состояние НЕ перечитывается',
    !calls.some((c) => c[0] === 'refresh'), calls);
}

// ── 4b. buyPro: живой провайдер (страница оплаты + ожидание) ─────────────
console.log('4b. buyPro: живой провайдер');
{
  // YooKassa: payment_url — http(s). Клиент обязан ОТКРЫТЬ страницу и
  // опрашивать verify, пока сервер не подтвердит оплату. not_paid_yet — это
  // ожидание, а не провал.
  const calls = [];
  const toasts = [];
  let verifyCount = 0;
  const liveDeps = (verifyFn) => ({
    checkout: async () => { calls.push(['checkout']); return { checkout_id: 'co_live', provider: 'yookassa', payment_url: 'https://yoomoney.ru/checkout/pay/agw/i/co_live' }; },
    verify: async (id) => { calls.push(['verify', id]); verifyCount++; return verifyFn(verifyCount); },
    open: async (url) => { calls.push(['open', url]); },
    sleep: async () => { calls.push(['sleep']); },
    refresh: async () => { calls.push(['refresh']); },
    toast: (m) => toasts.push(m),
    tr: tl,
    maxVerify: 5, pollMs: 10,
  });

  // Оплата подтверждается со 2-го опроса (первый — ещё не заплатил).
  verifyCount = 0; calls.length = 0; toasts.length = 0;
  let res = await P.buyPro(liveDeps((n) => (n >= 2 ? { token: 'v2', plan: 'pro', paid_until: NOW + 365 * DAY } : { error: 'not_paid_yet' })));
  check('живой: страница оплаты открыта по payment_url',
    calls.some((c) => c[0] === 'open' && c[1].startsWith('https://yoomoney.ru/')), calls);
  check('живой: подсказка «завершите платёж» показана', toasts.includes('pro_pay_open'), toasts);
  check('живой: not_paid_yet не прервал ожидание (verify вызван >1 раза)', verifyCount >= 2, calls);
  check('живой: между опросами есть пауза (не шквал запросов к шлюзу)', calls.some((c) => c[0] === 'sleep'), calls);
  check('живой: успех после подтверждения', res.ok === true && res.plan === 'pro', res);
  check('живой: состояние перечитано после оплаты', calls.some((c) => c[0] === 'refresh'), calls);

  // Человек не оплатил за окно — ok=false, но НЕ «успех» и НЕ провал:
  // возвращаем pending с чекаутом, чтобы экран предложил «Проверить оплату».
  // refresh не вызван: подтверждения от сервера не было.
  verifyCount = 0; calls.length = 0; toasts.length = 0;
  res = await P.buyPro(liveDeps(() => ({ error: 'not_paid_yet' })));
  check('живой: неоплата за окно → ok=false', res.ok === false, res);
  check('живой: неоплата за окно → pending с тем же чекаутом',
    res.pending === true && res.checkoutId === 'co_live', res);
  check('живой: неоплата → тост «проверьте оплату», не «не удалось»',
    toasts[toasts.length - 1] === 'pro_pay_pending', toasts);
  check('живой: неоплата → состояние НЕ перечитывается', !calls.some((c) => c[0] === 'refresh'), calls);
  check('живой: опрос ограничен maxVerify', verifyCount === 5, verifyCount);

  // Реальная ошибка (не not_paid_yet) прерывает ожидание сразу, без поллинга.
  verifyCount = 0; calls.length = 0; toasts.length = 0;
  res = await P.buyPro(liveDeps(() => ({ error: 'payment rejected' })));
  check('живой: реальная ошибка прерывает ожидание за один шаг', verifyCount === 1 && res.ok === false, verifyCount);

  // Тестовый провайдер: payment_url — не http → страницу НЕ открываем, один verify.
  const tcalls = [];
  res = await P.buyPro({
    checkout: async () => { tcalls.push(['checkout']); return { checkout_id: 'co_test', provider: 'test', payment_url: 'vault-relay://pay/test/fp' }; },
    verify: async () => { tcalls.push(['verify']); return { token: 'v2', plan: 'pro', paid_until: NOW + 365 * DAY }; },
    open: async (url) => { tcalls.push(['open', url]); },
    sleep: async () => { tcalls.push(['sleep']); },
    refresh: async () => { tcalls.push(['refresh']); },
    toast: () => {}, tr: tl,
  });
  check('тестовый провайдер: браузер НЕ открывается (нет http-ссылки)', !tcalls.some((c) => c[0] === 'open'), tcalls);
  check('тестовый провайдер: один verify, успех', tcalls.filter((c) => c[0] === 'verify').length === 1 && res.ok === true, tcalls);
}

// ── 4c. checkPending: переспросить по УЖЕ созданному чекауту ────────────
// Кнопка «Проверить оплату» обязана спрашивать тот же чекаут: новый создаёт
// второй платёж, и человек может заплатить дважды.
console.log('4c. checkPending');
{
  const cpDeps = (verifyFn) => {
    const calls = [];
    const toasts = [];
    return {
      calls, toasts,
      deps: {
        checkoutId: 'co_pending',
        verify: async (id) => { calls.push(['verify', id]); return verifyFn(); },
        refresh: async () => { calls.push(['refresh']); },
        toast: (m) => toasts.push(m), tr: tl,
      },
    };
  };

  // Ещё не подтвердили — остаёмся в ожидании, состояние не перечитываем.
  {
    const { deps, calls, toasts } = cpDeps(() => ({ error: 'not_paid_yet' }));
    const res = await P.checkPending(deps);
    check('checkPending: не оплачено → pending', res.ok === false && res.pending === true, res);
    check('checkPending: спрашивает тот же чекаут', calls.some((c) => c[0] === 'verify' && c[1] === 'co_pending'), calls);
    check('checkPending: новый чекаут НЕ создаётся', !calls.some((c) => c[0] === 'checkout'), calls);
    check('checkPending: не оплачено → состояние НЕ перечитывается', !calls.some((c) => c[0] === 'refresh'), calls);
    check('checkPending: не оплачено → тост «проверьте оплату»', toasts[0] === 'pro_pay_pending', toasts);
  }

  // Оплату подтвердили — Pro выдан, состояние перечитано.
  {
    const { deps, calls, toasts } = cpDeps(() => ({ token: 'v2', plan: 'pro', paid_until: NOW + 30 * DAY }));
    const res = await P.checkPending(deps);
    check('checkPending: оплачено → ok', res.ok === true && res.plan === 'pro', res);
    check('checkPending: оплачено → состояние перечитано', calls.some((c) => c[0] === 'refresh'), calls);
    check('checkPending: оплачено → тост «Pro активирован»', toasts[0] === 'Pro активирован', toasts);
  }

  // Чекаут истёк (окно сервера 30 минут) — ожидание снимаем, ошибка честная.
  {
    const { deps, toasts } = cpDeps(() => ({ error: 'checkout_expired' }));
    const res = await P.checkPending(deps);
    check('checkPending: истёк → не pending, ошибка', res.ok === false && !res.pending && res.error === 'checkout_expired', res);
    check('checkPending: истёк → тост с причиной', toasts[0] && toasts[0].includes('checkout_expired'), toasts);
  }

  // Без чекаута спрашивать нечего — и это не ошибка сети.
  {
    const res = await P.checkPending({ checkoutId: '', verify: async () => ({}) });
    check('checkPending: пустой чекаут → no_checkout', res.ok === false && res.error === 'no_checkout', res);
  }
}

// ── 5. Бейдж Pro в шапке чата ───────────────────────────────────────────
console.log('5. isProActive');
{
  check('нет состояния — бейджа нет', P.isProActive(null, NOW) === false);
  check('free — бейджа нет', P.isProActive({ plan: 'free' }, NOW) === false);
  // Free с будущим сроком — реальный случай: бесплатный токен тоже имеет
  // срок действия, и его paid_until сервер отдаёт в /tokens/info. Бейдж Pro
  // на бесплатном тарифе показываться не должен.
  check('free с будущим сроком — бейджа нет',
    P.isProActive({ plan: 'free', paid_until: NOW + DAY }, NOW) === false);
  check('оплаченный Pro — бейдж есть',
    P.isProActive({ plan: 'pro', paid_until: NOW + DAY }, NOW) === true);
  check('истёкший Pro — бейджа нет',
    P.isProActive({ plan: 'pro', paid_until: NOW - DAY }, NOW) === false);
  check('пробный период — бейдж есть (тариф оплаченного уровня)',
    P.isProActive({ plan: 'trial', paid_until: NOW + DAY }, NOW) === true);
  // Без явного времени — текущее: срок 1970 года не должен считаться активным.
  check('срок 1970 года не активен', P.isProActive({ plan: 'pro', paid_until: 1 }) === false);
}

// ── 6. Загрузка состояния подписки ──────────────────────────────────────
console.log('6. loadProState');
{
  const mk = (local, info) => {
    const put = [];
    return {
      put,
      deps: {
        localState: async () => local,
        info: async () => info,
        setState: (v) => put.push(v),
      },
    };
  };

  // Сервер ответил — его данные побеждают локальный кэш.
  let t = mk({ plan: 'free', paid_until: 0 }, { plan: 'pro', paid_until: NOW + DAY, devices: 2 });
  let st = await P.loadProState(t.deps);
  check('ответ сервера побеждает локальный кэш', st.plan === 'pro', st);
  check('состояние положено владельцу', t.put.length === 1 && t.put[0].plan === 'pro', t.put);
  check('при ответе сервера offline = false', st.offline === false, st);

  // Сервер недоступен — держим локальное состояние (офлайн-грейс).
  t = mk({ plan: 'pro', paid_until: NOW + DAY, offline: true }, null);
  st = await P.loadProState(t.deps);
  check('при недоступном сервере остаётся локальное состояние', st.plan === 'pro', st);
  check('локальное состояние сохраняется как есть', st.offline === true, st);

  // Сервер сказал «подписка истекла»: клиент обязан отбросить локальный
  // кэш, который ещё утверждает «Pro активен». Порядок вызовов важен —
  // ответ сервера приходит ПЕРВЫМ и сбрасывает кэш, поэтому после него
  // локальное состояние уже «free».
  const order = [];
  const put = [];
  st = await P.loadProState({
    localState: async () => { order.push('local'); return { plan: 'free', paid_until: 0 }; },
    info: async () => { order.push('info'); return { expired: true, plan: 'free' }; },
    setState: (v) => put.push(v),
  });
  check('сервер опрашивается первым', order[0] === 'info', order);
  check('истёкшая подписка сбрасывает локальный кэш', st.plan === 'free', st);

  // Ни локального состояния, ни сервера — пусто, но без падения.
  t = mk(null, null);
  st = await P.loadProState(t.deps);
  check('пустое состояние не ломает экран', st === null || st === undefined, st);
}

// ── 7. Канал поставки: сборка без покупок ───────────────────────────────
console.log('7. purchasesAllowed');
{
  // Play не платит разработчику с расчётного счёта в РФ и не терпит покупку
  // цифрового товара мимо своего биллинга, поэтому в play-сборке покупки нет.
  check('флаг VITE_NO_PURCHASES=1 закрывает покупку',
    P.purchasesAllowed({ VITE_NO_PURCHASES: '1' }) === false);
  check('без флага покупка открыта', P.purchasesAllowed({}) === true);
  check('пустое окружение — покупка открыта (дефолт не должен молча калечить релиз)',
    P.purchasesAllowed(undefined) === true);
  // «0» и пробелы — не «закрыто»: иначе опечатка в конфиге сборки убрала бы
  // монетизацию из сторовой сборки, а гейт бы об этом промолчал.
  check('VITE_NO_PURCHASES=0 — покупка открыта',
    P.purchasesAllowed({ VITE_NO_PURCHASES: '0' }) === true);
  check('VITE_NO_PURCHASES с пробелами вокруг 1 — покупка закрыта',
    P.purchasesAllowed({ VITE_NO_PURCHASES: ' 1 ' }) === false);

  // Страж — не только экран: вызов, пришедший не с кнопки, тоже обязан
  // отказать и НЕ создать платёжную сессию (реальный чекаут = деньги).
  const calls = [];
  const res = await P.buyPro({
    env: { VITE_NO_PURCHASES: '1' },
    checkout: async () => { calls.push('checkout'); return { checkout_id: 'co_x' }; },
    verify: async () => { calls.push('verify'); return { token: 'v2' }; },
    refresh: async () => { calls.push('refresh'); },
    toast: () => {},
    tr: tl,
  });
  check('сборка без покупок: ok=false', res.ok === false, res);
  check('сборка без покупок: причина — покупки отключены',
    res.error === 'purchases_disabled', res);
  check('сборка без покупок: ошибка имеет человеческий текст',
    P.proErrorText(res.error, t) === 'pro_err_disabled', P.proErrorText(res.error, t));
  check('сборка без покупок: платёжная сессия НЕ создана', calls.length === 0, calls);
}

console.log('8. веб-канал: получка и подсказка кода');
{
  const order = [];
  const st = await P.loadProState({
    claim: async () => { order.push('claim'); },
    info: async () => { order.push('info'); return { plan: 'pro', paid_until: 4102444800 }; },
    localState: async () => { order.push('local'); return { plan: 'free' }; },
    setState: () => {},
  });
  check('claim выполняется раньше серверного info',
    order[0] === 'claim' && order[1] === 'info', order);
  check('после получки состояние — с сервера (оплаченный Pro виден сразу)',
    st && st.plan === 'pro', st);
  let st2 = null;
  let threw2 = null;
  try {
    st2 = await P.loadProState({
      claim: async () => { throw new Error('boom'); },
      info: async () => ({ plan: 'trial' }),
      localState: async () => null,
      setState: () => {},
    });
  } catch (e) { threw2 = e; }
  check('отказ получки не прерывает загрузку состояния',
    !threw2 && st2 && st2.plan === 'trial', threw2 || st2);
  const st3 = await P.loadProState({
    info: async () => ({ plan: 'free' }),
    localState: async () => null,
    setState: () => {},
  });
  check('загрузка без claim-примитива работает (старые вызывающие)',
    st3 && st3.plan === 'free', st3);
  // Подсказка кода — по каналу: Play (внешняя оплата запрещена политикой)
  // не должен показывать ни кода, ни адреса сайта.
  check('Play-сборка (покупок нет, WEB_PAY не задан): подсказки нет',
    P.webPayHintEnabled({ VITE_NO_PURCHASES: '1' }) === false);
  check('RuStore (покупок нет, WEB_PAY=1): подсказка есть',
    P.webPayHintEnabled({ VITE_NO_PURCHASES: '1', VITE_WEB_PAY: '1' }) === true);
  check('прямой канал (покупки есть): подсказка не нужна — есть кнопка',
    P.webPayHintEnabled({ VITE_NO_PURCHASES: '0', VITE_WEB_PAY: '1' }) === false);
  check('WEB_PAY=0 — подсказки нет (опечатка в конфиге не включает блок)',
    P.webPayHintEnabled({ VITE_NO_PURCHASES: '1', VITE_WEB_PAY: '0' }) === false);
}

console.log('');
console.log('ИТОГО: ' + pass + ' pass, ' + fail + ' fail');
process.exit(fail ? 1 : 0);
