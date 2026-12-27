// Адаптер видеокадров комнаты (L7, план docs/design/video-streaming.md):
// ТОЛЬКО транспорт и медиа-связка. Шифрование/контейнер/лимиты — в Rust
// (`room-video`, команды api.roomVideoSeal/Open/Plan), ключ комнаты здесь не
// расшифровывается (видео-ключ выводится из ключа комнаты внутри Rust).
//
// Кодек в payload (первый байт, контейнер кадра непрозрачен для крипто-ядра):
//   0 — JPEG-кадр (canvas fallback, движки без WebCodecs);
//   1 — VP8-чанк WebCodecs (порт подхода видеозвонка Vault: getUserMedia →
//       VideoFrame → VideoEncoder('vp8') → чанк → seal → WS; приём →
//       open → VideoDecoder('vp8') → VideoFrame → canvas).
// Каждый кадр несёт seq и флаг keyframe (для VP8 — chunk.type === 'key');
// ключевой кадр запрашивается раз в keyEvery кадров, чтобы поздний участник
// комнаты восстановил картинку без сигнального канала.

const CODEC_JPEG = 0;
const CODEC_VP8 = 1;
const JPEG_MIME = 'image/jpeg';
const KEYFRAME_EVERY_SECONDS = 2;
const ENCODE_BITRATE = 300_000;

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

function withCodecPrefix(codec, bytes) {
  const out = new Uint8Array(bytes.length + 1);
  out[0] = codec;
  out.set(bytes, 1);
  return out;
}

