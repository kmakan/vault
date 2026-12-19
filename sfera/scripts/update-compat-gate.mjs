// Гейт совместимости обновлений Sfera (магазин/сайт) и сохранности данных.
// Пользователь, установивший Sfera из RuStore/NashStore/Play или с сайта,
// должен обновляться поверх без потери ключа аккаунта, контактов, историй,
// каналов и настроек.
import { readFileSync, existsSync } from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const read = (rel) => readFileSync(path.join(ROOT, rel), 'utf8');
const problems = [];
const check = (ok, msg) => { if (!ok) problems.push(msg); };

const conf = JSON.parse(read('src-tauri/tauri.conf.json'));
const gradle = read('src-tauri/gen/android/app/build.gradle.kts');
const manifest = read('src-tauri/gen/android/app/src/main/AndroidManifest.xml');
const propsPath = 'src-tauri/gen/android/app/tauri.properties';
const props = existsSync(path.join(ROOT, propsPath)) ? read(propsPath) : '';
const aab = read('scripts/build-aab.sh');
const libRs = read('src-tauri/src/lib.rs');

const pkg = conf.identifier;
check(pkg === 'com.vault.sfera', 'tauri.conf identifier изменён: ' + pkg);
check(gradle.includes(`applicationId = "${pkg}"`), 'build.gradle applicationId не совпадает с tauri.conf');
check(gradle.includes(`namespace = "${pkg}"`), 'build.gradle namespace не совпадает с tauri.conf');
check(manifest.includes('${applicationId}'), 'AndroidManifest не использует ${applicationId}');
check(existsSync(path.join(ROOT, 'src-tauri/gen/android/app/src/main/java/com/vault/sfera/MainActivity.kt')), 'Kotlin-пакет com/vault/sfera переименован');

const ver = String(conf.version || '');
const m = ver.match(/^(\d+)\.(\d+)\.(\d+)$/);
check(!!m, 'версия не semver: ' + ver);
if (m) {
  const code = Number(m[1]) * 1_000_000 + Number(m[2]) * 1_000 + Number(m[3]);
  check(props.includes(`tauri.android.versionName=${ver}`), 'tauri.properties versionName не совпадает с tauri.conf');
  check(props.includes(`tauri.android.versionCode=${code}`), `tauri.properties versionCode не равен формуле ${code}`);
  check(gradle.includes('versionCode = tauriProperties.getProperty("tauri.android.versionCode"'), 'build.gradle не берёт versionCode из tauri.properties');
}

// Один release-keystore (sfera-release.keystore, alias sfera) для APK и AAB.
check(aab.includes('sfera-release.keystore'), 'build-aab.sh не использует общий release-keystore');
check(aab.includes('jarsigner') && aab.includes(' sfera '), 'build-aab.sh подписывает не ключом sfera');
check(aab.includes('CN=Sfera'), 'build-aab.sh не проверяет CN=Sfera');

// Данные Sfera (identity.json, blobs, link.json) лежат в стабильном app_data_dir,
// без каталога версии; запуск не стирает identity/settings.
check(/app_data_dir\(\)\.join\(\s*"?identity\.json"?/.test(libRs) || /IDENTITY_FILE[\s\S]{0,80}identity\.json/.test(libRs), 'identity.json не в стабильном app_data_dir');
check(!/app_data_dir\(\)[^\n]*\.join\([^\n]*(version|v\d+\.\d+)/i.test(libRs), 'путь данных зависит от версии');
check(!/remove_file\([^\n]*identity|remove_dir_all\([^\n]*(data_dir|app_data_dir)/.test(libRs), 'запуск удаляет identity/каталог данных');
check(libRs.includes('app_data_dir'), 'lib.rs не использует app_data_dir');

if (problems.length) {
  console.error('✗ sfera update-compat-gate: совместимость обновлений нарушена:');
  for (const p of problems) console.error('  • ' + p);
  process.exit(1);
}
const code = m ? Number(m[1]) * 1_000_000 + Number(m[2]) * 1_000 + Number(m[3]) : '?';
console.log(`✓ sfera update-compat-gate: обновления совместимы (${pkg}, v${ver} → versionCode ${code}, стабильный app_data_dir, единый ключ sfera)`);
