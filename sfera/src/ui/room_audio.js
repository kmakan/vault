// Адаптер аудио-моста голосовой комнаты (ТОЛЬКО транспорт, без логики).
// Решения «пускать ли и какой транспорт» принимает Rust (api.roomPlanJoin),
// управляющие кадры разбирает Rust (api.roomSignal), медиа-кадры идут
// непрозрачными байтами (шифр — ключом комнаты, релей их не видит).
// URL релея и токен передаёт вызывающий код (у Sfera нет своей сети).
export function createRoomAudio({ api, wsUrl, token, roomId, cap = 4, paid = false }) {
  let ws = null;
  const listeners = new Set();

  function connect() {
    const qs = new URLSearchParams({
      room: roomId,
      cap: String(cap),
      paid: paid ? '1' : '0',
      token: String(token ?? ''),
    });
    ws = new WebSocket(`${wsUrl}?${qs.toString()}`);
    ws.binaryType = 'arraybuffer';
    return new Promise((resolve, reject) => {
      ws.onopen = () => resolve(true);
      ws.onerror = (e) => reject(e);
      ws.onmessage = async (ev) => {
        if (typeof ev.data === 'string') {
          const sig = await api.roomSignal(ev.data);
          if (sig) {
            for (const fn of listeners) fn(sig);
          }
          return;
        }
        for (const fn of listeners) fn({ t: 'audio', data: ev.data });
      };
      ws.onclose = () => {
        for (const fn of listeners) fn({ t: 'closed' });
      };
    });
  }

  function send(bytes) {
    if (ws && ws.readyState === 1) ws.send(bytes);
  }

  function close() {
    if (ws) ws.close();
    ws = null;
  }

  function on(fn) {
    listeners.add(fn);
    return () => listeners.delete(fn);
  }

  return { connect, send, close, on };
}
