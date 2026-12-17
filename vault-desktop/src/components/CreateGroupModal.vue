<template>
    <div v-if="showCreateGroup" class="modal-overlay" @click.self="showCreateGroup = false">
      <div class="modal-card">
        <div class="modal-header">
          <h3>{{ t('group_create_title') }}</h3>
          <button class="modal-close-x" @click="showCreateGroup = false"><Icon name="x" :size="20" /></button>
        </div>
        <div class="modal-body">
          <label>{{ t('group_name') }}</label>
          <input
            v-model="newGroupName"
            :placeholder="(t('group_name')) + '...'"
            class="modal-input"
            @keyup.enter="createGroupAndClose"
          />
          <label>{{ t('group_avatar_label') }}</label>
          <div class="new-group-avatar-row">
            <div class="new-group-avatar" @click="$refs.groupAvatarInput.click()">
              <img v-if="newGroupAvatar" :src="newGroupAvatar" alt="" />
              <div v-else class="new-group-avatar__placeholder"><Icon name="camera" :size="22" /></div>
            </div>
            <span class="new-group-avatar__hint">{{ t('group_avatar_hint') }}</span>
            <input ref="groupAvatarInput" type="file" accept="image/png,image/jpeg,image/webp" style="display:none" @change="onNewGroupAvatarSelected" />
          </div>
        </div>
        <div class="modal-footer">
          <button class="btn-cancel" @click="showCreateGroup = false">{{ t('general_cancel') }}</button>
          <button class="btn-primary" @click="createGroupAndClose" :disabled="!newGroupName.trim()">
            {{ t('group_create') }}
          </button>
        </div>
      </div>
    </div>
</template>

<script setup>
// Вынесено из App.vue (Этап 3, t_48a61a71): только props/события и v-model.
import Icon from './Icon.vue';
const newGroupName = defineModel('newGroupName');
const showCreateGroup = defineModel('showCreateGroup');

defineProps([
  '$refs',
  'createGroupAndClose',
  'newGroupAvatar',
  'onNewGroupAvatarSelected',
  't'
]);
</script>
