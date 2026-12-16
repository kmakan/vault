<template>
  <div class="rooms-section">
    <h3>{{ api.t('profile_room_title') }}</h3>
    <label class="field">
      <input v-model="title" class="text-input" maxlength="80" :placeholder="api.t('profile_room_placeholder')" />
    </label>
    <label class="field">
      <select v-model="mode" class="text-input">
        <option value="mesh">{{ api.t('profile_room_mode_mesh') }}</option>
        <option value="sfu">{{ api.t('profile_room_mode_sfu') }}</option>
      </select>
    </label>
    <button class="ghost" :disabled="busy || !title.trim()" @click="createRoom">
      {{ api.t('profile_room_btn') }}
    </button>
    <p v-if="status" class="muted">{{ status }}</p>
    <ul v-if="rooms.length" class="room-feed">
      <li v-for="(r, i) in rooms" :key="i">
        <b>{{ r.room?.author?.fp?.slice(0, 8) }}</b>: {{ r.room?.title }} ({{ r.room?.mode }}, {{ r.room?.paid ? api.t('profile_room_paid') : api.t('profile_room_free') }})
      </li>
    </ul>
    <hr />
    <h3>{{ api.t('profile_room_join_title') }}</h3>
    <label class="field">
      <input v-model="joinUrl" class="text-input" :placeholder="api.t('profile_room_join_url')" />
    </label>
    <label class="field">
      <input v-model="joinToken" class="text-input" :placeholder="api.t('profile_room_join_token')" />
    </label>
    <label class="field">
      <input v-model="joinRoom" class="text-input" :placeholder="api.t('profile_room_join_room')" />
    </label>
    <label class="field">
      <input v-model="joinKey" class="text-input" :placeholder="api.t('profile_room_join_key')" />
    </label>
    <button v-if="!joined" class="ghost" :disabled="joining || !joinUrl.trim() || !joinRoom.trim() || !joinToken.trim() || !joinKey.trim()" @click="joinRoomNow">
      {{ api.t('profile_room_join_btn') }}
    </button>
    <button v-else class="ghost" @click="leaveRoom">
      {{ api.t('profile_room_leave_btn') }}
    </button>
    <p v-if="joinStatus" class="muted">{{ joinStatus }}</p>
  </div>
</template>

<script setup>
import { ref, onMounted } from 'vue';
import { createRoomAudio } from '../ui/room_audio.js';
// Модуль «Голосовые комнаты»: только вызовы api.*, правила/шифр — Rust,
// транспорт и микрофон — адаптер room_audio.js.
const props = defineProps({ api: { type: Object, required: true } });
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
  if (joining.value) return;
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
    try { audio?.close(); } catch { /* ignore */ }
    audio = null; joined.value = false;
  }
  joining.value = false;
}

function leaveRoom() {
  try { unsub?.(); } catch { /* ignore */ }
  try { audio?.close(); } catch { /* ignore */ }
  audio = null; unsub = null; joined.value = false;
  joinStatus.value = props.api.t('profile_room_closed');
}

onMounted(loadRooms);
</script>
