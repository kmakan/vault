// Контроллер секции голосовых комнат Sfera: создание/вход/выход.
// Решения транспорта/ключа — в Rust, WebSocket/микрофон — адаптер room_audio.js.
import { ref, onMounted } from 'vue';
import { createRoomAudio } from './room_audio.js';
import { createRoomVideo } from './room_video.js';

export function createRoomsSectionController(props) {
// Модуль «Голосовые комнаты»: только вызовы api.*, правила/шифр — Rust,
// транспорт и микрофон — адаптер room_audio.js.
const title = ref('');
const mode = ref('mesh');
const busy = ref(false);
const status = ref('');
const rooms = ref([]);

const joinUrl = ref('https://vault-msg.ru');
const joinToken = ref('');
const joinRoom = ref('');
const joinKey = ref('');
const joining = ref(false);
const joined = ref(false);
const joinStatus = ref('');
let audio = null;
let unsub = null;
// Видеокомната L7 (отдельный WS /relay/video-room-ws и адаптер room_video.js)
const localVideo = ref(null);
const videoJoining = ref(false);
const videoJoined = ref(false);
const videoStatus = ref('');
const remotePeers = ref([]);
let video = null;
let videoUnsub = null;
let videoAudio = null;
let peersTimer = null;
const videoCanvases = new Map();

function peerLabel(sender) {
  const s = String(sender ?? '');
  if (!s) return 'peer';
  return s.length > 12 ? s.slice(0, 6) + '…' + s.slice(-4) : s;
}

function ensurePeer(sender, now = Date.now()) {
  const id = String(sender ?? '');
  let p = remotePeers.value.find((x) => x.sender === id);
  if (!p) {
    p = { sender: id, label: peerLabel(id), lastAt: now, seq: 0, codec: '' };
    remotePeers.value.push(p);
  }
  p.lastAt = now;
  return p;
}

function bindRemoteCanvas(sender, el) {
  const id = String(sender ?? '');
  if (el) {
    videoCanvases.set(id, el);
    video?.attachCanvas(id, el);
  } else {
    videoCanvases.delete(id);
    video?.detachCanvas(id);
  }
}

function prunePeers() {
  const now = Date.now();
  const alive = [];
  for (const p of remotePeers.value) {
    if (now - p.lastAt > 15000) {
      try { video?.dropPeer(p.sender); } catch { /* ignore */ }
      videoCanvases.delete(p.sender);
    } else {
      alive.push(p);
    }
  }
  if (alive.length !== remotePeers.value.length) remotePeers.value = alive;
}

function randomHex(bytes) {
  const arr = new Uint8Array(bytes);
  crypto.getRandomValues(arr);
  return Array.from(arr, (b) => b.toString(16).padStart(2, '0')).join('');
}

async function loadRooms() {
  try { rooms.value = (await props.api.openRooms()) ?? []; } catch { rooms.value = []; }
}
async function createRoom() {
  if (busy.value || !title.value.trim()) return;
  busy.value = true; status.value = '';
  try {
    const maxPeers = mode.value === 'mesh' ? 4 : 100;
    const res = await props.api.publishRoom(title.value, mode.value, maxPeers);
    title.value = '';
    status.value = props.api.t('profile_room_created') + ' (' + (res?.sealed ?? 0) + ')';
    const rid = res?.room?.room?.room_id;
    if (rid) {
      // Хост выпускает ключ комнаты (подпись/R-ядро) и подставляет в форму входа.
      const keyHex = randomHex(32);
      await props.api.issueRoomKey(rid, keyHex);
      joinRoom.value = rid;
      joinKey.value = keyHex;
    }
    await loadRooms();
  } catch (e) {
    status.value = props.api.t('profile_room_fail') + ': ' + (e?.message ?? e);
  }
  busy.value = false;
}

async function joinRoomNow() {
  if (joining.value || joined.value) return;
  joining.value = true; joinStatus.value = '';
  try {
    const base = joinUrl.value.trim().replace(/\/+$/, '');
    audio = createRoomAudio({
      api: props.api,
      wsUrl: `${base}/relay/room-ws`,
      token: joinToken.value.trim(),
      roomId: joinRoom.value.trim(),
      keyHex: joinKey.value.trim(),
    });
    unsub = audio.on((ev) => {
      if (ev?.t === 'full') joinStatus.value = props.api.t('profile_room_full');
      else if (ev?.t === 'closed') { joined.value = false; joinStatus.value = props.api.t('profile_room_closed'); }
    });
    await audio.connect();
    await audio.startMic();
    joined.value = true;
    joinStatus.value = props.api.t('profile_room_joined');
  } catch (e) {
    joinStatus.value = props.api.t('profile_room_join_fail') + ': ' + (e?.message ?? e);
    try { unsub?.(); } catch { /* ignore */ }
    try { audio?.close(); } catch { /* ignore */ }
    audio = null; unsub = null; joined.value = false;
  }
  joining.value = false;
}

function leaveRoom() {
  try { unsub?.(); } catch { /* ignore */ }
  try { audio?.close(); } catch { /* ignore */ }
  audio = null; unsub = null; joined.value = false;
  joinStatus.value = props.api.t('profile_room_closed');
}

async function joinVideoRoomNow() {
  if (videoJoining.value || videoJoined.value) return;
  videoJoining.value = true; videoStatus.value = '';
  try {
    const base = joinUrl.value.trim().replace(/\/+$/, '');
    video = createRoomVideo({
      api: props.api,
      wsUrl: `${base}/relay/video-room-ws`,
      token: joinToken.value.trim(),
      roomId: joinRoom.value.trim(),
      keyHex: joinKey.value.trim(),
      sender: 'me:' + randomHex(4),
    });
    videoUnsub = video.on((ev) => {
      if (ev?.t === 'full') videoStatus.value = props.api.t('profile_room_full');
      else if (ev?.t === 'closed') { videoJoined.value = false; videoStatus.value = props.api.t('profile_room_closed'); }
      else if (ev?.t === 'peer') ensurePeer(ev.sender);
      else if (ev?.t === 'frame') {
        const p = ensurePeer(ev.sender, Date.now());
        p.seq = Number(ev.seq) || 0;
        p.codec = String(ev.codec ?? '');
      }
    });
    await video.connect();
    await video.startCamera({ videoEl: localVideo.value, canvasEl: null });
    // Голос идёт параллельно своим WS (голосовая комната); камера/видео — в
    // /relay/video-room-ws. Недоступность микрофона не отменяет видео.
    try {
      videoAudio = createRoomAudio({
        api: props.api,
        wsUrl: `${base}/relay/room-ws`,
        token: joinToken.value.trim(),
        roomId: joinRoom.value.trim(),
        keyHex: joinKey.value.trim(),
        cap: 4,
        paid: false,
      });
      await videoAudio.connect();
      await videoAudio.startMic();
    } catch {
      try { videoAudio?.close(); } catch { /* ignore */ }
      videoAudio = null;
    }
    if (peersTimer) clearInterval(peersTimer);
    peersTimer = setInterval(prunePeers, 2000);
    videoJoined.value = true;
    videoStatus.value = props.api.t('profile_room_video_joined');
  } catch (e) {
    videoStatus.value = props.api.t('profile_room_video_join_fail') + ': ' + (e?.message ?? e);
    try { videoUnsub?.(); } catch { /* ignore */ }
    try { video?.close(); } catch { /* ignore */ }
    try { videoAudio?.close(); } catch { /* ignore */ }
    if (peersTimer) { clearInterval(peersTimer); peersTimer = null; }
    video = null; videoUnsub = null; videoAudio = null; videoJoined.value = false;
    remotePeers.value = []; videoCanvases.clear();
  }
  videoJoining.value = false;
}

function leaveVideoRoom() {
  if (peersTimer) { clearInterval(peersTimer); peersTimer = null; }
  try { videoUnsub?.(); } catch { /* ignore */ }
  for (const p of remotePeers.value) { try { video?.dropPeer(p.sender); } catch { /* ignore */ } }
  try { video?.close(); } catch { /* ignore */ }
  try { videoAudio?.close(); } catch { /* ignore */ }
  video = null; videoUnsub = null; videoAudio = null; videoJoined.value = false;
  remotePeers.value = []; videoCanvases.clear();
  videoStatus.value = props.api.t('profile_room_closed');
}

onMounted(loadRooms);

  return {
    title,
    mode,
    busy,
    status,
    rooms,
    joinUrl,
    joinToken,
    joinRoom,
    joinKey,
    joining,
    joined,
    joinStatus,
    localVideo,
    videoJoining,
    videoJoined,
    videoStatus,
    remotePeers,
    bindRemoteCanvas,
    randomHex,
    loadRooms,
    createRoom,
    joinRoomNow,
    leaveRoom,
    joinVideoRoomNow,
    leaveVideoRoom
  };
}
