#!/usr/bin/env node
// Гейт адаптера аудио комнаты (room_audio.js): WS-адрес и токен, управляющие
// кадры, приём/расшифровка/воспроизведение PCM, захват микрофона и отправка
// зашифрованных кадров, закрытие без утечек. Без реального аудиоустройства.
import { createRoomAudio } from '../../src/ui/room_audio.js';

function fail(msg) { console.error('FAIL: ' + msg); process.exit(1); }
function check(cond, msg) { if (!cond) fail(msg); }

const sockets = [];
let micStopped = 0;
const tracks = [{ stop() { micStopped += 1; } }];
const played = [];
const processors = [];
const sealCalls = [];
const openCalls = [];
const signalCalls = [];

class FakeWebSocket {
  constructor(url) {
    this.url = url; this.readyState = 0; this.sent = []; this.onopen = null; this.onmessage = null; this.onclose = null; this.onerror = null; this.binaryType = '';
    sockets.push(this);
    queueMicrotask(() => { if (this.readyState === 0) { this.readyState = 1; this.onopen?.(); } });
  }
  send(b) { this.sent.push(b); }
  close() { if (this.readyState < 2) { this.readyState = 3; this.onclose?.({ type: 'close' }); } }
}
class FakeCtx {
  constructor(opts = {}) { this.state = 'running'; this.currentTime = 0; this.sampleRate = opts.sampleRate || 48000; this.destination = {}; }
  resume() { return Promise.resolve(); }
  close() { return Promise.resolve(); }
  createMediaStreamSource() { return { connect() {} }; }
  createScriptProcessor() {
    const p = { connect() {}, disconnect() {}, onaudioprocess: null };
    processors.push(p);
    return p;
  }
  createGain() { return { gain: { value: 1 }, connect() {}, disconnect() {} }; }
  createBuffer(_ch, len, rate) {
    const data = new Float32Array(len);
    return { length: len, sampleRate: rate, getChannelData() { return data; } };
  }
  createBufferSource() {
    const src = { buffer: null, connect() {}, start(at) { played.push({ buffer: src.buffer, at }); } };
    return src;
  }
}
globalThis.WebSocket = FakeWebSocket;
globalThis.AudioContext = FakeCtx;
Object.defineProperty(globalThis, 'navigator', {
  configurable: true,
  value: { mediaDevices: { async getUserMedia() { return { getTracks() { return tracks; } }; } } },
});

const b64 = (bytes) => Buffer.from(bytes).toString('base64');
let sealResolve;
const api = {
  roomSignal: async (text) => { signalCalls.push(text); try { return JSON.parse(text); } catch { return null; } },
  roomAudioSeal: async (keyHex, roomId, seq, dataBase64) => {
    sealCalls.push({ keyHex, roomId, seq, dataBase64 });
    await new Promise((r) => { sealResolve = r; });
    return b64([0xaa, seq & 0xff]);
  },
  roomAudioOpen: async (keyHex, roomId, frameBase64) => {
    openCalls.push({ keyHex, roomId, frameBase64 });
    return { data_base64: b64([0x00, 0x40, 0x00, 0xc0]) }; // +0.5, -0.5
  },
};

const audio = createRoomAudio({
  api, wsUrl: 'wss://relay.example/relay/room-ws', token: 'tok', roomId: 'r1', cap: 4, paid: false, keyHex: 'ab'.repeat(32),
});
const events = [];
const off = audio.on((ev) => events.push(ev));

await audio.connect();
check(sockets.length === 1, 'connect открывает WebSocket');
check(sockets[0].url.startsWith('wss://relay.example/relay/room-ws?'), 'URL релея: ' + sockets[0].url);
check(sockets[0].url.includes('token=tok') && sockets[0].url.includes('room=r1') && sockets[0].url.includes('cap=4') && sockets[0].url.includes('paid=0'), 'query содержит token/room/cap/paid: ' + sockets[0].url);

// Управляющий кадр разбирается Rust-частью (roomSignal), затем уходит слушателю.
sockets[0].onmessage({ data: '{"t":"joined","conn":1,"room":"r1"}' });
await new Promise((r) => setTimeout(r, 0));
check(signalCalls.length === 1, 'управляющий кадр передан в roomSignal');
check(events.some((e) => e.t === 'joined'), 'разобранный сигнал доставлен слушателю');

// Бинарный кадр: открываем ключом комнаты и играем PCM.
sockets[0].onmessage({ data: new Uint8Array([1, 2, 3, 4]).buffer });
await new Promise((r) => setTimeout(r, 0));
check(openCalls.length === 1 && openCalls[0].keyHex === 'ab'.repeat(32) && openCalls[0].roomId === 'r1', 'бинарный кадр расшифровывается ключом комнаты');
check(played.length === 1, 'PCM-кадр поставлен в очередь воспроизведения');
const ch = played[0].buffer.getChannelData(0);
check(Math.abs(ch[0] - 0.5) < 0.01 && Math.abs(ch[1] + 0.5) < 0.01, 'семплы PCM декодированы в Float32: ' + Array.from(ch).join(','));

// Микрофон: захват → seal в Rust → отправка байтов в WS.
await audio.startMic();
check(processors.length === 1 && typeof processors[0].onaudioprocess === 'function', 'startMic создаёт ScriptProcessor');
processors[0].onaudioprocess({ inputBuffer: { getChannelData() { return new Float32Array([0.5, -0.5]); } } });
await new Promise((r) => setTimeout(r, 0));
check(sealCalls.length === 1, 'кадр микрофона уходит в roomAudioSeal');
check(sealCalls[0].keyHex === 'ab'.repeat(32) && sealCalls[0].roomId === 'r1' && sealCalls[0].seq === 1, 'seal получает ключ/комнату/seq');
check(sealCalls[0].dataBase64 === b64([0xff, 0x3f, 0x00, 0xc0]), 'seal получает base64 PCM: ' + sealCalls[0].dataBase64);
sealResolve();
await new Promise((r) => setTimeout(r, 0));
check(sockets[0].sent.length === 1 && sockets[0].sent[0][0] === 0xaa && sockets[0].sent[0][1] === 1, 'зашифрованный кадр отправлен байтами');

// Повторный startMic не создаёт второй захват.
await audio.startMic();
check(processors.length === 1, 'повторный startMic не дублирует захват');

// Отписка и закрытие.
off();
audio.close();
check(micStopped === 1, 'close останавливает трек микрофона');
check(sockets[0].readyState === 3, 'close закрывает WebSocket');

// Пустой ключ — микрофон не стартует (решение ядра/ключа, не догадка JS).
const noKey = createRoomAudio({ api, wsUrl: 'wss://relay.example/relay/room-ws', token: 't', roomId: 'r2' });
let err = null;
try { await noKey.startMic(); } catch (e) { err = e; }
check(err && /room key/.test(err.message), 'без ключа комнаты микрофон не стартует');
noKey.close();

console.log('room-audio: ok');
