// Гейт совместимости обновлений (сайт ↔ магазины) и сохранности данных.
//
// ЗАЧЕМ. Пользователь, установивший Vault из RuStore/NashStore/Play или с
// сайта, обязан обновляться поверх старой версии без потери контактов,
// настроек, чатов, каналов, ключей и доступа к аккаунту. Это свойство ломается
// не тестом фичи, а сменой applicationId, ключа подписи, versionCode или путей
// хранения — поэтому проверяется на каждом build.
import { readFileSync, existsSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const read = (rel) => readFileSync(path.join(ROOT, rel), 'utf8');
const problems = [];
const check = (ok, msg) => { if (!ok) problems.push(msg); };

const conf = JSON.parse(read('src-tauri/tauri.conf.json'));
const gradle = read('src-tauri/gen/android/app/build.gradle.kts');
const manifest = read('src-tauri/gen/android/app/src/main/AndroidManifest.xml');
const apkScript = read('scripts/build-android-apk.sh');
const propsPath = 'src-tauri/gen/android/app/tauri.properties';
const props = existsSync(path.join(ROOT, propsPath)) ? read(propsPath) : '';
const settings = read('src/components/SettingsPage.vue');
const kotlin = read('src-tauri/gen/android/app/src/main/java/com/vault/vault/VaultForegroundService.kt');
const apiJs = read('src/api.js');

// 1. Идентификатор пакета — один для Android-магазина, сайта и Kotlin-классов.
const pkg = conf.identifier;
check(pkg === 'com.vault.vault', 'tauri.conf identifier изменён: ' + pkg);
check(gradle.includes(`applicationId = "${pkg}"`), 'build.gradle applicationId не совпадает с tauri.conf');
check(gradle.includes(`namespace = "${pkg}"`), 'build.gradle namespace не совпадает с tauri.conf');
check(manifest.includes('${applicationId}'), 'AndroidManifest не использует ${applicationId}');
check(existsSync(path.join(ROOT, 'src-tauri/gen/android/app/src/main/java/com/vault/vault/MainActivity.kt')), 'Kotlin-пакет com/vault/vault переименован');

// 2. Версия/versionCode: монотонный numeric-код из semver (магазин не примет
//    обновление с versionCode <= установленного; сайт — молча оставит старую).
const ver = String(conf.version || '');
const m = ver.match(/^(\d+)\.(\d+)\.(\d+)$/);
check(!!m, 'версия не semver: ' + ver);
if (m) {
  const code = Number(m[1]) * 1_000_000 + Number(m[2]) * 1_000 + Number(m[3]);
  check(props.includes(`tauri.android.versionName=${ver}`), 'tauri.properties versionName не совпадает с tauri.conf');
  check(props.includes(`tauri.android.versionCode=${code}`), `tauri.properties versionCode не равен формуле ${code}`);
  check(gradle.includes('versionCode = tauriProperties.getProperty("tauri.android.versionCode"'), 'build.gradle не берёт versionCode из tauri.properties');
}

// 3. Подпись: один release-keystore на APK (сайт/RuStore/NashStore) и AAB (Play).
check(/export VAULT_KEYSTORE="\$HOME\/\.local\/share\/vault\/vault-release\.keystore"/.test(apkScript), 'build-android-apk.sh не задаёт единый release-keystore');
check((apkScript.match(/export VAULT_KEYSTORE=/g) || []).length === 1, 'в build-android-apk.sh несколько VAULT_KEYSTORE');
check(apkScript.includes('apk)') && apkScript.includes('aab)'), 'сборка APK и AAB должна идти через общий скрипт');
const signingBlock = (gradle.match(/signingConfigs\s*\{[\s\S]*?\n\s*\}/) || [''])[0];
check(
  /VAULT_KEYSTORE/.test(gradle) && /releaseKeystore/.test(gradle) && /storeFile = file\(releaseKeystore\)/.test(signingBlock),
  'release signingConfig не читает VAULT_KEYSTORE'
);
check(
  /signingConfig = signingConfigs\.getByName\("release"\)/.test(gradle) ||
  /signingConfigs\.findByName\("release"\)\?\.let \{ signingConfig = it \}/.test(gradle),
  'release buildType не подписывается release-ключом'
);

// 4. Обновление из магазина: Android-кнопка «Обновить» ведёт в market-карточку
//    пакета, а не на скачивание APK; если market не обработан — веб-каталог RuStore.
check(settings.includes(`market://details?id=${pkg}`), 'SettingsPage Android-обновление не ведёт в магазин');
check(kotlin.includes('rustore.ru/catalog/app/'), 'Kotlin openUrlCompat не имеет запасного пути в каталог RuStore');

// 5. Сохранность данных и входа:
//    * провал авто-входа НЕ удаляет сохранённые креды (удаление — только logout/duress/deleteAccount);
//    * данные лежат в стабильном app_data_dir, без каталога версии;
//    * wipe-функции вызываются только явными действиями (duress/delete account).
const restRaw = apiJs.slice(apiJs.indexOf('async restoreSession()'), apiJs.indexOf('async logout()'));
const rest = restRaw.replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/.*$/gm, '');
check(rest.includes('vault_classify_login_failure'), 'restoreSession не классифицирует отказ через ядро');
check(!/\bdelete_credentials\s*\(|invoke\(['"]delete_credentials['"]\)/.test(rest), 'restoreSession удаляет сохранённые креды при отказе входа');
const libRs = read('src-tauri/src/lib.rs');
const sqliteRs = read('src-tauri/src/storage/sqlite.rs');
check(libRs.includes('open_db') || sqliteRs.includes('pub fn open'), 'нет открытия vault.db');
check(/\.join\("com\.vault\.vault"\)[\s\S]{0,80}vault\.db|app_data_dir\(\)[\s\S]{0,160}vault\.db/.test(sqliteRs + '\n' + libRs), 'vault.db не лежит в стабильном app-data пути');
check(!/vault\.db[^\n]*(version|v\d+\.\d+)/i.test(sqliteRs + '\n' + libRs), 'путь vault.db зависит от версии');

if (problems.length) {
  console.error('✗ update-compat-gate: совместимость обновлений нарушена:');
  for (const p of problems) console.error('  • ' + p);
  process.exit(1);
}
console.log(`✓ update-compat-gate: обновления сайт↔магазины совместимы (${pkg}, v${ver} → versionCode ${Number(m[1]) * 1_000_000 + Number(m[2]) * 1_000 + Number(m[3])}, единый release-ключ, данные/креды не стираются)`);
