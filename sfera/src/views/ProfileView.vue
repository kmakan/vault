<script setup>
// Профиль: идентичность из Rust, переключение языка и темы. Платные
// возможности и организации появятся здесь же, отдельной вкладки не будет.
import { computed, ref, watch } from 'vue';
import { availableLocales } from '../locales/index.js';
import { THEMES } from '../themes/index.js';

const props = defineProps({ state: Object, api: Object });

const locales = availableLocales();
const themes = Object.keys(THEMES);
const linkUri = ref('');
const licenseBusy = ref(false);
const licenseStatus = ref('');
const licenseRelayUrl = ref('');
const businessBusy = ref(false);
const businessStatus = ref('');
const businessCategory = ref('cafe');
const businessDomain = ref('');
const businessPhone = ref('');
const businessEmail = ref('');
const businessAddress = ref('');
const businessCatalog = ref([]);
const businessHours = ref([]);
const businessLinks = ref([]);
const businessVerified = ref(false);
const name = ref('');
const bio = ref('');
const links = ref([]);
// Широкий профиль v2: заполняет человек, ничего не обязательно.
const username = ref('');
const statusText = ref('');
const location = ref('');
const occupation = ref('');
const interestsText = ref('');
const languagesText = ref('');
const visibility = ref('contacts');
const storage = ref('device');
const profileBusy = ref(false);
const profileStatus = ref('');
const avatarInput = ref(null);
const avatarStatus = ref('');
const avatarBusy = ref(false);

// Превью аватара — миниатюра из каталога Rust; сам файл не читается.
const avatarThumb = computed(() => {
  const id = props.state.avatarDraft?.blob_id;
  return id ? props.state.thumbs[id] ?? '' : '';
});

// Стена — свои посты из ленты. Признак «мой» считает Rust (`is_mine`).
const ownPosts = computed(() => (props.state.feed ?? []).filter((e) => e.is_mine === true));

function when(ts) {
  return ts ? new Date(ts * 1000).toLocaleString() : '';
}

function pickAvatar() {
  avatarInput.value?.click();
}

async function onAvatar(event) {
  const file = event.target.files?.[0];
  event.target.value = '';
  if (!file || avatarBusy.value) return;
  avatarBusy.value = true;
  avatarStatus.value = '';
  try {
    await props.api.uploadAvatar(file);
  } catch (e) {
    avatarStatus.value = props.api.t('profile_avatar_fail') + ': ' + (e?.message ?? e);
  } finally {
    avatarBusy.value = false;
  }
}

// Форма заполняется из подписанного профиля, который пришёл из Rust.
watch(
  () => props.state.myProfile,
  (p) => {
    const profile = p?.profile;
    if (!profile) return;
    name.value = profile.display_name ?? '';
    bio.value = profile.bio ?? '';
    links.value = (profile.links ?? []).map((l) => ({ label: l.label, url: l.url }));
    const v2 = p?.profile_v2?.profile;
    username.value = v2?.username ?? '';
    statusText.value = v2?.status ?? '';
    location.value = v2?.location ?? '';
    occupation.value = v2?.occupation ?? '';
    interestsText.value = (v2?.interests ?? []).join(', ');
    languagesText.value = (v2?.languages ?? []).join(', ');
    visibility.value = v2?.visibility ?? 'contacts';
    storage.value = v2?.storage ?? 'device';
  },
  { immediate: true },
);

function addLink() {
  if (links.value.length >= 8) return;
  links.value.push({ label: '', url: '' });
}

function removeLink(index) {
  links.value.splice(index, 1);
}

const importSeed = ref('');
const importBusy = ref(false);
const importStatus = ref('');
const storyText = ref('');
const storiesFeed = ref([]);
async function loadStories() {
  try { storiesFeed.value = (await props.api.storiesFeed()) ?? []; } catch { storiesFeed.value = []; }
}

const storyBusy = ref(false);
const storyStatus = ref('');
async function publishStory() {
  if (storyBusy.value || !storyText.value.trim()) return;
  storyBusy.value = true; storyStatus.value = '';
  try {
    const res = await props.api.publishStory(storyText.value);
    storyText.value = '';
    storyStatus.value = props.api.t('profile_story_published') + ' (' + (res?.sealed ?? 0) + ')';
    await loadStories();
  } catch (e) {
    storyStatus.value = props.api.t('profile_story_fail') + ': ' + (e?.message ?? e);
  }
  storyBusy.value = false;
}

async function importVaultAccount() {
  if (importBusy.value) return;
  importBusy.value = true;
  importStatus.value = '';
  try {
    await props.api.importAccountSeed(importSeed.value);
  } catch (e) {
    importStatus.value = props.api.t('profile_import_fail') + ': ' + (e?.message ?? e);
    importBusy.value = false;
  }
}

