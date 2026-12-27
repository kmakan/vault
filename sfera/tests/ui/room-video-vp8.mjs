#!/usr/bin/env node
// Гейт WebCodecs-ветки адаптера видеокомнаты (L7): захват камеры → VideoFrame →
// VideoEncoder('vp8') → чанк → seal → WS (keyframe раз в 2 с), приём →
// open → VideoDecoder('vp8') → VideoFrame → canvas по каждому отправителю,
// пропуск delta до первого ключевого кадра, сброс декодера после ошибки,
// JPEG-fallback для отправителя без VP8, закрытие без утечек.
import { createRoomVideo } from '../../src/ui/room_video.js';

function fail(msg) { console.error('FAIL: ' + msg); process.exit(1); }
function check(cond, msg) { if (!cond) fail(msg); }

const sockets = [];
const tracks = [{ stopped: 0, stop() { this.stopped += 1; } }];
const sealCalls = [];
const openCalls = [];
const events = [];
const draws = [];
const remoteDraws = [];
const JPEG = Uint8Array.from([0xff, 0xd8, 0xff, 0xd9]);
const b64 = (bytes) => Buffer.from(bytes).toString('base64');
const fromB64 = (s) => new Uint8Array(Buffer.from(s, 'base64'));

class FakeWebSocket {
  constructor(url) {
    this.url = url; this.readyState = 0; this.sent = []; this.onopen = null; this.onmessage = null; this.onclose = null; this.onerror = null; this.binaryType = '';
    sockets.push(this);
    queueMicrotask(() => { if (this.readyState === 0) { this.readyState = 1; this.onopen?.(); } });
  }
  send(b) { this.sent.push(b); }
  close() { if (this.readyState < 2) { this.readyState = 3; this.onclose?.({ type: 'close' }); } }
}
class FakeVideoFrame {
  constructor(source, opts = {}) { this.source = source; this.timestamp = opts.timestamp || 0; this.closed = 0; }
  close() { this.closed += 1; }
}
class FakeVideoEncoder {
  static instances = [];
  constructor({ output, error }) {
    this.output = output; this.error = error; this.config = null; this.encodes = []; this.closed = 0; this.encodeQueueSize = 0;
    FakeVideoEncoder.instances.push(this);
  }
  configure(cfg) { this.config = cfg; }
  encode(frame, opts = {}) {
    this.encodes.push({ frame, keyFrame: !!opts.keyFrame });
    const idx = this.encodes.length;
    const data = Uint8Array.from([0x9d, 0x01, idx]);
    this.output({ type: opts.keyFrame ? 'key' : 'delta', byteLength: data.length, copyTo(dst) { dst.set(data); } });
  }
  close() { this.closed += 1; }
}
class FakeEncodedVideoChunk {
  constructor({ type, timestamp, data }) { this.type = type; this.timestamp = timestamp; this.data = new Uint8Array(data); }
}
class FakeVideoDecoder {
  static instances = [];
  constructor({ output, error }) {
    this.outputCb = output; this.errorCb = error; this.config = null; this.chunks = []; this.frames = []; this.closed = 0;
    FakeVideoDecoder.instances.push(this);
  }
  configure(cfg) { this.config = cfg; }
  decode(chunk) {
    this.chunks.push(chunk);
    const frame = { displayWidth: 320, displayHeight: 180, closed: 0, close() { this.closed += 1; } };
    this.frames.push(frame);
    this.outputCb(frame);
  }
  close() { this.closed += 1; }
}
let lastBitmap = null;
globalThis.createImageBitmap = async (blob) => {
  lastBitmap = { blob, width: 320, height: 180, closed: 0, close() { this.closed += 1; } };
  return lastBitmap;
};
globalThis.WebSocket = FakeWebSocket;
globalThis.VideoFrame = FakeVideoFrame;
globalThis.VideoEncoder = FakeVideoEncoder;
globalThis.VideoDecoder = FakeVideoDecoder;
globalThis.EncodedVideoChunk = FakeEncodedVideoChunk;
globalThis.document = {
  createElement(tag) {
    if (tag === 'video') {
      return { muted: false, playsInline: false, srcObject: null, videoWidth: 320, videoHeight: 180, readyState: 4, play: async () => {}, pause() {} };
    }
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
      async getUserMedia() { return { getTracks() { return tracks; } }; },
    },
  },
});

