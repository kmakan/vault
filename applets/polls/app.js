// Эталонный апплет Vault. Правила, которые он соблюдает:
//  * никакой сети — только fetch к applet://<id>/__vault/send (мост);
//  * никаких команд Tauri — их у апплета нет вовсе;
//  * состояние хранит сам апплет и рассылает его в чат коротким JSON.
(function () {
  'use strict';

  const $ = (id) => document.getElementById(id);
  const ctx = window.vaultContext || {};
  $('ctx').textContent = 'приложение ' + (ctx.appletId || '?') + ' · чат ' + (ctx.chatId || '?');

  // Состояние опроса. Живёт в localStorage своего origin — другие апплеты его не видят.
  let state = load() || null;

  function load() {
    try { return JSON.parse(localStorage.getItem('poll') || 'null'); } catch (e) { return null; }
  }
  function save() {
    try { localStorage.setItem('poll', JSON.stringify(state)); } catch (e) {}
  }
  function publish() {
    save();
    // Мост: уходит в чат как сообщение, в сеть не уходит.
    if (window.vaultSend) {
      window.vaultSend({ type: 'poll.state', poll: state }).catch(() => {});
    }
  }

  function render() {
    $('question-block').hidden = !!state;
    $('vote-block').hidden = !state || state.closed;
    $('result-block').hidden = !state || !state.closed;
    if (!state) return;

    if (!state.closed) {
      $('vote-q').textContent = state.question;
      const ul = $('options');
      ul.textContent = '';
      state.options.forEach((o, i) => {
        const li = document.createElement('li');
        const b = document.createElement('button');
        b.textContent = o.text + (state.myVote === i ? ' ✓' : '');
        b.className = state.myVote === i ? 'chosen' : '';
        b.onclick = () => { state.myVote = i; publish(); render(); };
        li.appendChild(b);
        ul.appendChild(li);
      });
      $('progress').textContent = 'вариантов: ' + state.options.length + ' · голосов: ' + countVotes();
    } else {
      $('res-q').textContent = state.question;
      const ul = $('results');
      ul.textContent = '';
      const total = countVotes() || 1;
      state.options.forEach((o) => {
        const li = document.createElement('li');
        const bar = document.createElement('div');
        bar.className = 'bar';
        bar.style.width = Math.round(100 * (o.votes || 0) / total) + '%';
        li.textContent = o.text + ' — ' + (o.votes || 0);
        li.appendChild(bar);
        ul.appendChild(li);
      });
    }
  }

  function countVotes() {
    return state.options.reduce((s, o) => s + (o.votes || 0), 0);
  }

  $('start').onclick = () => {
    const q = $('q').value.trim();
    const opts = $('opts').value.split('\n').map(s => s.trim()).filter(Boolean);
    if (!q || opts.length < 2) {
      alert('Нужен вопрос и хотя бы два варианта');
      return;
    }
    state = { question: q, options: opts.map(t => ({ text: t, votes: 0 })), closed: false, myVote: null };
    publish();
    render();
  };

  $('again').onclick = () => {
    state = null;
    localStorage.removeItem('poll');
    render();
  };

  // Приём состояния из чата (другие участники).
  window.onVaultMessage = function (msg) {
    if (!msg || msg.type !== 'poll.state' || !msg.poll) return;
    // Простое слияние: побеждает состояние с большим числом голосов.
    if (!state || count(state) <= count(msg.poll)) {
      state = msg.poll;
      save();
      render();
    }
  };
  function count(s) { return (s.options || []).reduce((a, o) => a + (o.votes || 0), 0); }

  // Слив очереди, накопившейся до загрузки скрипта.
  (window.__vaultQueue || []).forEach(window.onVaultMessage);
  window.__vaultQueue = [];

  render();
})();
