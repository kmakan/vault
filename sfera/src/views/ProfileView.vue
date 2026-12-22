<script setup>
// Профиль: идентичность из Rust, переключение языка и темы. Контроллер — в ui/profile-view.js.
import { createProfileViewController } from '../ui/profile-view.js';
import StoriesSection from '../components/StoriesSection.vue';
import RoomsSection from '../components/RoomsSection.vue';
import StickersSection from '../components/StickersSection.vue';

const props = defineProps({ state: Object, api: Object });
const {
  locales, themes, themeNames, linkUri, licenseBusy, licenseStatus, licenseRelayUrl, licensePayUrl,
  businessBusy, businessStatus, businessCategory, businessDomain, businessPhone,
  businessEmail, businessAddress, businessCatalog, businessHours, businessLinks,
  businessVerified, name, bio, links, username, statusText, location, occupation,
  interestsText, languagesText, visibility, storage, profileBusy, profileStatus,
  avatarInput, avatarStatus, avatarBusy, avatarThumb, ownPosts, when, pickAvatar,
  onAvatar, addLink, removeLink, importSeed, importBusy, importStatus, storyText,
  storiesFeed, loadStories, storyBusy, storyStatus, publishStory, importVaultAccount,
  changeAccountKind, saveProfile, acceptLink, nonce, fetchLicense, saveBusinessCard,
  verifyDomain, exportStorefront,
} = createProfileViewController(props);
</script>