async function changeAccountKind(kind) {
  try {
    await props.api.setAccountKind(kind);
    // Бизнес-аккаунт обязан быть открытым (правило проверяет Rust при сохранении).
    if (kind === 'organization') visibility.value = 'public';
  } catch (e) {
    profileStatus.value = props.api.t('profile_save_fail') + ': ' + (e?.message ?? e);
  }
}

async function saveProfile() {
  if (profileBusy.value) return;
  // Облачная копия контента — платная опция Sfera Storage (лицензия pro/business).
  if (storage.value !== 'device' && !props.state.licenseActive) {
    profileStatus.value = props.api.t('storage_cloud_requires_plan');
    return;
  }
  profileBusy.value = true;
  profileStatus.value = '';
  try {
    // Пустые строки ссылок не отправляем: валидация формы — в Rust.
    const clean = links.value
      .map((l) => ({ label: l.label.trim(), url: l.url.trim() }))
      .filter((l) => l.label || l.url);
    // Пустые новые поля не отправляем: если все пусты — Rust идёт путём v1.
    const split = (s) => s.split(',').map((x) => x.trim()).filter(Boolean);
    const extra = {};
    if (username.value.trim()) extra.username = username.value.trim();
    if (statusText.value.trim()) extra.status = statusText.value.trim();
    if (location.value.trim()) extra.location = location.value.trim();
    if (occupation.value.trim()) extra.occupation = occupation.value.trim();
    if (split(interestsText.value).length) extra.interests = split(interestsText.value);
    if (split(languagesText.value).length) extra.languages = split(languagesText.value);
    if (visibility.value !== 'contacts') extra.visibility = visibility.value;
    if (storage.value !== 'device') extra.storage = storage.value;
    await props.api.saveProfile({ displayName: name.value, bio: bio.value, links: clean, extra });
    profileStatus.value = props.api.t('profile_saved');
  } catch (e) {
    profileStatus.value = props.api.t('profile_save_fail') + ': ' + (e?.message ?? e);
  } finally {
    profileBusy.value = false;
  }
}

async function acceptLink() {
  if (!linkUri.value.trim()) return;
  await props.api.acceptLink(linkUri.value.trim());
  linkUri.value = '';
}

function nonce() {
  return `n-${Date.now()}-${Math.random().toString(16).slice(2, 10)}`;
}

async function fetchLicense() {
  if (licenseBusy.value) return;
  licenseBusy.value = true;
  licenseStatus.value = '';
  try {
    const url = licenseRelayUrl.value.trim();
    if (!url) throw new Error('relay URL required');
    const ts = Math.floor(Date.now() / 1000);
    const grant = await props.api.fetchLicense(url, ts, nonce());
    licenseStatus.value = props.api.t('license_grant_ok')
      .replace('{plan}', grant.plan)
      .replace('{until}', when(grant.paid_until));
  } catch (e) {
    licenseStatus.value = props.api.t('license_grant_fail') + ': ' + (e?.message ?? e);
  } finally {
    licenseBusy.value = false;
  }
}

async function saveBusinessCard() {
  if (businessBusy.value) return;
  businessBusy.value = true;
  businessStatus.value = '';
  try {
    const ts = Math.floor(Date.now() / 1000);
    const contacts = {
      phone: businessPhone.value.trim() || null,
      email: businessEmail.value.trim() || null,
      address: businessAddress.value.trim() || null,
    };
    const card = await props.api.setBusinessCard(
      businessCategory.value,
      businessHours.value,
      contacts,
      businessCatalog.value,
      businessLinks.value,
      businessDomain.value.trim() || null,
      ts,
    );
    businessStatus.value = props.api.t('business_saved');
    businessVerified.value = false;
  } catch (e) {
    businessStatus.value = props.api.t('license_grant_fail') + ': ' + (e?.message ?? e);
  } finally {
    businessBusy.value = false;
  }
}

async function verifyDomain() {
  if (businessBusy.value) return;
  businessBusy.value = true;
  try {
    const txt = await props.api.businessExpectedTxt();
    if (!txt) {
      businessStatus.value = 'no business card';
      return;
    }
    // DoH-запрос делается оболочкой (src-tauri), здесь только вызов.
    const verified = await props.api.verifyBusinessDomain(txt);
    businessVerified.value = verified;
    businessStatus.value = verified
      ? props.api.t('business_verified')
      : props.api.t('business_not_verified');
  } catch (e) {
    businessStatus.value = props.api.t('license_grant_fail') + ': ' + (e?.message ?? e);
  } finally {
    businessBusy.value = false;
  }
}

async function exportStorefront() {
  const ts = Math.floor(Date.now() / 1000);
  const json = await props.api.exportStorefront(ts);
  const blob = new Blob([json], { type: 'application/json' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = `storefront-${ts}.json`;
  a.click();
  URL.revokeObjectURL(url);
}
import StoriesSection from '../components/StoriesSection.vue';
import RoomsSection from '../components/RoomsSection.vue';
import StickersSection from '../components/StickersSection.vue';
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
          <option v-for="id in themes" :key="id" :value="id">{{ THEMES[id].name }}</option>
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
