<script setup>
// Контакты: состав и состояние приходят из `social-contacts`.
import { createContactsViewController } from '../ui/contacts-view.js';

const props = defineProps({ state: Object, api: Object });
const {
  presence, refreshPresence, presenceLabel, isOfflineDevice, refreshAllPresence,
  inviteText, inviteStatus, inviteOut, inviteCreateStatus, inviteCreateBusy,
  requestInvite, requestMessage, requestOut, inviteShare, requestStatus, requestBusy,
  busy, editing, draft, sphereBusy, sphereStatus, roleBusy, roleStatus, inboxBusy,
  inboxStatus, receivedSummary, deliverySummary, receiveInbox, profileOf,
  isPublicAccount, avatarOf, roleLabel, stateLabel, roleHint, onRole, membersOf,
  contactSpheres, toggleEdit, saveMembers, createInvite, buildRequest, acceptInvite,
} = createContactsViewController(props);
</script>

<template>
  <section class="page">
    <header class="page-head">
      <h1>{{ api.t('nav_contacts') }}</h1>
      <span class="badge">{{ state.contacts.length }}</span>
    </header>

    <p v-if="state.error" class="error">{{ state.error }}</p>

    <div class="card inbox">
      <button type="button" class="ghost" :disabled="inboxBusy" @click="receiveInbox">
        {{ inboxBusy ? api.t('contacts_receiving') : api.t('contacts_receive') }}
      </button>
      <p v-if="inboxStatus" class="muted" role="status">{{ inboxStatus }}</p>
      <p v-if="inboxStatus && deliverySummary" class="muted">{{ deliverySummary }}</p>
      <p class="muted hint">{{ api.t('contacts_receive_hint') }}</p>
    </div>

    <div class="card invite">
      <h2>{{ api.t('contacts_invite_create') }}</h2>
      <button type="button" class="ghost" :disabled="inviteCreateBusy" @click="createInvite">
        {{ inviteCreateBusy ? api.t('create_encrypting') : api.t('contacts_invite_create_action') }}
      </button>
      <p class="muted hint">{{ api.t('contacts_invite_create_hint') }}</p>
      <p v-if="inviteCreateStatus" class="error">{{ inviteCreateStatus }}</p>
      <template v-if="inviteOut">
        <p class="muted">
          {{ api.t('contacts_invite_your_fp') }}: <span class="fp">{{ inviteOut.owner_fp }}</span>
        </p>
        <p class="muted">
          {{ inviteOut.expires_at
              ? api.t('contacts_invite_expires_at', { when: new Date(inviteOut.expires_at * 1000).toLocaleString() })
              : api.t('contacts_invite_expires_never') }}
        </p>
        <p class="muted hint">{{ api.t('contacts_invite_share_hint') }}</p>
        <textarea class="invite-input" rows="4" readonly :value="inviteShare"></textarea>
      </template>
    </div>

    <div class="card invite">
      <h2>{{ api.t('contacts_request_build') }}</h2>
      <textarea v-model="requestInvite" class="invite-input" rows="3"
                :placeholder="api.t('contacts_request_hint')"></textarea>
      <input v-model="requestMessage" class="invite-input"
             :placeholder="api.t('contacts_request_message')" />
      <button class="ghost" :disabled="requestBusy || !requestInvite.trim()" @click="buildRequest">
        {{ requestBusy ? api.t('create_encrypting') : api.t('contacts_request_action') }}
      </button>
      <p v-if="requestStatus" class="muted" role="status">{{ requestStatus }}</p>
      <textarea v-if="requestOut" class="invite-input" rows="4" readonly :value="requestOut"></textarea>
    </div>

    <div class="card invite">
      <h2>{{ api.t('contacts_invite_title') }}</h2>
      <textarea v-model="inviteText" class="invite-input" rows="3"
                :placeholder="api.t('contacts_invite_hint')"></textarea>
      <button class="primary" :disabled="busy || !inviteText.trim()" @click="acceptInvite">
        {{ busy ? api.t('create_encrypting') : api.t('contacts_invite_action') }}
      </button>
      <p v-if="inviteStatus" class="muted">{{ inviteStatus }}</p>
    </div>

    <div class="card spheres">
      <h2>{{ api.t('contacts_spheres') }}</h2>
      <p v-if="!state.audiences.length" class="muted">{{ api.t('contacts_spheres_empty') }}</p>
      <div v-for="a in state.audiences" :key="a.id" class="sphere">
        <div class="sphere-head">
          <span class="sphere-name">{{ a.id }}</span>
          <span class="muted">{{ api.t('contacts_sphere_epoch', { n: a.epoch }) }}</span>
          <button type="button" class="ghost" @click="toggleEdit(a.id)">
            {{ editing === a.id ? api.t('common_cancel') : api.t('contacts_sphere_edit') }}
          </button>
        </div>
        <div v-if="editing !== a.id" class="chips">
          <span v-for="fp in membersOf(a.id)" :key="fp" class="chip">{{ fp }}</span>
          <span v-if="!membersOf(a.id).length" class="muted">
            {{ api.t('contacts_sphere_no_members') }}
          </span>
        </div>
        <div v-else class="sphere-edit">
          <label v-for="c in state.contacts" :key="c.fp" class="member">
            <input type="checkbox" :value="c.fp" v-model="draft" />
            <span class="fp">{{ c.fp }}</span>
          </label>
          <p v-if="!state.contacts.length" class="muted">{{ api.t('contacts_empty') }}</p>
          <button type="button" class="primary" :disabled="sphereBusy" @click="saveMembers(a.id)">
            {{ sphereBusy ? api.t('create_encrypting') : api.t('common_save') }}
          </button>
        </div>
      </div>
      <p v-if="sphereStatus" class="muted">{{ sphereStatus }}</p>
    </div>

    <div v-if="!state.contacts.length" class="empty">{{ api.t('contacts_empty') }}</div>

    <article v-for="contact in state.contacts" :key="contact.fp" class="card contact">
      <div class="contact-heading">
        <img v-if="avatarOf(contact.fp)" :src="avatarOf(contact.fp)" class="contact-avatar" alt="" />
        <div v-else class="contact-avatar placeholder" aria-hidden="true">?</div>
        <div class="contact-main">
          <strong v-if="profileOf(contact.fp)">{{ profileOf(contact.fp).display_name }}</strong>
          <span class="fp">{{ contact.fp }}</span>
          <span class="muted">{{ stateLabel(contact.state) }}</span>
          <span v-if="isPublicAccount(contact.fp)" class="chip">{{ api.t('account_public_badge') }}</span>
          <span v-if="presenceLabel(contact.fp)" class="muted">{{ presenceLabel(contact.fp) }}</span>
          <span v-if="isOfflineDevice(contact.fp)" class="muted">{{ api.t('account_content_unavailable') }}</span>
        </div>
      </div>
      <div class="role-row">
        <label class="role-field">
          <span class="role-caption">{{ api.t('contacts_role_label') }}</span>
          <select :value="contact.role" :disabled="roleBusy === contact.fp"
                  @change="onRole(contact.fp, $event.target.value)">
            <option v-for="opt in state.roleOptions" :key="opt.value" :value="opt.value">
              {{ roleLabel(opt.value) }}
            </option>
          </select>
        </label>
        <span class="muted role-hint">{{ roleHint(contact.role) }}</span>
      </div>
      <p v-if="roleStatus.fp === contact.fp && roleStatus.text" class="muted">
        {{ roleStatus.text }}
      </p>
      <div v-if="contactSpheres(contact.fp).length" class="chips">
        <span v-for="sphere in contactSpheres(contact.fp)" :key="sphere" class="chip">{{ sphere }}</span>
      </div>
    </article>
  </section>
