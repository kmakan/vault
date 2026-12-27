#!/usr/bin/env node
// Гейт контроллера голосовых комнат Sfera: create/join/leave и transport-
// контракт (WS-адрес, token/room/key, микрофон, закрытие без утечек).
import { createRoomsSectionController } from '../../src/ui/rooms-section.js';

function fail(msg) { console.error('FAIL: ' + msg); process.exit(1); }
function check(cond, msg) { if (!cond) fail(msg); }

const sockets = [];
let micCalls = 0;
let closeCalls = 0;
const tracks = [{ stop() { closeCalls += 1; } }];

class FakeWebSocket {
  constructor(url) {
    this.url = url; this.readyState = 0; this.sent = []; this.onopen = null; this.onmessage = null; this.onclose = null; this.onerror = null;
    sockets.push(this);
    queueMicrotask(() => { if (this.readyState === 0) { this.readyState = 1; this.onopen?.(); } });
  }
  send(b) { this.sent.push(b); }
  close() { if (this.readyState < 2) { this.readyState = 3; this.onclose?.({ type: 'close' }); } }
}
class FakeCtx {
  constructor() { this.state = 'running'; this.currentTime = 0; this.destination = {}; }
  resume() { return Promise.resolve(); }
  close() { return Promise.resolve(); }
  createMediaStreamSource() { return { connect() {} }; }
  createScriptProcessor() { return { connect() {}, disconnect() {}, onaudioprocess: null }; }
  createGain() { return { gain: { value: 1 }, connect() {}, disconnect() {} }; }
  createBuffer() { return { getChannelData() { return new Float32Array(4); } }; }
  createBufferSource() { return { buffer: null, connect() {}, start() {} }; }
}
globalThis.WebSocket = FakeWebSocket;
globalThis.AudioContext = FakeCtx;
Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { mediaDevices: { async getUserMedia() { micCalls += 1; return { getTracks() { return tracks; } }; } } } });

const calls = { publish: [], issueKey: [], open: [] };
const api = {
  t: (k) => k,
  openRooms: async () => { calls.open.push(1); return [{ room: { title: 'x' } }]; },
  publishRoom: async (title, mode, maxPeers) => {
    calls.publish.push({ title, mode, maxPeers });
    return { room: { room: { room_id: 'rid-' + mode } } };
  },
  issueRoomKey: async (rid, keyHex) => { calls.issueKey.push({ rid, keyHex }); },
  roomSignal: async (text) => { try { return JSON.parse(text); } catch { return null; } },
  roomAudioSeal: async () => 'AAAA',
  roomAudioOpen: async () => ({ data_base64: 'AAAA' }),
};

const ctrl = createRoomsSectionController({ api });
await ctrl.loadRooms();
check(ctrl.rooms.value.length === 1, 'loadRooms наполняет список');

ctrl.title.value = 'Вечер';
ctrl.mode.value = 'sfu';
await ctrl.createRoom();
check(calls.publish.at(-1)?.maxPeers === 100, 'sfu: maxPeers=100');
check(calls.publish.at(-1)?.mode === 'sfu', 'sfu: режим передан');
check(ctrl.joinRoom.value === 'rid-sfu', 'createRoom подставляет room id');
check(/^[0-9a-f]{64}$/.test(ctrl.joinKey.value), 'createRoom подставляет 32-байтный ключ');
check(calls.issueKey.at(-1)?.rid === 'rid-sfu', 'issueRoomKey вызван для комнаты');

ctrl.joinUrl.value = 'https://relay.example/';
ctrl.joinToken.value = 'tok-1';
ctrl.joinRoom.value = 'rid-sfu';
ctrl.joinKey.value = 'ab'.repeat(32);
sockets.length = 0; micCalls = 0;
await ctrl.joinRoomNow();
check(sockets.length === 1, 'join создаёт один WebSocket');
check(sockets[0].url.startsWith('https://relay.example/relay/room-ws?'), 'join URL — /relay/room-ws: ' + sockets[0].url);
check(sockets[0].url.includes('room=rid-sfu'), 'join передаёт room');
check(sockets[0].url.includes('token=tok-1'), 'join передаёт token');
check(sockets[0].url.includes('cap=4') && sockets[0].url.includes('paid=0'), 'join передаёт cap/paid');
check(micCalls === 1, 'join включает микрофон');
check(ctrl.joined.value === true, 'joined=true после входа');
check(ctrl.joinStatus.value === 'profile_room_joined', 'статус входа');

await ctrl.joinRoomNow();
check(sockets.length === 1, 'повторный join не открывает второе соединение');

sockets[0].onmessage({ data: JSON.stringify({ t: 'full' }) });
await new Promise((r) => setTimeout(r, 0));
check(ctrl.joinStatus.value === 'profile_room_full', 'сигнал full доходит до UI');

ctrl.leaveRoom();
check(ctrl.joined.value === false, 'leave: joined=false');
check(closeCalls >= 1, 'leave останавливает микрофон');
check(ctrl.joinStatus.value === 'profile_room_closed', 'leave: статус closed');

console.log('rooms: ok');

// L7: команды видеокадров комнаты и обёртки social API (только вызовы Rust)
import { readFileSync as readRust } from 'node:fs';
import { COMMANDS as ROOM_COMMANDS } from '../../src/ui/bridge.js';
import { createSocialApi as createRoomSocialApi } from '../../src/ui/social.js';
const rustSrcRoomVideo = readRust(new URL('../../crates/social-ffi/src/lib.rs', import.meta.url), 'utf8');
for (const key of ['roomVideoSeal', 'roomVideoOpen', 'roomVideoPlan']) {
  const cmd = ROOM_COMMANDS[key];
  check(typeof cmd === 'string' && cmd.startsWith('social_room_video_'), `COMMANDS.${key} = ${cmd}`);
  check(new RegExp('fn ' + cmd + '\\s*[<(]').test(rustSrcRoomVideo), `команда ${cmd} есть в Rust`);
}
const rvSeen = [];
const rvApi = createRoomSocialApi({
  state: { apiVersion: 1, identity: { fp: 'aa' } },
  bridge: {
    roomVideoSeal: async (req) => { rvSeen.push(req); return { v: 1, frame_base64: 'AAA', frame_size: 3 }; },
    roomVideoOpen: async (req) => { rvSeen.push(req); return { v: 1, seq: 1 }; },
    roomVideoPlan: async (req) => { rvSeen.push(req); return { v: 1, mode: 'mesh', allowed: true }; },
  },
});
await rvApi.roomVideoSeal('ab'.repeat(32), 'room0001aa', 'aa:bb', 7, 123, true, 'AAA');
check(rvSeen[0].v === 1 && rvSeen[0].key_hex === 'ab'.repeat(32) && rvSeen[0].keyframe === true, 'roomVideoSeal передаёт поля в Rust');
check(rvSeen[0].seq === 7 && rvSeen[0].ts_ms === 123 && rvSeen[0].payload_base64 === 'AAA', 'roomVideoSeal передаёт seq/ts/payload');
await rvApi.roomVideoOpen('ab'.repeat(32), 'room0001aa', 'FRAME');
check(rvSeen[1].frame_base64 === 'FRAME' && rvSeen[1].room_id === 'room0001aa', 'roomVideoOpen передаёт кадр');
await rvApi.roomVideoPlan(true, 32);
check(rvSeen[2].paid === true && rvSeen[2].participants === 32, 'roomVideoPlan передаёт тариф и число участников');
console.log('room-video: ok');
