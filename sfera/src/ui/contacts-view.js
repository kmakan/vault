// Контроллер экрана контактов Sfera: присутствие, роли, сферы, приглашения.
// Правила/подписи/ключи остаются в Rust; здесь только оркестрация UI.
import { ref, computed, reactive, onMounted, onUnmounted, watch } from 'vue';

export function createContactsViewController(props) {
// Контакты: состав и состояние приходят из `social-contacts`.


// Presence по отпечатку: { online, presence } из Rust (TTL считает Rust).
const presence = reactive({});
async function refreshPresence(fp) {
  try {
    presence[fp] = await props.api.presenceOf(fp, Date.now());
  } catch {
    presence[fp] = { online: false, presence: null };
  }
}
function presenceLabel(fp) {
  const p = presence[fp];
  if (!p) return '';
  return p.online ? props.api.t('account_online') : props.api.t('account_offline');
}
// Контент живёт только на устройстве (device|mixed) и узел офлайн →
// показываем сообщение вместо пустой стены (account_content_unavailable).
function isOfflineDevice(fp) {
  const p = presence[fp];
  if (!p || p.online) return false;
  const st = props.state.contactProfiles?.[fp]?.profile_v2?.profile?.storage;
  if (!st) return false;
  return st === 'device' || st === 'mixed';
}
function refreshAllPresence() {
  for (const c of props.state.contacts ?? []) refreshPresence(c.fp);
}
let presenceTimer = null;
onMounted(() => {
  refreshAllPresence();
  // Статус «в сети» протухает по TTL (180 с) — обновляем раз в минуту.
  presenceTimer = setInterval(refreshAllPresence, 60000);
  if (presenceTimer?.unref) presenceTimer.unref();
});
onUnmounted(() => { if (presenceTimer) clearInterval(presenceTimer); });
// Состав контактов изменился — сразу спросить статусы новых.
watch(() => (props.state.contacts ?? []).length, refreshAllPresence);
const inviteText = ref('');
const inviteStatus = ref('');
const inviteOut = ref(null);
const inviteCreateStatus = ref('');
const inviteCreateBusy = ref(false)
const requestInvite = ref('');
const requestMessage = ref('');
const requestOut = ref('');
const inviteShare = computed(() => (inviteOut.value
  ? JSON.stringify({
      v: 1,
      code: inviteOut.value.code,
      owner_fp: inviteOut.value.owner_fp,
      expires_at: inviteOut.value.expires_at,
    })
  : ''));
const requestStatus = ref('');
const requestBusy = ref(false);;
const busy = ref(false);
const editing = ref('');
const draft = ref([]);
const sphereBusy = ref(false);
const sphereStatus = ref('');
const roleBusy = ref('');
const roleStatus = ref({ fp: '', text: '' });
const inboxBusy = ref(false);
const inboxStatus = ref('');
const receivedSummary = computed(() => {
  const r = props.state.receiveReport;
  if (!r) return '';
  const hasEvents = (r.profiles + r.comments + r.reactions) > 0;
  return props.api.t(hasEvents ? 'contacts_receive_report' : 'contacts_receive_empty', {
    profiles: r.profiles, comments: r.comments, reactions: r.reactions, rejected: r.rejected,
  });
});
const deliverySummary = computed(() => {
  const s = props.state.sync;
  return s ? props.api.t('contacts_delivery_report', {
    pending: s.pending, sent: s.sent, failed: s.failed,
  }) : '';
});

async function receiveInbox() {
  if (inboxBusy.value) return;
  inboxBusy.value = true;
  inboxStatus.value = '';
  try {
    await props.api.receiveInbox();
    inboxStatus.value = receivedSummary.value;
  } catch (e) {
    inboxStatus.value = props.api.t('contacts_receive_fail') + ': ' + (e?.message ?? e);
  } finally {
    inboxBusy.value = false;
  }
}

function profileOf(fp) { return props.state.contactProfiles?.[fp]?.profile ?? null; }

// Бейдж «Открытый»: visibility из широкого профиля v2 (ProfileV2),
// пришедшего рядом с v1 в ответе social_profile. Форма v1 не менялась.
function isPublicAccount(fp) {
  const v2 = props.state.contactProfiles?.[fp]?.profile_v2?.profile;
  return !!v2 && v2.visibility === 'public';
}
function avatarOf(fp) { return props.state.contactAvatars?.[fp] ?? ''; }

// Значения ролей и права приходят из Rust; UI только подставляет подписи.
function roleLabel(value) {
  return props.api.t('contact_role_' + value);
}

function stateLabel(value) {
  return props.api.t('contact_state_' + value);
}

function roleHint(value) {
  const opt = (props.state.roleOptions ?? []).find((o) => o.value === value);
  if (!opt) return '';
  const parts = [];
  if (opt.can_view_media) parts.push(props.api.t('contact_right_media'));
  if (opt.can_react) parts.push(props.api.t('contact_right_react'));
  if (opt.can_view_history) parts.push(props.api.t('contact_right_history'));
  if (opt.can_request_chat) parts.push(props.api.t('contact_right_chat'));
  parts.push(
    props.api.t('contact_right_profile', {
      v: props.api.t('contact_profile_' + opt.profile),
    }),
  );
  return parts.join(' · ');
}

async function onRole(fp, value) {
  if (roleBusy.value) return;
  roleBusy.value = fp;
  roleStatus.value = { fp, text: '' };
  try {
    await props.api.setContactRole(fp, value);
    roleStatus.value = { fp, text: props.api.t('contacts_role_saved') };
  } catch (e) {
    roleStatus.value = {
      fp,
      text: props.api.t('contacts_role_save_fail') + ': ' + (e?.message ?? e),
    };
  } finally {
    roleBusy.value = '';
  }
}

function membersOf(id) {
  return props.state.audienceMembers?.[id]?.members ?? [];
}

// Сферы контакта считаем по фактическому составу сфер, а не по полю записи
// контакта: после правки состава оно может отставать.
function contactSpheres(fp) {
  return (props.state.audiences ?? [])
    .filter((a) => membersOf(a.id).includes(fp))
    .map((a) => a.id);
}

// Состав сферы меняется целиком; эпоху и ключ ротирует Rust.
async function toggleEdit(id) {
  sphereStatus.value = '';
  if (editing.value === id) {
    editing.value = '';
    return;
  }
  await props.api.loadAudienceMembers(id);
  draft.value = [...membersOf(id)];
  editing.value = id;
}

async function saveMembers(id) {
  if (sphereBusy.value) return;
  sphereBusy.value = true;
  sphereStatus.value = '';
  try {
    await props.api.setAudienceMembers({ id, members: draft.value });
    sphereStatus.value = props.api.t('contacts_sphere_saved');
    editing.value = '';
  } catch (e) {
    sphereStatus.value = props.api.t('contacts_sphere_save_fail') + ': ' + (e?.message ?? e);
  } finally {
    sphereBusy.value = false;
  }
}

// Приглашение создаёт Rust: JS приносит только энтропию, код и отпечаток
// считает ядро — идентичность не изобретается в интерфейсе.
async function createInvite() {
  if (inviteCreateBusy.value) return;
  inviteCreateBusy.value = true;
  inviteCreateStatus.value = '';
  inviteOut.value = null;
  try {
    inviteOut.value = await props.api.createInvite({ expiresAt: 0 });
  } catch (e) {
    inviteCreateStatus.value = props.api.t('contacts_invite_create_fail') + ': ' + (e?.message ?? e);
  } finally {
    inviteCreateBusy.value = false;
  }
}

async function buildRequest() {
  if (requestBusy.value || !requestInvite.value.trim()) return;
  requestBusy.value = true;
  requestStatus.value = '';
  requestOut.value = '';
  try {
    // Приглашение — JSON, который прислал владелец; отпечаток и код берём из
    // него, а не из полей формы: так нельзя «подставить» чужой отпечаток.
    const invite = JSON.parse(requestInvite.value.trim());
    const built = await props.api.buildContactRequest({
      invite: invite.code,
      toFp: invite.owner_fp,
      message: requestMessage.value,
    });
    requestOut.value = built.json;
    requestStatus.value = props.api.t('contacts_request_done');
  } catch (e) {
    requestStatus.value = props.api.t('contacts_request_fail') + ': ' + (e?.message ?? e);
  } finally {
    requestBusy.value = false;
  }
}

async function acceptInvite() {
  if (busy.value || !inviteText.value.trim()) return;
  busy.value = true;
  inviteStatus.value = '';
  try {
    // QR/файл несёт готовую заявку; разбор и дедуп — в Rust.
    const request = JSON.parse(inviteText.value.trim());
    const accepted = await props.api.acceptInvite(request);
    inviteStatus.value = accepted
      ? props.api.t('contacts_invite_accepted')
      : props.api.t('contacts_invite_duplicate');
    inviteText.value = '';
  } catch (e) {
    inviteStatus.value = props.api.t('contacts_invite_bad') + ': ' + (e?.message ?? e);
  } finally {
    busy.value = false;
  }
}

  return {
    presence,
    refreshPresence,
    presenceLabel,
    isOfflineDevice,
    refreshAllPresence,
    inviteText,
    inviteStatus,
    inviteOut,
    inviteCreateStatus,
    inviteCreateBusy,
    requestInvite,
    requestMessage,
    requestOut,
    inviteShare,
    requestStatus,
    requestBusy,
    busy,
    editing,
    draft,
    sphereBusy,
    sphereStatus,
    roleBusy,
    roleStatus,
    inboxBusy,
    inboxStatus,
    receivedSummary,
    deliverySummary,
    receiveInbox,
    profileOf,
    isPublicAccount,
    avatarOf,
    roleLabel,
    stateLabel,
    roleHint,
    onRole,
    membersOf,
    contactSpheres,
    toggleEdit,
    saveMembers,
    createInvite,
    buildRequest,
    acceptInvite
  };
}
