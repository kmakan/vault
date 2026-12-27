#!/usr/bin/env node
// Гейт адаптера видеокадров комнаты (room_video.js): WS-адрес /relay/video-room-ws,
// управляющие кадры, захват камеры → canvas JPEG → roomVideoSeal → WS, приём
// → roomVideoOpen → событие кадра, закрытие без утечек. Без реальной камеры.
import { createRoomVideo } from '../../src/ui/room_video.js';

function fail(msg) { console.error('FAIL: ' + msg); process.exit(1); }
function check(cond, msg) { if (!cond) fail(msg); }

const sockets = [];
const tracks = [{ stopped: 0, stop() { this.stopped += 1; } }];
const sealCalls = [];
const openCalls = [];
const signalCalls = [];
const draws = [];
const remoteDraws = [];
let lastGum = null;
let lastBitmap = null;
let bitmapsClosed = 0;
const JPEG = Uint8Array.from([0xff, 0xd8, 0xff, 0xd9]);
const b64 = (bytes) => Buffer.from(bytes).toString('base64');

class FakeWebSocket {
  constructor(url) {
    this.url = url; this.readyState = 0; this.sent = []; this.onopen = null; this.onmessage = null; this.onclose = null; this.onerror = null; this.binaryType = '';
    sockets.push(this);
    queueMicrotask(() => { if (this.readyState === 0) { this.readyState = 1; this.onopen?.(); } });
  }
  send(b) { this.sent.push(b); }
  close() { if (this.readyState < 2) { this.readyState = 3; this.onclose?.({ type: 'close' }); } }
}
const fakeVideo = () => ({
  muted: false, playsInline: false, srcObject: null, videoWidth: 320, videoHeight: 180, readyState: 4,
  play: async () => {}, pause() {},
});
globalThis.createImageBitmap = async (blob) => {
  lastBitmap = { blob, width: 320, height: 180, closed: 0, close() { this.closed += 1; bitmapsClosed += 1; } };
  return lastBitmap;
};
globalThis.WebSocket = FakeWebSocket;
globalThis.document = {
  createElement(tag) {
    if (tag === 'video') return fakeVideo();
    if (tag === 'canvas') {
      return {
        width: 0, height: 0,
        getContext() { return { drawImage(...a) { draws.push(a); } }; },
        toBlob(cb) { cb(new Blob([JPEG])); },
      };
    }
    throw new Error('unexpected tag ' + tag);
  },
};
Object.defineProperty(globalThis, 'navigator', {
  configurable: true,
  value: {
    mediaDevices: {
      async getUserMedia(constraints) {
        lastGum = constraints;
        return { getTracks() { return tracks; } };
      },
    },
  },
});

const api = {
  roomSignal: async (text) => { signalCalls.push(text); return JSON.parse(text); },
  roomVideoSeal: async (keyHex, roomId, sender, seq, tsMs, keyframe, payloadBase64) => {
    sealCalls.push({ keyHex, roomId, sender, seq, tsMs, keyframe, payloadBase64 });
    return { v: 1, frame_base64: b64([0x11, seq & 0xff]), frame_size: 2 };
  },
  roomVideoOpen: async (keyHex, roomId, frameBase64) => {
    openCalls.push({ keyHex, roomId, frameBase64 });
    return { v: 1, seq: 9, ts_ms: 500, keyframe: true, sender: 'aa:bb', payload_base64: b64([0, ...JPEG]), payload_size: JPEG.length + 1 };
  },
};

const video = createRoomVideo({
  api, wsUrl: 'wss://relay.example/relay/video-room-ws', token: 'tok', roomId: 'r1', keyHex: 'ab'.repeat(32),
  sender: 'me:01', fps: 4, maxWidth: 320,
});
const events = [];
const off = video.on((ev) => events.push(ev));

await video.connect();
check(sockets.length === 1, 'connect открывает WebSocket');
check(sockets[0].url.startsWith('wss://relay.example/relay/video-room-ws?'), 'URL: ' + sockets[0].url);
check(sockets[0].url.includes('room=r1') && sockets[0].url.includes('token=tok'), 'query: room/token');
check(sockets[0].url.includes('cap=4') && sockets[0].url.includes('paid=0'), 'query: cap/paid');
check(sockets[0].binaryType === 'arraybuffer', 'binaryType=arraybuffer');

