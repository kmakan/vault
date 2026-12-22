// Контроллер экрана профиля Sfera: форма, лицензия, бизнес-карточка, истории.
// Подписи/правила/валидация остаются в Rust; здесь только оркестрация UI.
import { computed, ref, watch } from 'vue';
import { availableLocales } from '../locales/index.js';
import { THEMES } from '../themes/index.js';

export function createProfileViewController(props) {
// Профиль: идентичность из Rust, переключение языка и темы. Платные
// возможности и организации появятся здесь же, отдельной вкладки не будет.


const locales = availableLocales();
const themes = Object.keys(THEMES);
// Имена тем нужны шаблону: без них ProfileView падал на THEMES[id] и вкладка «Профиль» оставалась пустой.
const themeNames = THEMES;
const linkUri = ref('');
const licenseBusy = ref(false);
const licenseStatus = ref('');
// Релей проекта — значение по умолчанию; человек может заменить своим.
const licenseRelayUrl = ref('https://vault-msg.ru');
const licensePayUrl = 'https://vault-msg.ru/pay.html';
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

  return {
    locales,
    themes,
    themeNames,
    linkUri,
    licenseBusy,
    licenseStatus,
    licenseRelayUrl,
    licensePayUrl,
    businessBusy,
    businessStatus,
    businessCategory,
    businessDomain,
    businessPhone,
    businessEmail,
    businessAddress,
    businessCatalog,
    businessHours,
    businessLinks,
    businessVerified,
    name,
    bio,
    links,
    username,
    statusText,
    location,
    occupation,
    interestsText,
    languagesText,
    visibility,
    storage,
    profileBusy,
    profileStatus,
    avatarInput,
    avatarStatus,
    avatarBusy,
    avatarThumb,
    ownPosts,
    when,
    pickAvatar,
    onAvatar,
    addLink,
    removeLink,
    importSeed,
    importBusy,
    importStatus,
    storyText,
    storiesFeed,
    loadStories,
    storyBusy,
    storyStatus,
    publishStory,
    importVaultAccount,
    changeAccountKind,
    saveProfile,
    acceptLink,
    nonce,
    fetchLicense,
    saveBusinessCard,
    verifyDomain,
    exportStorefront
  };
}