const openQueue = [];
const api = {
  roomSignal: async (text) => JSON.parse(text),
  roomVideoSeal: async (keyHex, roomId, sender, seq, tsMs, keyframe, payloadBase64) => {
    sealCalls.push({ keyHex, roomId, sender, seq, tsMs, keyframe, payloadBase64 });
    return { v: 1, frame_base64: b64([0x55, seq & 0xff]), frame_size: 2 };
  },
  roomVideoOpen: async (keyHex, roomId, frameBase64) => {
    openCalls.push({ keyHex, roomId, frameBase64 });
    if (!openQueue.length) throw new Error('empty queue');
    return openQueue.shift();
  },
};

const video = createRoomVideo({
  api, wsUrl: 'wss://relay.example/relay/video-room-ws', token: 'tok', roomId: 'r1', keyHex: 'ab'.repeat(32),
  sender: 'me:01', fps: 4, maxWidth: 320,
});
video.on((ev) => events.push(ev));
await video.connect();
const ws = sockets[0];

const tick = () => new Promise((r) => setTimeout(r, 0));

// 1. VP8-энкодер: конфиг, keyframe на первом кадре и раз в keyEvery=8 кадров
await video.startCamera({ manual: true });
check(FakeVideoEncoder.instances.length === 1, 'VideoEncoder создан (WebCodecs доступен)');
const enc = FakeVideoEncoder.instances[0];
check(enc.config?.codec === 'vp8' && enc.config.width === 320 && enc.config.height === 180, 'VP8 320x180: ' + JSON.stringify(enc.config));
check(enc.config.framerate === 4 && enc.config.bitrate === 300000, 'framerate/bitrate в конфиге');

check(await video.captureOne() === true, 'первый captureOne закодирован');
await tick();
check(enc.encodes.length === 1 && enc.encodes[0].keyFrame === true, 'первый кадр — ключевой');
check(enc.encodes[0].frame instanceof FakeVideoFrame && enc.encodes[0].frame.closed === 1, 'VideoFrame создан и закрыт');
check(sealCalls.length === 1 && sealCalls[0].seq === 1 && sealCalls[0].keyframe === true, 'seal #1: seq=1 keyframe=true');
check(sealCalls[0].sender === 'me:01' && sealCalls[0].roomId === 'r1', 'seal #1: sender/room');
const p1 = fromB64(sealCalls[0].payloadBase64);
check(p1[0] === 1 && p1[1] === 0x9d && p1[2] === 0x01 && p1[3] === 1, 'payload #1: префикс VP8 + чанк');
check(ws.sent.length === 1 && Buffer.from(ws.sent[0]).equals(Buffer.from([0x55, 1])), 'зашифрованный конверт #1 ушёл в WS');

check(await video.captureOne() === true, 'второй captureOne закодирован');
await tick();
check(enc.encodes[1].keyFrame === false, 'второй кадр — delta');
check(sealCalls.length === 2 && sealCalls[1].seq === 2 && sealCalls[1].keyframe === false, 'seal #2: seq=2 delta');
// до 8-го кадра — снова ключевой (2 секунды при 4 fps)
for (let i = 0; i < 7; i++) {
  check(await video.captureOne() === true, 'captureOne #' + (i + 3));
  await tick();
}
check(enc.encodes.length === 9, 'всего 9 кадров');
check(enc.encodes[8].keyFrame === true, '9-й кадр (n=8, %8===0) — ключевой');
check(sealCalls.length === 9 && sealCalls[8].seq === 9 && sealCalls[8].keyframe === true, 'seal #9: seq=9 keyframe=true');
check(ws.sent.length === 9, '9 конвертов ушло в WS');

// 2. Приём VP8: ключевой кадр → декодер → холст отправителя
function makePeerCanvas(list) {
  return { width: 320, height: 180, getContext: () => ({ drawImage(...a) { list.push(a); } }) };
}
const canvas1 = makePeerCanvas(remoteDraws);
video.attachCanvas('p1', canvas1);
openQueue.push({ v: 1, seq: 5, ts_ms: 1000, keyframe: true, sender: 'p1', payload_base64: b64([1, 0x10, 0x20]) });
ws.onmessage({ data: Uint8Array.from([0xaa, 0x01]).buffer });
await tick();
check(FakeVideoDecoder.instances.length === 1, 'декодер p1 создан на ключевом кадре');
const dec1 = FakeVideoDecoder.instances[0];
check(dec1.config?.codec === 'vp8', 'декодер p1: vp8');
check(dec1.chunks.length === 1 && dec1.chunks[0].type === 'key' && dec1.chunks[0].timestamp === 1000000, 'чанк p1: key, ts 1000мс→1000000мкс');
check(Array.from(dec1.chunks[0].data).join(',') === '16,32', 'данные ключевого чанка p1');
check(remoteDraws.length === 1 && remoteDraws[0][0] === dec1.frames[0], 'кадр p1 отрисован в свой холст');
check(dec1.frames[0].closed === 1, 'VideoFrame p1 закрыт после отрисовки');
check(events.some((e) => e.t === 'peer' && e.sender === 'p1'), 'событие peer p1');
check(events.some((e) => e.t === 'frame' && e.sender === 'p1' && e.codec === 'vp8' && e.keyframe === true), 'событие frame p1 vp8');

