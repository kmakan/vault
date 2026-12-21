// Контроллер экрана хранилища Sfera: загрузка и предпросмотр файлов.
import { ref } from 'vue';

export function createStorageViewController(props) {
// Хранилище: возможности провайдера приходят из `social_store_caps`.
// Файл шифруется в Rust до записи; UI не видит ключ и не знает формата блоба.

const fileInput = ref(null);
const uploadStatus = ref('');
const previewStatus = ref('');
const busy = ref(false);
const payUrl = 'https://vault-msg.ru/pay.html';
function paidUntil(ts) {
  return ts ? new Date(ts * 1000).toLocaleString() : '';
}

async function onFile(event) {
  const file = event.target.files?.[0];
  if (!file || busy.value) return;
  busy.value = true;
  uploadStatus.value = '';
  try {
    const result = await props.api.uploadFile(file);
    uploadStatus.value = props.api.t('storage_uploaded', {
      name: file.name, kind: result.kind, size: result.size,
    });
  } catch (e) {
    uploadStatus.value = props.api.t('storage_upload_fail') + ': ' + (e?.message ?? e);
  } finally {
    busy.value = false;
    if (fileInput.value) fileInput.value.value = '';
  }
}

// Открытие файла: расшифровка и ключ — в Rust; здесь только запрос и
// показ результата. Ошибка (в том числе «слишком большой») — честно.
async function openPreview(blobId) {
  previewStatus.value = '';
  try {
    await props.api.openFile(blobId);
  } catch (e) {
    previewStatus.value = props.api.t('storage_preview_fail') + ': ' + (e?.message ?? e);
  }
}

// Локальный диск не имеет квоты и отдаёт u64::MAX — это «без ограничения»,
// а не число мегабайт. Квоты облачных провайдеров приходят реальными.
function quota(bytes) {
  if (!bytes || bytes >= Number.MAX_SAFE_INTEGER) return props.api.t('storage_unlimited');
  const gb = bytes / 1024 ** 3;
  return gb >= 1 ? `${Math.round(gb)} GB` : `${Math.round(bytes / 1024 ** 2)} MB`;
}

  return {
    fileInput,
    uploadStatus,
    previewStatus,
    busy,
    onFile,
    openPreview,
    quota,
    payUrl,
    paidUntil
  };
}