<template>
  <section class="page">
    <header class="page-head">
      <h1>{{ api.t('nav_profile') }}</h1>
    </header>

    <p v-if="state.error" class="error">{{ state.error }}</p>

    <div class="card">
      <h2>{{ api.t('profile_edit') }}</h2>
      <label class="field">
        <span class="muted">{{ api.t('profile_account_kind') }}</span>
        <select :value="state.accountKind || 'person'" class="text-input"
                @change="changeAccountKind($event.target.value)">
          <option value="person">{{ api.t('profile_kind_person') }}</option>
          <option value="organization">{{ api.t('profile_kind_organization') }}</option>
        </select>
      </label>
      <div class="avatar-row">
        <img v-if="avatarThumb" :src="avatarThumb" class="avatar" alt="" />
        <div v-else class="avatar placeholder" aria-hidden="true">?</div>
        <div class="avatar-actions">
          <button type="button" class="ghost" :disabled="avatarBusy" @click="pickAvatar">
            {{ avatarBusy ? api.t('create_encrypting') : api.t('profile_avatar_pick') }}
          </button>
          <button v-if="state.avatarDraft" type="button" class="ghost"
                  @click="api.clearAvatar()">
            {{ api.t('profile_avatar_remove') }}
          </button>
        </div>
        <input ref="avatarInput" type="file" accept="image/*" hidden @change="onAvatar" />
      </div>
      <p v-if="avatarStatus" class="muted">{{ avatarStatus }}</p>
      <label class="field">
        <span class="muted">{{ api.t('profile_name') }}</span>
        <input v-model="name" class="text-input" maxlength="80" autocomplete="off" />
      </label>
      <label class="field">
        <span class="muted">{{ api.t('profile_bio') }}</span>
        <textarea v-model="bio" class="text-input" rows="3" maxlength="500"></textarea>
      </label>
      <label class="field">
        <span class="muted">{{ api.t('profile_username') }}</span>
        <input v-model="username" class="text-input" maxlength="30" autocomplete="off" />
      </label>
      <label class="field">
        <span class="muted">{{ api.t('profile_status') }}</span>
        <input v-model="statusText" class="text-input" maxlength="70" autocomplete="off" />
      </label>
      <label class="field">
        <span class="muted">{{ api.t('profile_location') }}</span>
        <input v-model="location" class="text-input" maxlength="64" autocomplete="off" />
      </label>
      <label class="field">
        <span class="muted">{{ api.t('profile_occupation') }}</span>
        <input v-model="occupation" class="text-input" maxlength="120" autocomplete="off" />
      </label>
      <label class="field">
        <span class="muted">{{ api.t('profile_interests') }}</span>
        <input v-model="interestsText" class="text-input" maxlength="340" autocomplete="off" />
      </label>
      <label class="field">
        <span class="muted">{{ api.t('profile_languages') }}</span>
        <input v-model="languagesText" class="text-input" maxlength="80" autocomplete="off" />
      </label>
      <label class="field">
        <span class="muted">{{ api.t('profile_visibility') }}</span>
        <select v-model="visibility" class="text-input">
          <option value="contacts">{{ api.t('profile_visibility_contacts') }}</option>
          <option value="public">{{ api.t('profile_visibility_public') }}</option>
        </select>
      </label>
      <label class="field">
        <span class="muted">{{ api.t('profile_storage') }}</span>
        <select v-model="storage" class="text-input">
          <option value="device">{{ api.t('profile_storage_device') }}</option>
          <option value="cloud">{{ api.t('profile_storage_cloud') }}</option>
          <option value="mixed">{{ api.t('profile_storage_mixed') }}</option>
        </select>
        <span v-if="storage !== 'device' && !state.licenseActive" class="muted">
          {{ api.t('storage_cloud_requires_plan') }}
        </span>
      </label>
      <div class="links">
        <div v-for="(l, i) in links" :key="i" class="link-row">
          <input v-model="l.label" class="text-input" maxlength="40"
                 :placeholder="api.t('profile_link_label')" />
          <input v-model="l.url" class="text-input" maxlength="2048"
                 :placeholder="api.t('profile_link_url')" />
          <button type="button" class="ghost" :aria-label="api.t('profile_remove_link')"
                  @click="removeLink(i)">×</button>
        </div>
        <button v-if="links.length < 8" type="button" class="ghost" @click="addLink">
          {{ api.t('profile_add_link') }}
        </button>
      </div>
      <button class="primary" :disabled="profileBusy || !name.trim()" @click="saveProfile">
        {{ profileBusy ? api.t('create_encrypting') : api.t('common_save') }}
      </button>
      <p v-if="profileStatus" class="muted">{{ profileStatus }}</p>
      <hr />
      <StoriesSection :api="api" />
      <hr />
      <RoomsSection :api="api" />
      <hr />
      <StickersSection :api="api" />
      <hr />
      <h3>{{ api.t('profile_import_title') }}</h3>
      <p class="muted">{{ api.t('profile_import_hint') }}</p>
      <label class="field">
        <input v-model="importSeed" class="text-input" autocomplete="off" placeholder="seed (64 hex)" />
      </label>
      <button class="ghost" :disabled="importBusy || !importSeed.trim()" @click="importVaultAccount">
        {{ importBusy ? api.t('create_encrypting') : api.t('profile_import_btn') }}
      </button>
      <p v-if="importStatus" class="muted">{{ importStatus }}</p>
      <p class="muted"><a href="https://vault-msg.ru/" target="_blank" rel="noopener">{{ api.t('profile_vault_install') }}</a></p>
    </div>

    <div class="card">
      <h2>{{ api.t('profile_wall') }}</h2>
      <p v-if="!ownPosts.length" class="muted">{{ api.t('profile_wall_empty') }}</p>
      <article v-for="post in ownPosts" :key="post.id" class="wall-post">
        <p class="wall-body">{{ post.post?.post?.body }}</p>
        <time class="muted">{{ when(post.post?.post?.ts) }}</time>
      </article>
    </div>

    <div class="card">
      <h2>{{ api.t('license_title') }}</h2>
      <p class="muted hint">{{ api.t('license_hint') }}</p>
      <p v-if="!state.licenseActive" class="muted hint">
        <a :href="licensePayUrl" target="_blank" rel="noopener">{{ api.t('license_buy_link') }}</a>
      </p>
      <div class="row">
        <span class="muted">{{ api.t('license_status') }}</span>
        <span v-if="state.licenseActive && state.license">
          {{ api.t('license_active') }} {{ when(state.license.paid_until) }}
        </span>
        <span v-else class="muted">{{ api.t('license_inactive') }}</span>
      </div>
      <div v-if="state.license" class="row detail">
        <span class="muted">{{ api.t('license_plan') }}</span>
        <span>{{ state.license.plan }}</span>
      </div>
      <div class="row">
        <input v-model="licenseRelayUrl" class="link-input" placeholder="https://relay.example.org"
               autocomplete="off" spellcheck="false" />
        <button class="btn" :disabled="licenseBusy || !licenseRelayUrl.trim()" @click="fetchLicense">
          {{ licenseBusy ? api.t('create_encrypting') : api.t('license_request') }}
        </button>
      </div>
      <p class="muted hint">{{ api.t('license_request_hint') }}</p>
      <p v-if="licenseStatus" class="muted">{{ licenseStatus }}</p>
    </div>

    <div class="card">
      <h2>{{ api.t('business_title') }}</h2>
      <p class="muted hint">{{ api.t('business_hint') }}</p>
      <div class="row">
        <span class="muted">{{ api.t('business_category') }}</span>
        <select v-model="businessCategory" class="select">
          <option value="cafe">Cafe</option>
          <option value="shop">Shop</option>
          <option value="service">Service</option>
          <option value="workshop">Workshop</option>
        </select>
      </div>
      <div class="row">
        <input v-model="businessPhone" class="link-input" placeholder="Phone" />
      </div>
      <div class="row">
        <input v-model="businessEmail" class="link-input" placeholder="Email" />
      </div>
      <div class="row">
        <input v-model="businessAddress" class="link-input" placeholder="Address" />
      </div>
      <div class="row">
        <input v-model="businessDomain" class="link-input" placeholder="example.org" />
        <button class="btn" :disabled="businessBusy" @click="saveBusinessCard">
          {{ businessBusy ? api.t('create_encrypting') : api.t('business_save') }}
        </button>
      </div>
      <p class="muted hint">{{ api.t('business_domain_hint') }}</p>
      <div class="row">
        <button class="btn secondary" :disabled="businessBusy || !state.businessCard" @click="verifyDomain">
          {{ api.t('business_verify') }}
        </button>
        <span v-if="businessVerified" class="muted">{{ api.t('business_verified') }}</span>
        <button class="btn secondary" :disabled="!state.businessCard" @click="exportStorefront">
          {{ api.t('business_export') }}
        </button>
      </div>
      <p v-if="businessStatus" class="muted">{{ businessStatus }}</p>
    </div>

    <div class="card">
      <div class="row">
        <span class="muted">{{ api.t('profile_account') }}</span>
        <span :class="{ muted: !state.link?.linked }">
          {{ state.link?.linked ? state.link.account_fp : (state.identity?.fp ?? '—') }}
        </span>
      </div>
      <div v-if="state.link?.linked" class="row detail">
        <span class="muted">{{ api.t('profile_encryption_key') }}</span>
        <span class="fp">{{ state.link.encryption_fp }}</span>
      </div>
      <div class="row">
        <input v-model="linkUri" class="link-input" :placeholder="api.t('profile_link_uri')"
               autocomplete="off" spellcheck="false" />
        <button class="btn" @click="acceptLink">{{ api.t('profile_link_action') }}</button>
      </div>
      <p class="muted hint">{{ api.t('profile_link_hint') }}</p>
      <div class="row">
        <span class="muted">{{ api.t('settings_language') }}</span>
        <select class="select" :value="state.locale" @change="api.setLocale($event.target.value)">
          <option v-for="l in locales" :key="l.code" :value="l.code">{{ l.name }}</option>
        </select>
      </div>
      <div class="row">
        <span class="muted">{{ api.t('settings_theme') }}</span>
        <select class="select" :value="state.theme" @change="api.setTheme($event.target.value)">
          <option v-for="id in themes" :key="id" :value="id">{{ themeNames[id].name }}</option>
        </select>
      </div>
    </div>
  </section>