// 3. Delta до ключевого кадра у нового отправителя пропускается (ждём key)
const draws2 = [];
video.attachCanvas('p2', makePeerCanvas(draws2));
openQueue.push({ v: 1, seq: 1, ts_ms: 2000, keyframe: false, sender: 'p2', payload_base64: b64([1, 0x31]) });
ws.onmessage({ data: Uint8Array.from([0xbb, 0x02]).buffer });
await tick();
check(FakeVideoDecoder.instances.length === 1 && draws2.length === 0, 'delta p2 до key не декодируется');
check(events.some((e) => e.t === 'frame' && e.sender === 'p2' && e.codec === 'vp8' && e.keyframe === false), 'мета-событие frame p2 всё равно доставлено');
// key для p2 → отдельный декодер и отдельный холст
openQueue.push({ v: 1, seq: 2, ts_ms: 2100, keyframe: true, sender: 'p2', payload_base64: b64([1, 0x32]) });
ws.onmessage({ data: Uint8Array.from([0xbb, 0x03]).buffer });
await tick();
check(FakeVideoDecoder.instances.length === 2, 'декодер p2 создан после key');
const dec2 = FakeVideoDecoder.instances[1];
check(dec2.chunks.length === 1 && dec2.chunks[0].type === 'key', 'p2: первый чанк key');
check(draws2.length === 1 && remoteDraws.length === 1, 'кадры p1 и p2 рисуются в разные холсты');
// delta для p2 после key
openQueue.push({ v: 1, seq: 3, ts_ms: 2200, keyframe: false, sender: 'p2', payload_base64: b64([1, 0x33]) });
ws.onmessage({ data: Uint8Array.from([0xbb, 0x04]).buffer });
await tick();
check(dec2.chunks.length === 2 && dec2.chunks[1].type === 'delta', 'p2: затем delta');
check(draws2.length === 2, 'второй кадр p2 отрисован в холст p2');
// ошибка декодера p2: delta снова пропускается, key создаёт новый декодер
dec2.errorCb();
openQueue.push({ v: 1, seq: 4, ts_ms: 2300, keyframe: false, sender: 'p2', payload_base64: b64([1, 0x34]) });
ws.onmessage({ data: Uint8Array.from([0xbb, 0x05]).buffer });
await tick();
check(draws2.length === 2 && FakeVideoDecoder.instances.length === 2, 'после ошибки delta не декодируется');
openQueue.push({ v: 1, seq: 5, ts_ms: 2400, keyframe: true, sender: 'p2', payload_base64: b64([1, 0x35]) });
ws.onmessage({ data: Uint8Array.from([0xbb, 0x06]).buffer });
await tick();
check(FakeVideoDecoder.instances.length === 3, 'после key создан новый декодер p2');
check(draws2.length === 3, 'key после ошибки снова рисует кадр');

// 4. JPEG-fallback от другого отправителя в том же соединении
const draws3 = [];
video.attachCanvas('p3', makePeerCanvas(draws3));
openQueue.push({ v: 1, seq: 1, ts_ms: 3000, keyframe: true, sender: 'p3', payload_base64: b64([0, ...JPEG]) });
ws.onmessage({ data: Uint8Array.from([0xcc, 0x01]).buffer });
await tick();
await tick();
check(draws3.length === 1 && lastBitmap && lastBitmap.blob.type === 'image/jpeg', 'JPEG-кадр p3 отрисован');
check(events.some((e) => e.t === 'frame' && e.sender === 'p3' && e.codec === 'jpeg'), 'frame p3 codec=jpeg');

// 5. Закрытие: энкодер, декодеры, трек, WS
video.close();
check(tracks[0].stopped === 1, 'камера остановлена');
check(enc.closed === 1, 'энкодер закрыт');
check(FakeVideoDecoder.instances.every((d) => d.closed === 1), 'все декодеры закрыты');
check(ws.readyState === 3, 'WebSocket закрыт');

console.log('room-video-vp8: ok');