</template>

<style scoped>
.contact-main {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}
.contact-heading { display: flex; align-items: center; gap: 10px; }
.contact-avatar {
  width: 48px;
  height: 48px;
  flex: none;
  border-radius: 50%;
  object-fit: cover;
  border: 1px solid var(--border-subtle);
}
.contact-avatar.placeholder {
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--bg-secondary);
  color: var(--text-secondary);
}
.inbox { margin-bottom: 12px; }
.inbox .hint { margin: 8px 0 0; font-size: 11px; }
.role-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 10px;
  margin-top: 10px;
}
.role-field { display: flex; align-items: center; gap: 6px; font-size: 12px; }
.role-caption { color: var(--text-secondary); }
.role-field select {
  border: 1px solid var(--border-subtle);
  background: var(--bg-secondary);
  color: var(--text-primary);
  border-radius: var(--radius-sm);
  padding: 5px 8px;
  font: inherit;
  font-size: 12px;
}
.role-hint { font-size: 11px; }
.chips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 10px;
}

.invite { margin-bottom: 12px; }
.invite h2 { font-size: 15px; margin: 0 0 8px; }
.invite-input { width: 100%; box-sizing: border-box; resize: vertical; padding: 10px 12px; border-radius: var(--radius-md); border: 1px solid var(--border-subtle); background: var(--bg-secondary); color: var(--text-primary); font: inherit; font-size: 12px; }

.spheres { margin-bottom: 12px; }
.spheres h2 { font-size: 15px; margin: 0 0 10px; }
.sphere { border-top: 1px solid var(--border-subtle); padding: 10px 0; }
.sphere:first-of-type { border-top: 0; padding-top: 0; }
.sphere-head { display: flex; align-items: center; gap: 10px; }
.sphere-name { font-weight: 600; }
.sphere-head .ghost { margin-left: auto; }
.sphere-edit { display: flex; flex-direction: column; gap: 6px; margin-top: 8px; }
.member { display: flex; align-items: center; gap: 8px; font-size: 12px; cursor: pointer; }
.ghost {
  border: 1px solid var(--border-subtle);
  background: transparent;
  color: var(--text-primary);
  border-radius: var(--radius-sm);
  padding: 6px 10px;
  cursor: pointer;
  font: inherit;
  font-size: 12px;
}
.ghost:hover { border-color: var(--accent-primary); }
</style>