</template>

<style scoped>
.card h2 { font-size: 15px; margin: 0 0 10px; }
.field { display: flex; flex-direction: column; gap: 6px; margin-bottom: 10px; }
.text-input {
  width: 100%;
  box-sizing: border-box;
  padding: 8px 10px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-secondary);
  color: var(--text-primary);
  font: inherit;
}
.wall-post {
  border-top: 1px solid var(--border-subtle);
  padding: 8px 0;
}
.wall-post:first-of-type { border-top: 0; }
.wall-body {
  margin: 0 0 4px;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  line-height: 1.5;
}
.avatar-row { display: flex; align-items: center; gap: 12px; margin-bottom: 12px; }
.avatar {
  width: 64px;
  height: 64px;
  border-radius: 50%;
  object-fit: cover;
  border: 1px solid var(--border-subtle);
  flex: none;
}
.avatar.placeholder {
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--bg-secondary);
  color: var(--text-muted, var(--text-secondary));
  font-size: 20px;
}
.avatar-actions { display: flex; flex-direction: column; gap: 6px; align-items: flex-start; }
.links { display: flex; flex-direction: column; gap: 6px; margin: 10px 0; }
.link-row { display: flex; align-items: center; gap: 6px; }
.link-row .text-input { flex: 1; min-width: 0; }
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
.hint {
  margin: 10px 0 4px;
  line-height: 1.4;
}
.row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 8px 0;
  border-bottom: 1px solid var(--border-subtle);
}
.row:last-child {
  border-bottom: 0;
}
.select {
  padding: 8px 10px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-secondary);
  color: var(--text-primary);
  font: inherit;
}

.link-input{flex:1;min-width:0;padding:8px 10px;border-radius:8px;border:1px solid var(--border-hover,#30363d);background:var(--bg-primary,#0d1117);color:var(--text-primary,#e6edf3);font-size:12px;font-family:monospace}
.row.detail{padding-left:12px;border-left:2px solid var(--border-subtle,#30363d)}
</style>
