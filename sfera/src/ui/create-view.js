// Контроллер экрана создания поста Sfera: форма, вложения, сфера, публикация.
import { computed, ref, watch } from 'vue';

export function createCreateViewController(props) {
// Создание поста: форма и один вызов. Адресат приходит из Rust готовым
// `PostAudience`, UI его не собирает и не пересчитывает (ADR-006 §9.3).


// Вкладки монтируются заново: текст держится в состоянии приложения.
const body = ref(props.state.draft ?? '');
watch(body, (value) => props.api.setDraft(value));
const audienceId = ref('');
const busy = ref(false);
const status = ref('');
const attachInput = ref(null);
const attachStatus = ref('');
const attachBusy = ref(false);
const sphereName = ref('');
const sphereMembers = ref([]);
const sphereBusy = ref(false);
const sphereStatus = ref('');

// Вложение шифруется и попадает в общий список загрузок; публикация берёт
// его оттуда. Ключ и тип файла остаются в Rust.
async function onAttach(event) {
  const file = event.target.files?.[0];
  if (!file || attachBusy.value) return;
  attachBusy.value = true;
  attachStatus.value = '';
  try {
    const result = await props.api.uploadFile(file);
    attachStatus.value = props.api.t('storage_uploaded', {
      name: file.name, kind: result.kind, size: result.size,
    });
  } catch (e) {
    attachStatus.value = props.api.t('storage_upload_fail') + ': ' + (e?.message ?? e);
  } finally {
    attachBusy.value = false;
    if (attachInput.value) attachInput.value.value = '';
  }
}

function removeUpload(index) {
  props.state.uploads.splice(index, 1);
}

async function createSphere() {
  if (sphereBusy.value || !sphereName.value.trim()) return;
  sphereBusy.value = true;
  sphereStatus.value = '';
  try {
    const id = sphereName.value.trim();
    await props.api.createAudience({ id, members: sphereMembers.value });
    // Созданную сферу выбираем явно: публикация без выбора по-прежнему
    // недоступна.
    audienceId.value = id;
    sphereName.value = '';
    sphereMembers.value = [];
    sphereStatus.value = props.api.t('create_sphere_created');
  } catch (e) {
    sphereStatus.value = String(e?.message ?? e);
  } finally {
    sphereBusy.value = false;
  }
}

// Аудитория — явный выбор человека. Молча взять первую сферу нельзя:
// пост ушёл бы не тем людям (продукт §3.3, «дефолт — пусто»).
const selected = computed(
  () => props.state.audiences.find((a) => a.id === audienceId.value) ?? null,
);

async function submit() {
  if (busy.value) return;
  busy.value = true;
  status.value = '';
  try {
    if (props.state.uploads.length) {
      await props.api.publishWithMedia({ body: body.value, audience: selected.value });
    } else {
      await props.api.publish({ body: body.value, audience: selected.value });
    }
    body.value = '';
    status.value = props.api.t('create_published');
  } catch (e) {
    status.value = String(e?.message ?? e);
  } finally {
    busy.value = false;
  }
}

  return {
    body,
    audienceId,
    busy,
    status,
    attachInput,
    attachStatus,
    attachBusy,
    sphereName,
    sphereMembers,
    sphereBusy,
    sphereStatus,
    onAttach,
    removeUpload,
    createSphere,
    selected,
    submit
  };
}