function even(n) {
  const v = Math.max(2, Number(n) || 2);
  return v - (v % 2);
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
  codec = 'auto',
}) {
  let ws = null;
  const listeners = new Set();
  // Источник (камера) и кадры на отправку
  let localStream = null;
  let localVideo = null;
  let captureCanvas = null;
  let captureCtx = null;
  let captureTimer = null;
  let frameNo = 0;
  const keyEvery = Math.max(1, Math.round(Math.max(1, fps) * KEYFRAME_EVERY_SECONDS));
  let encoder = null;
  let encoderVp8 = false;
  let busy = false;
  let sendChain = Promise.resolve();
  // Приём: декодеры и холсты по отправителям (несколько аккаунтов в комнате)
  const peers = new Map();

  function emit(ev) {
    for (const fn of listeners) {
      try {
        fn(ev);
      } catch {
        /* подписчик не должен ломать приём кадров */
      }
    }
  }

  function peerState(senderFp) {
    let st = peers.get(senderFp);
    if (!st) {
      st = {
        sender: senderFp,
        decoder: null,
        needKey: true,
        canvas: null,
        pending: null,
      };
      peers.set(senderFp, st);
      emit({ t: 'peer', sender: senderFp });
    }
    return st;
  }

  function drawPending(st) {
    if (!st.canvas || !st.pending) return;
    const ctx = st.canvas.getContext?.('2d');
    if (ctx) {
      try {
        ctx.drawImage(
          st.pending.value,
          0,
          0,
          st.canvas.width || st.pending.width || 320,
          st.canvas.height || st.pending.height || 180,
        );
      } catch {
        /* холст не готов — кадр пропущен */
      }
    }
    try {
      st.pending.value?.close?.();
    } catch {
      /* уже закрыт */
    }
    st.pending = null;
  }

  function setPending(st, value, width, height) {
    if (st.pending) {
      try {
        st.pending.value?.close?.();
      } catch {
        /* уже закрыт */
      }
    }
    st.pending = { value, width, height };
    drawPending(st);
  }

  function attachCanvas(senderFp, canvas) {
    const st = peerState(senderFp);
    st.canvas = canvas || null;
    if (st.canvas) drawPending(st);
  }

  function detachCanvas(senderFp) {
    const st = peers.get(senderFp);
    if (st) st.canvas = null;
  }

  function dropPeer(senderFp) {
    const st = peers.get(senderFp);
    if (!st) return;
    try {
      st.decoder?.close?.();
    } catch {
      /* уже закрыт */
    }
    try {
      st.pending?.value?.close?.();
    } catch {
      /* уже закрыт */
    }
    peers.delete(senderFp);
  }

  function resetDecoder(st) {
    try {
      st.decoder?.close?.();
    } catch {
      /* уже закрыт */
    }
    st.decoder = null;
    st.needKey = true;
  }

  function decodeVp8(st, seq, tsMs, keyframe, bytes) {
    if (st.needKey && !keyframe) return;
    if (typeof VideoDecoder === 'undefined' || typeof EncodedVideoChunk === 'undefined') return;
    if (!st.decoder) {
      try {
        st.decoder = new VideoDecoder({
          output: (frame) => {
            setPending(
              st,
              frame,
              frame.displayWidth || frame.codedWidth || 320,
              frame.displayHeight || frame.codedHeight || 180,
            );
          },
          error: () => {
            resetDecoder(st);
          },
        });
        st.decoder.configure({ codec: 'vp8' });
      } catch {
        resetDecoder(st);
        return;
      }
    }
    st.needKey = false;
    try {
      st.decoder.decode(
        new EncodedVideoChunk({
          type: keyframe ? 'key' : 'delta',
          timestamp: Math.max(0, Number(tsMs) || 0) * 1000,
          data: bytes,
        }),
      );
    } catch {
      resetDecoder(st);
    }
  }

  async function decodeJpeg(st, bytes) {
    if (typeof createImageBitmap !== 'function') return;
    try {
      const bitmap = await createImageBitmap(new Blob([bytes], { type: JPEG_MIME }));
      setPending(st, bitmap, bitmap.width || 320, bitmap.height || 180);
    } catch {
      st.needKey = true;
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
          if (!opened?.payload_base64) return;
          const payload = base64ToBytes(opened.payload_base64);
          if (!payload.length) return;
          const senderFp = String(opened.sender ?? '');
          const st = peerState(senderFp);
          const codecId = payload[0];
          const body = payload.subarray(1);
          const seq = Number(opened.seq) || 0;
          const tsMs = Number(opened.ts_ms) || 0;
          const keyframe = !!opened.keyframe;
          if (codecId === CODEC_VP8) {
            decodeVp8(st, seq, tsMs, keyframe, body);
            emit({ t: 'frame', sender: senderFp, seq, ts_ms: tsMs, keyframe, codec: 'vp8' });
          } else if (codecId === CODEC_JPEG) {
            await decodeJpeg(st, body);
            emit({ t: 'frame', sender: senderFp, seq, ts_ms: tsMs, keyframe, codec: 'jpeg' });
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

  function canEncodeVp8() {
    if (codec === 'jpeg') return false;
    return typeof VideoEncoder !== 'undefined' && typeof VideoFrame !== 'undefined';
  }

  function enqueueSeal(bytes, keyframe, codecId) {
    const prefixed = withCodecPrefix(codecId, bytes);
    const run = sendChain.then(async () => {
      frameNo += 1;
      if (!ws || ws.readyState !== 1) return false;
      const sealed = await api.roomVideoSeal(
        keyHex,
        roomId,
        String(sender ?? 'self'),
        frameNo,
        Date.now(),
        !!keyframe,
        bytesToBase64(prefixed),
      );
      if (!sealed?.frame_base64) return false;
      send(base64ToBytes(sealed.frame_base64));
      return true;
    }).catch(() => false);
    sendChain = run.then(() => undefined).catch(() => undefined);
    return run;
  }

  /**
   * Включить камеру и слать зашифрованные кадры в видеокомнату.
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
      captureCanvas.width = even(localVideo?.videoWidth || maxWidth);
      captureCanvas.height = even(localVideo?.videoHeight || Math.round((maxWidth * 9) / 16));
      captureCtx = captureCanvas.getContext ? captureCanvas.getContext('2d') : null;
    }
    encoderVp8 = canEncodeVp8();
    if (encoderVp8) {
      encoder = new VideoEncoder({
        output: (chunk) => {
          try {
            if (!chunk?.byteLength) return;
            const data = new Uint8Array(chunk.byteLength);
            chunk.copyTo(data);
            enqueueSeal(data, chunk.type === 'key', CODEC_VP8);
          } catch {
            /* очередь/кодировщик отстали — чанк пропущен */
          }
        },
        error: () => {
          /* ошибка энкодера — остаёмся в комнате, кадры прекращаются */
        },
      });
      encoder.configure({
        codec: 'vp8',
        width: even(captureCanvas?.width || maxWidth),
        height: even(captureCanvas?.height || Math.round((maxWidth * 9) / 16)),
        bitrate: ENCODE_BITRATE,
        framerate: Math.max(1, fps),
      });
    }
    if (!manual) {
      captureTimer = setInterval(() => {
        captureOne().catch(() => {});
      }, Math.max(50, Math.round(1000 / Math.max(1, fps))));
    }
    return true;
  }

  /** Снять один кадр с камеры, закодировать (VP8 или JPEG) и отправить. */
  async function captureOne() {
    if (busy || !keyHex || !localVideo || !captureCtx || !captureCanvas) return false;
    if (Number(localVideo.readyState ?? 4) < 2) return false;
    busy = true;
    try {
      captureCtx.drawImage(localVideo, 0, 0, captureCanvas.width, captureCanvas.height);
      const n = frameNo;
      if (encoderVp8 && encoder) {
        if (Number(encoder.encodeQueueSize || 0) >= 2) return false;
        const isKey = n % keyEvery === 0;
        const frame = new VideoFrame(captureCanvas, {
          timestamp: Math.round((n * 1_000_000) / Math.max(1, fps)),
        });
        try {
          encoder.encode(frame, { keyFrame: isKey });
        } finally {
          try {
            frame.close?.();
          } catch {
            /* уже закрыт */
          }
        }
        return true;
      }
      const blob = await canvasToBlob(captureCanvas, JPEG_MIME, quality);
      if (!blob) return false;
      const bytes = new Uint8Array(await blob.arrayBuffer());
      if (!bytes.length) return false;
      return await enqueueSeal(bytes, true, CODEC_JPEG);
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
      encoder?.close?.();
    } catch {
      /* уже закрыт */
    }
    encoder = null;
    encoderVp8 = false;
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
    for (const senderFp of [...peers.keys()]) dropPeer(senderFp);
    if (ws) ws.close();
    ws = null;
  }

  function on(fn) {
    listeners.add(fn);
    return () => listeners.delete(fn);
  }

  return {
    connect,
    send,
    close,
    on,
    startCamera,
    stopCamera,
    captureOne,
    attachCanvas,
    detachCanvas,
    dropPeer,
  };
}
