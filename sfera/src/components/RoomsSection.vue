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
  </div>
</template>

<script setup>
import { ref, onMounted } from 'vue';
// Модуль «Голосовые комнаты»: только вызовы api.*, правила комнаты — Rust.
const props = defineProps({ api: { type: Object, required: true } });
const title = ref('');
const mode = ref('mesh');
const busy = ref(false);
const status = ref('');
const rooms = ref([]);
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
    await loadRooms();
  } catch (e) {
    status.value = props.api.t('profile_room_fail') + ': ' + (e?.message ?? e);
  }
  busy.value = false;
}
onMounted(loadRooms);
</script>
