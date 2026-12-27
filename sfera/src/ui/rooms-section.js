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
const remoteCanvas = ref(null);
const videoJoining = ref(false);
const videoJoined = ref(false);
const videoStatus = ref('');
let video = null;
let videoUnsub = null;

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

async function drawRemoteFrame(bytes) {
  const canvas = remoteCanvas.value;
  if (!canvas || !bytes?.length) return;
  try {
    if (typeof createImageBitmap === 'function') {
      const img = await createImageBitmap(new Blob([bytes], { type: 'image/jpeg' }));
      const ctx = canvas.getContext?.('2d');
      if (ctx) ctx.drawImage(img, 0, 0, canvas.width || 320, canvas.height || 180);
      img.close?.();
    }
  } catch {
    /* битый/несовместимый кадр — пропускаем, соединение не ломаем */
  }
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
      else if (ev?.t === 'frame') drawRemoteFrame(ev.bytes);
    });
    await video.connect();
    await video.startCamera({ videoEl: localVideo.value, canvasEl: remoteCanvas.value });
    videoJoined.value = true;
    videoStatus.value = props.api.t('profile_room_video_joined');
  } catch (e) {
    videoStatus.value = props.api.t('profile_room_video_join_fail') + ': ' + (e?.message ?? e);
    try { videoUnsub?.(); } catch { /* ignore */ }
    try { video?.close(); } catch { /* ignore */ }
    video = null; videoUnsub = null; videoJoined.value = false;
  }
  videoJoining.value = false;
}

function leaveVideoRoom() {
  try { videoUnsub?.(); } catch { /* ignore */ }
  try { video?.close(); } catch { /* ignore */ }
  video = null; videoUnsub = null; videoJoined.value = false;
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
    remoteCanvas,
    videoJoining,
    videoJoined,
    videoStatus,
    randomHex,
    loadRooms,
    createRoom,
    joinRoomNow,
    leaveRoom,
    joinVideoRoomNow,
    leaveVideoRoom
  };
}
