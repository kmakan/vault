// Эталонный апплет Vault. Правила, которые он соблюдает:
//  * никакой сети — только fetch к applet://<id>/__vault/send (мост);
//  * никаких команд Tauri — их у апплета нет вовсе;
//  * состояние хранит сам апплет и рассылает его в чат коротким JSON.
(function () {
  'use strict';

  const $ = (id) => document.getElementById(id);

  // Язык приходит из контекста Vault (`vaultContext.locale`), а не из
  // navigator: интерфейс приложения и апплет должны говорить на одном языке.
  const TEXT = {
    ru: {
      title: 'Голосовалка',
      appletLine: 'приложение {id} · чат {chat}',
      question: 'Вопрос',
      questionPh: 'Например: где обедаем?',
      options: 'Варианты (по одному в строке)',
      optionsPh: 'Пицца\nСуши\nШаурма',
      start: 'Начать опрос',
      again: 'Новый опрос',
      needBoth: 'Нужен вопрос и хотя бы два варианта',
      progress: 'вариантов: {n} · голосов: {v}',
    },
    en: {
      title: 'Poll',
      appletLine: 'applet {id} · chat {chat}',
      question: 'Question',
      questionPh: 'For example: where do we have lunch?',
      options: 'Options (one per line)',
      optionsPh: 'Pizza\nSushi\nShawarma',
      start: 'Start poll',
      again: 'New poll',
      needBoth: 'A question and at least two options are required',
      progress: 'options: {n} · votes: {v}',
    },
    zh: {
      title: '投票',
      appletLine: '小程序 {id} · 聊天 {chat}',
      question: '问题',
      questionPh: '例如：去哪里吃午饭？',
      options: '选项（每行一个）',
      optionsPh: '披萨\n寿司\n烤肉卷',
      start: '开始投票',
      again: '新的投票',
      needBoth: '需要问题以及至少两个选项',
      progress: '选项：{n} · 票数：{v}',
    },
  };

  const ctx = window.vaultContext || {};
  const locale = TEXT[ctx.locale] ? ctx.locale : (TEXT[(navigator.language || '').slice(0, 2)] ? (navigator.language || '').slice(0, 2) : 'en');
  const S = TEXT[locale];
  const fill = (s, p) => String(s).replace(/\{(\w+)\}/g, (_, k) => (p && k in p ? String(p[k]) : ''));
  document.documentElement.lang = locale;
  document.title = S.title;
  $('title').textContent = S.title;
  $('q-label').textContent = S.question;
  $('q').placeholder = S.questionPh;
  $('opts-label').textContent = S.options;
  $('opts').placeholder = S.optionsPh;
  $('start').textContent = S.start;
  $('again').textContent = S.again;
  $('ctx').textContent = fill(S.appletLine, { id: ctx.appletId || '?', chat: ctx.chatId || '?' });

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
      $('progress').textContent = fill(S.progress, { n: state.options.length, v: countVotes() });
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
      alert(S.needBoth);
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
