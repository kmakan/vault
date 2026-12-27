// Адаптер видеокадров комнаты (L7, план docs/design/video-streaming.md):
// ТОЛЬКО транспорт и медиа-связка (WebSocket к /relay/video-room-ws,
// video → canvas JPEG → base64 → seal → WS; приём — open → JPEG → событие
// кадра). Шифрование/контейнер/лимиты — в Rust (`room-video`, команды
// api.roomVideoSeal/Open/Plan), ключ комнаты здесь не расшифровывается.
// URL релея и токен передаёт вызывающий код (у Sfera нет своей сети).

const REMOTE_MIME = 'image/jpeg';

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

function canvasToBlob(canvas, type, quality) {
  return new Promise((resolve) => {
    if (typeof canvas?.toBlob !== 'function') {
      resolve(null);
      return;
    }
    try {
      canvas.toBlob((blob) => resolve(blob), type, quality);
    } catch {
      resolve(null);
    }
  });
}

export function createRoomVideo({
  api,
  wsUrl,
  token,
  roomId,
  keyHex = '',
  sender = 'self',
  cap = 4,
  paid = false,
  fps = 4,
  maxWidth = 320,
  quality = 0.6,
}) {
  let ws = null;
  const listeners = new Set();
  // Источник (камера) и кадры на отправку
  let localStream = null;
  let localVideo = null;
  let captureCanvas = null;
  let captureCtx = null;
  let captureTimer = null;
  let seq = 0;
  let busy = false;

  function emit(ev) {
    for (const fn of listeners) {
      try {
        fn(ev);
      } catch {
        /* подписчик не должен ломать приём кадров */
      }
    }
  }

  function connect() {
    const qs = new URLSearchParams({
      room: String(roomId ?? ''),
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
          try {
            const sig = await api.roomSignal(ev.data);
            if (sig) emit(sig);
          } catch {
            /* управляющий кадр не разобран — соединение не ломаем */
          }
          return;
        }
        const raw = new Uint8Array(ev.data);
        emit({ t: 'video', data: ev.data });
        if (!keyHex) return;
        try {
          const opened = await api.roomVideoOpen(keyHex, roomId, bytesToBase64(raw));
          if (opened?.payload_base64) {
            emit({
              t: 'frame',
              sender: String(opened.sender ?? ''),
              seq: Number(opened.seq) || 0,
              ts_ms: Number(opened.ts_ms) || 0,
              keyframe: !!opened.keyframe,
              payload_base64: opened.payload_base64,
              bytes: base64ToBytes(opened.payload_base64),
            });
          }
        } catch {
          // Чужой/повреждённый кадр — молча пропускаем (ядро уже отвергло).
        }
      };
      ws.onclose = () => {
        emit({ t: 'closed' });
      };
    });
  }

  /**
   * Включить камеру и слать зашифрованные JPEG-кадры в видеокомнату.
   * `manual: true` — без таймера (кадры отправляет вызывающий через captureOne).
   */
  async function startCamera({ videoEl = null, canvasEl = null, manual = false } = {}) {
    if (!keyHex) throw new Error('room key required for video');
    if (localStream) return true;
    if (!navigator.mediaDevices?.getUserMedia) throw new Error('camera unavailable');
    localStream = await navigator.mediaDevices.getUserMedia({
      video: { width: { ideal: maxWidth }, facingMode: 'user' },
      audio: false,
    });
    localVideo = videoEl ?? (typeof document !== 'undefined' ? document.createElement('video') : null);
    if (localVideo) {
      localVideo.muted = true;
      localVideo.playsInline = true;
      localVideo.srcObject = localStream;
      try {
        await localVideo.play?.();
      } catch {
        /* автоплей может быть запрещён до жеста — кадры всё равно берём */
      }
    }
    captureCanvas = canvasEl ?? (typeof document !== 'undefined' ? document.createElement('canvas') : null);
    if (captureCanvas) {
      captureCanvas.width = localVideo?.videoWidth || maxWidth;
      captureCanvas.height = localVideo?.videoHeight || Math.round((maxWidth * 9) / 16);
      captureCtx = captureCanvas.getContext ? captureCanvas.getContext('2d') : null;
    }
    if (!manual) {
      captureTimer = setInterval(() => {
        captureOne().catch(() => {});
      }, Math.max(50, Math.round(1000 / Math.max(1, fps))));
    }
    return true;
  }

  /** Снять один кадр с камеры, зашифровать в Rust и отправить в комнату. */
  async function captureOne() {
    if (busy || !keyHex || !localVideo || !captureCtx || !captureCanvas) return false;
    if (Number(localVideo.readyState ?? 4) < 2) return false;
    busy = true;
    try {
      captureCtx.drawImage(localVideo, 0, 0, captureCanvas.width, captureCanvas.height);
      const blob = await canvasToBlob(captureCanvas, REMOTE_MIME, quality);
      if (!blob) return false;
      const bytes = new Uint8Array(await blob.arrayBuffer());
      if (!bytes.length) return false;
      seq += 1;
      const sealed = await api.roomVideoSeal(
        keyHex,
        roomId,
        String(sender ?? 'self'),
        seq,
        Date.now(),
        true, // каждый кадр — самостоятельный JPEG (intra)
        bytesToBase64(bytes),
      );
      if (!sealed?.frame_base64) return false;
      send(base64ToBytes(sealed.frame_base64));
      return true;
    } finally {
      busy = false;
    }
  }

  function stopCamera() {
    if (captureTimer) {
      clearInterval(captureTimer);
      captureTimer = null;
    }
    try {
      localStream?.getTracks().forEach((t) => t.stop());
    } catch {
      /* уже остановлено */
    }
    if (localVideo) {
      try {
        localVideo.pause?.();
        localVideo.srcObject = null;
      } catch {
        /* уже отвязан */
      }
    }
    localStream = null;
    localVideo = null;
    captureCanvas = null;
    captureCtx = null;
  }

  function send(bytes) {
    if (ws && ws.readyState === 1) ws.send(bytes);
  }

  function close() {
    stopCamera();
    if (ws) ws.close();
    ws = null;
  }

  function on(fn) {
    listeners.add(fn);
    return () => listeners.delete(fn);
  }

  return { connect, send, close, on, startCamera, stopCamera, captureOne };
}
