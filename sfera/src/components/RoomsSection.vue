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
    <hr />
    <h3>{{ api.t('profile_room_video_title') }}</h3>
    <div class="room-video-grid">
      <div class="room-video-tile">
        <video ref="localVideo" class="room-video-local" autoplay muted playsinline></video>
      </div>
      <div v-for="peer in remotePeers" :key="peer.sender" class="room-video-tile">
        <canvas :ref="(el) => bindRemoteCanvas(peer.sender, el)" class="room-video-remote" width="320" height="180"></canvas>
        <span class="room-video-name">{{ peer.label }}<template v-if="peer.codec"> · {{ peer.codec }}</template></span>
      </div>
    </div>
    <button v-if="!videoJoined" class="ghost" :disabled="videoJoining || !joinUrl.trim() || !joinRoom.trim() || !joinToken.trim() || !joinKey.trim()" @click="joinVideoRoomNow">
      {{ api.t('profile_room_video_join_btn') }}
    </button>
    <button v-else class="ghost" @click="leaveVideoRoom">
      {{ api.t('profile_room_video_leave_btn') }}
    </button>
    <p v-if="videoStatus" class="muted">{{ videoStatus }}</p>
  </div>
</template>

<script setup>
// Модуль «Голосовые комнаты»: только вызовы api.*, адаптер — ui/rooms-section.js.
import { createRoomsSectionController } from '../ui/rooms-section.js';

const props = defineProps({ api: { type: Object, required: true } });
const {
  title, mode, busy, status, rooms, joinUrl, joinToken, joinRoom, joinKey,
  joining, joined, joinStatus, randomHex, loadRooms, createRoom, joinRoomNow, leaveRoom,
  localVideo, videoJoining, videoJoined, videoStatus, remotePeers, bindRemoteCanvas, joinVideoRoomNow, leaveVideoRoom,
} = createRoomsSectionController(props);
</script>
