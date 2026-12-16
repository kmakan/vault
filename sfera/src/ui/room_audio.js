// Адаптер аудио-моста голосовой комнаты (ТОЛЬКО транспорт и медиа-связка,
// без логики решений). Решения «пускать ли и какой транспорт» принимает Rust
// (api.roomPlanJoin), управляющие кадры разбирает Rust (api.roomSignal),
// шифрование/расшифровка кадров — тоже Rust (api.roomAudioSeal/Open, ключ
// комнаты в JS не используется для шифра). Здесь: WebSocket к релею, захват
// микрофона WebAudio → Int16 PCM 48 кГц моно → base64 → seal → WS; приём —
// open → Int16 → AudioBufferSourceNode.
// URL релея и токен передаёт вызывающий код (у Sfera нет своей сети).

const AUDIO_RATE = 48000;
const CAPTURE_CHUNK = 4096; // сэмплов на кадр (~85 мс)

function bytesToBase64(bytes) {
  let bin = '';
  const step = 0x8000;
  for (let i = 0; i < bytes.length; i += step) {
    bin += String.fromCharCode.apply(null, bytes.subarray(i, i + step));
  }
  return btoa(bin);
}

function base64ToBytes(b64) {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export function createRoomAudio({
  api,
  wsUrl,
  token,
  roomId,
  cap = 4,
  paid = false,
  keyHex = '',
}) {
  let ws = null;
  const listeners = new Set();
  // Микрофон
  let micStream = null;
  let micCtx = null;
  let micNode = null;
  let micSink = null;
  let micSeq = 0;
  // Воспроизведение
  let playCtx = null;
  let playNextAt = 0;

  function ensurePlayCtx() {
    if (!playCtx) playCtx = new AudioContext({ sampleRate: AUDIO_RATE });
    if (playCtx.state === 'suspended') playCtx.resume().catch(() => {});
    return playCtx;
  }

  function playPcm16(bytes) {
    try {
      const ctx = ensurePlayCtx();
      const samples = new Int16Array(bytes.buffer, bytes.byteOffset, Math.floor(bytes.byteLength / 2));
      if (!samples.length) return;
      const buf = ctx.createBuffer(1, samples.length, AUDIO_RATE);
      const ch = buf.getChannelData(0);
      for (let i = 0; i < samples.length; i++) ch[i] = samples[i] / 32768;
      const src = ctx.createBufferSource();
      src.buffer = buf;
      src.connect(ctx.destination);
      const now = ctx.currentTime;
      const at = Math.max(now + 0.01, playNextAt);
      src.start(at);
      playNextAt = at + samples.length / AUDIO_RATE;
    } catch {
      // Проблема с AudioContext (нет разрешения/устройства) — кадр пропущен,
      // управление/соединение не ломаются.
    }
  }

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
        // Бинарный кадр: {t:'audio', data} для подписчиков + расшифровка/плеер
        const raw = new Uint8Array(ev.data);
        for (const fn of listeners) fn({ t: 'audio', data: ev.data });
        if (keyHex) {
          try {
            const opened = await api.roomAudioOpen(keyHex, roomId, bytesToBase64(raw));
            if (opened?.data_base64) playPcm16(base64ToBytes(opened.data_base64));
          } catch {
            // Чужой/повреждённый кадр — молча пропускаем (ядро уже отвергло).
          }
        }
      };
      ws.onclose = () => {
        for (const fn of listeners) fn({ t: 'closed' });
      };
    });
  }

  /**
   * Включить микрофон и слать зашифрованные кадры в комнату.
   * Требует keyHex (ключ комнаты из Rust) и разрешения на микрофон.
   */
  async function startMic() {
    if (!keyHex) throw new Error('room key required for microphone');
    if (micStream) return true;
    if (!navigator.mediaDevices?.getUserMedia) throw new Error('microphone unavailable');
    micStream = await navigator.mediaDevices.getUserMedia({
      audio: { channelCount: 1, sampleRate: AUDIO_RATE, echoCancellation: true, noiseSuppression: true },
    });
    micCtx = new AudioContext({ sampleRate: AUDIO_RATE });
    const source = micCtx.createMediaStreamSource(micStream);
    micNode = micCtx.createScriptProcessor(CAPTURE_CHUNK, 1, 1);
    micSink = micCtx.createGain();
    micSink.gain.value = 0;
    let busy = false;
    micNode.onaudioprocess = (e) => {
      if (busy) return; // не копим очередь, если шифр/сеть не успевают
      const f = e.inputBuffer.getChannelData(0);
      const pcm = new Int16Array(f.length);
      for (let i = 0; i < f.length; i++) {
        const v = Math.max(-1, Math.min(1, f[i]));
        pcm[i] = v < 0 ? v * 0x8000 : v * 0x7fff;
      }
      micSeq += 1;
      busy = true;
      api
        .roomAudioSeal(keyHex, roomId, micSeq, bytesToBase64(new Uint8Array(pcm.buffer)))
        .then((frameB64) => {
          if (frameB64) send(base64ToBytes(frameB64));
        })
        .catch(() => {})
        .finally(() => {
          busy = false;
        });
    };
    source.connect(micNode);
    micNode.connect(micSink);
    micSink.connect(micCtx.destination);
    return true;
  }

  function stopMic() {
    try {
      micNode?.disconnect();
      micSink?.disconnect();
      micStream?.getTracks().forEach((t) => t.stop());
      micCtx?.close();
    } catch {
      /* уже остановлено */
    }
    micNode = null;
    micSink = null;
    micStream = null;
    micCtx = null;
  }

  function send(bytes) {
    if (ws && ws.readyState === 1) ws.send(bytes);
  }

  function close() {
    stopMic();
    if (ws) ws.close();
    ws = null;
    try {
      playCtx?.close();
    } catch {
      /* уже закрыт */
    }
    playCtx = null;
    playNextAt = 0;
  }

  function on(fn) {
    listeners.add(fn);
    return () => listeners.delete(fn);
  }

  return { connect, send, close, on, startMic, stopMic };
}
