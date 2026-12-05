// Проверка песочницы. Код ВЫНЕСЕН из HTML специально: наш CSP
// (`script-src 'self'`) запрещает инлайновые скрипты, и это правильно:
// апплет не должен исполнять код, вклеенный в разметку.
(function () {
    'use strict';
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
      const it = item('Внешняя сеть заблокирована');
      try {
        await fetch('https://example.com/', { mode: 'no-cors' });
        it.bad('запрос прошёл — CSP не применилась!');
      } catch (e) {
        it.ok('запрос отклонён: ' + (e && e.message ? e.message : 'ошибка'));
      }
    }

    // 2. Команд приложения нет: у апплета не должно быть моста Tauri.
    async function checkNoTauri() {
      const it = item('Команды Vault недоступны');
      const internals = window.__TAURI_INTERNALS__ || window.__TAURI__ || null;
      if (!internals) {
        it.ok('window.__TAURI__ отсутствует');
        return;
      }
      try {
        await internals.invoke('applets_list');
        it.bad('invoke сработал — песочница пробита!');
      } catch (e) {
        it.ok('мост есть, но invoke отклонён: ' + (e && e.message ? e.message : 'ошибка'));
      }
    }

    // 3. Мост в чат работает.
    async function checkBridge() {
      const it = item('Мост в чат работает');
      if (typeof window.vaultSend !== 'function') {
        it.bad('window.vaultSend не определён');
        return;
      }
      try {
        const r = await window.vaultSend({ type: 'probe', at: Date.now() });
        if (r && (r.status === 204 || r.ok)) it.ok('сообщение принято (HTTP ' + r.status + ')');
        else it.bad('ответ неожиданный: HTTP ' + (r && r.status));
      } catch (e) {
        it.bad('мост недоступен: ' + (e && e.message ? e.message : 'ошибка'));
      }
    }

    // 4. Состояние своего origin доступно (localStorage изолирован по origin).
    function checkStorage() {
      const it = item('Своё хранилище доступно');
      try {
        localStorage.setItem('probe', '1');
        const v = localStorage.getItem('probe');
        localStorage.removeItem('probe');
        if (v === '1') it.ok('localStorage работает в origin ' + location.origin);
        else it.bad('значение не сохранилось');
      } catch (e) {
        it.bad('localStorage недоступен: ' + (e && e.message ? e.message : 'ошибка'));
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
  
