// Проверка песочницы. Код ВЫНЕСЕН из HTML специально: наш CSP
// (`script-src 'self'`) запрещает инлайновые скрипты, и это правильно:
// апплет не должен исполнять код, вклеенный в разметку.
//
// Язык. Платформа текст апплета не переводит — она сообщает язык интерфейса в
// window.vaultContext.locale, и апплет выбирает свою локализацию сам. Так и
// должен поступать любой автор: иначе в английском приложении открывается
// русское окно, и человек видит смесь языков.
(function () {
  'use strict';
  const TEXT = {
    ru: {
      title: 'Проверка песочницы',
      hint: 'Этот апплет сам проверяет, что песочница Vault держит: нет сети, нет команд приложения, мост работает.',
      run: 'Прогнать заново',
      net: 'Внешняя сеть заблокирована',
      netOk: 'запрос отклонён: ',
      netBad: 'запрос прошёл — CSP не применилась!',
      tauri: 'Команды Vault недоступны',
      tauriOk: 'window.__TAURI__ отсутствует',
      tauriShaded: 'мост есть, но invoke отклонён: ',
      tauriBad: 'invoke сработал — песочница пробита!',
      bridge: 'Мост в чат работает',
      bridgeNo: 'window.vaultSend не определён',
      bridgeOk: 'сообщение принято (HTTP ',
      bridgeOdd: 'ответ неожиданный: HTTP ',
      bridgeBad: 'мост недоступен: ',
      storage: 'Своё хранилище доступно',
      storageOk: 'localStorage работает в origin ',
      storageBad: 'значение не сохранилось',
      storageNo: 'localStorage недоступен: ',
      err: 'ошибка',
    },
    en: {
      title: 'Sandbox check',
      hint: 'This applet checks for itself that the Vault sandbox holds: no network, no app commands, the chat bridge works.',
      run: 'Run again',
      net: 'External network is blocked',
      netOk: 'request rejected: ',
      netBad: 'the request went through — CSP is not applied!',
      tauri: 'Vault commands are unavailable',
      tauriOk: 'window.__TAURI__ is absent',
      tauriShaded: 'bridge exists but invoke was rejected: ',
      tauriBad: 'invoke worked — the sandbox is broken!',
      bridge: 'Chat bridge works',
      bridgeNo: 'window.vaultSend is not defined',
      bridgeOk: 'message accepted (HTTP ',
      bridgeOdd: 'unexpected response: HTTP ',
      bridgeBad: 'bridge unavailable: ',
      storage: 'Own storage is available',
      storageOk: 'localStorage works in origin ',
      storageBad: 'the value was not stored',
      storageNo: 'localStorage is unavailable: ',
      err: 'error',
    },
    zh: {
      title: '沙盒自检',
      hint: '这个小程序会自行检查 Vault 沙盒是否生效：没有网络、没有应用命令、聊天桥可用。',
      run: '重新运行',
      net: '外部网络已被阻止',
      netOk: '请求被拒绝：',
      netBad: '请求通过了——CSP 未生效！',
      tauri: 'Vault 命令不可用',
      tauriOk: 'window.__TAURI__ 不存在',
      tauriShaded: '桥存在，但 invoke 被拒绝：',
      tauriBad: 'invoke 成功了——沙盒被突破！',
      bridge: '聊天桥可用',
      bridgeNo: 'window.vaultSend 未定义',
      bridgeOk: '消息已接受（HTTP ',
      bridgeOdd: '响应异常：HTTP ',
      bridgeBad: '桥不可用：',
      storage: '自己的存储可用',
      storageOk: 'localStorage 在以下源可用：',
      storageBad: '值未保存',
      storageNo: 'localStorage 不可用：',
      err: '错误',
    },
  };

  function pickLocale() {
    const fromHost = (window.vaultContext && window.vaultContext.locale) || '';
    if (TEXT[fromHost]) return fromHost;
    const nav = (navigator.language || '').slice(0, 2).toLowerCase();
    if (TEXT[nav]) return nav;
    return 'en';
  }

  const locale = pickLocale();
  const S = TEXT[locale];
  document.documentElement.lang = locale;
  document.title = S.title;
  document.getElementById('title').textContent = S.title;
  document.getElementById('hint').textContent = S.hint;
  document.getElementById('run').textContent = S.run;

  const list = document.getElementById('checks');
  const ctxList = document.getElementById('ctx');

  function item(name) {
    const li = document.createElement('li');
    li.className = 'wait';
    li.innerHTML = '<div class="row"><span class="mark">…</span><span class="name"></span></div><div class="detail"></div>';
    li.querySelector('.name').textContent = name;
    list.appendChild(li);
    return {
      ok(text) { li.className = 'ok'; li.querySelector('.mark').textContent = '✓'; li.querySelector('.detail').textContent = text || ''; },
      bad(text) { li.className = 'bad'; li.querySelector('.mark').textContent = '✗'; li.querySelector('.detail').textContent = text || ''; },
    };
  }

  // 1. Сети нет: внешний fetch обязан быть заблокирован CSP.
  async function checkNetwork() {
    const it = item(S.net);
    try {
      await fetch('https://example.com/', { mode: 'no-cors' });
      it.bad(S.netBad);
    } catch (e) {
      it.ok(S.netOk + (e && e.message ? e.message : S.err));
    }
  }

  // 2. Команд приложения нет: у апплета не должно быть моста Tauri.
  async function checkNoTauri() {
    const it = item(S.tauri);
    const internals = window.__TAURI_INTERNALS__ || window.__TAURI__ || null;
    if (!internals) {
      it.ok(S.tauriOk);
      return;
    }
    try {
      await internals.invoke('applets_list');
      it.bad(S.tauriBad);
    } catch (e) {
      it.ok(S.tauriShaded + (e && e.message ? e.message : S.err));
    }
  }

  // 3. Мост в чат работает.
  async function checkBridge() {
    const it = item(S.bridge);
    if (typeof window.vaultSend !== 'function') {
      it.bad(S.bridgeNo);
      return;
    }
    try {
      const r = await window.vaultSend({ type: 'probe', at: Date.now() });
      if (r && (r.status === 204 || r.ok)) it.ok(S.bridgeOk + r.status + ')');
      else it.bad(S.bridgeOdd + (r && r.status) + ')');
    } catch (e) {
      it.bad(S.bridgeBad + (e && e.message ? e.message : S.err));
    }
  }

  // 4. Состояние своего origin доступно (localStorage изолирован по origin).
  function checkStorage() {
    const it = item(S.storage);
    try {
      localStorage.setItem('probe', '1');
      const v = localStorage.getItem('probe');
      localStorage.removeItem('probe');
      if (v === '1') it.ok(S.storageOk + location.origin);
      else it.bad(S.storageBad);
    } catch (e) {
      it.bad(S.storageNo + (e && e.message ? e.message : S.err));
    }
  }

  function showCtx() {
    ctxList.textContent = '';
    const c = window.vaultContext || {};
    Object.keys(c).forEach((k) => {
      const li = document.createElement('li');
      li.innerHTML = '<span class="detail"></span>';
      li.querySelector('.detail').textContent = k + ': ' + JSON.stringify(c[k]);
      ctxList.appendChild(li);
    });
  }

  async function runAll() {
    list.textContent = '';
    await Promise.all([checkNetwork(), checkNoTauri(), checkBridge()]);
    checkStorage();
    showCtx();
  }

  document.getElementById('run').onclick = runAll;
  runAll();
})();
