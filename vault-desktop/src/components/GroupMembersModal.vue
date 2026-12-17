<template>
    <div v-if="showMembersList && currentGroup" class="modal-overlay" @click.self="showMembersList = false">
      <div class="modal-settings invite-popup-panel">
        <button class="modal-close-x" @click="showMembersList = false"><Icon name="x" :size="20" /></button>
        <h3 class="invite-popup-title">{{ (currentGroup.members || []).length }} {{ membersLabel((currentGroup.members || []).length) }}</h3>
        <div class="member-list">
          <div v-for="member in (currentGroup.members || [])" :key="member.email" class="member-item">
            <UserAvatar :email="member.email" :avatarUrl="avatarOf(member.email)" :size="36" />
            <div class="member-item__info">
              <span class="member-item__email">{{ nameOf(member.email) }}</span>
              <span class="member-item__role" :class="'role--' + (member.role || 'Member').toLowerCase()">{{ member.role || 'Member' }}</span>
            </div>
            <span v-if="member.invited" class="member-invited-badge">{{ t('invite_pending') }}</span>
          </div>
        </div>
      </div>
    </div>
</template>

<script setup>
// Вынесено из App.vue (Этап 3, t_48a61a71): только props/события и v-model.
import Icon from './Icon.vue';
import UserAvatar from './UserAvatar.vue';
const showMembersList = defineModel('showMembersList');

defineProps([
  'avatarOf',
  'currentGroup',
  'membersLabel',
  'nameOf',
  't'
]);
</script>