// Разговор: управляющий текстовый кадр идёт в Rust roomSignal
sockets[0].onmessage({ data: JSON.stringify({ t: 'full' }) });
await new Promise((r) => setTimeout(r, 0));
check(signalCalls.length === 1 && events.some((e) => e.t === 'full'), 'управляющий кадр → roomSignal → событие');

// Приём бинарного кадра: roomVideoOpen → JPEG-событие и отрисовка в холст пира
const peerCanvas = { width: 320, height: 180, getContext: () => ({ drawImage(...a) { remoteDraws.push(a); } }) };
video.attachCanvas('aa:bb', peerCanvas);
sockets[0].onmessage({ data: Uint8Array.from([0xaa, 0xbb]).buffer });
await new Promise((r) => setTimeout(r, 0));
await new Promise((r) => setTimeout(r, 0));
check(openCalls.length === 1 && openCalls[0].frameBase64 === b64([0xaa, 0xbb]), 'бинарный кадр ушёл в roomVideoOpen');
check(openCalls[0].keyHex === 'ab'.repeat(32) && openCalls[0].roomId === 'r1', 'ключ/комната в roomVideoOpen');
check(events.some((e) => e.t === 'peer' && e.sender === 'aa:bb'), 'событие peer для нового отправителя');
check(lastBitmap && lastBitmap.blob.type === 'image/jpeg', 'JPEG декодирован через createImageBitmap');
check(remoteDraws.length === 1 && remoteDraws[0][0] === lastBitmap, 'кадр отрисован в холст отправителя');
const frameEv = events.find((e) => e.t === 'frame');
check(frameEv && frameEv.codec === 'jpeg', 'событие frame с кодеком jpeg');
check(frameEv.sender === 'aa:bb' && frameEv.seq === 9 && frameEv.keyframe === true, 'метаданные кадра доставлены');
check(events.some((e) => e.t === 'video'), 'сырой бинарный кадр также в событии video');

// Захват камеры: manual=true — без таймера, кадр по captureOne
await video.startCamera({ manual: true });
check(lastGum?.audio === false && lastGum?.video?.width?.ideal === 320, 'getUserMedia только видео 320');
const sent1 = await video.captureOne();
check(sent1 === true, 'captureOne отправил кадр');
check(sealCalls.length === 1, 'кадр зашифрован через roomVideoSeal');
check(sealCalls[0].keyHex === 'ab'.repeat(32) && sealCalls[0].roomId === 'r1' && sealCalls[0].sender === 'me:01', 'поля seal: key/room/sender');
check(sealCalls[0].seq === 1 && sealCalls[0].keyframe === true, 'seq=1 и флаг ключевого кадра');
check(sealCalls[0].payloadBase64 === b64([0, ...JPEG]), 'payload — префикс JPEG + кадр из canvas');
check(draws.length === 1, 'drawImage снял кадр с видео');
check(sockets[0].sent.length === 1 && Buffer.from(sockets[0].sent[0]).equals(Buffer.from([0x11, 0x01])), 'в WS ушёл зашифрованный конверт');
await video.captureOne();
check(sealCalls.length === 2 && sealCalls[1].seq === 2 && sockets[0].sent.length === 2, 'второй кадр seq=2');

// Закрытие: трек остановлен, WS закрыт, событие closed
video.close();
check(tracks[0].stopped === 1, 'камера остановлена');
check(sockets[0].readyState === 3, 'WebSocket закрыт');
check(events.some((e) => e.t === 'closed'), 'событие closed');
check(bitmapsClosed >= 1, 'bitmap закрыт после отрисовки');
off();

// Без ключа комнаты камера не стартует
const noKey = createRoomVideo({ api, wsUrl: 'wss://relay.example/relay/video-room-ws', token: 'tok', roomId: 'r1', keyHex: '' });
let noKeyErr = null;
try { await noKey.startCamera({ manual: true }); } catch (e) { noKeyErr = e; }
check(noKeyErr && /room key required/.test(noKeyErr.message), 'без ключа комнаты камера не стартует');
noKey.close();

console.log('room-video: ok');
