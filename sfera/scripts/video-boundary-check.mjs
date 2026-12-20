// Гейт модульной границы видео-фичи.
//
// Видео-крейты (video-*) не должны зависеть от чужих фич Sfera
// (лента/посты/профиль/контакты/FFI-композиция): только другие video-*,
// storage-* и общие крипто/модельные крейты. UI видео-раздела не импортирует
// другие фичи/экраны — только свой контроллер и Vue.
import { readdirSync, readFileSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..');
const cratesDir = join(root, 'crates');
const ALLOWED_SOCIAL = new Set([
  'social-model',
  'social-rights',
  'social-keys',
  'social-delivery',
  'social-media',
]);

function fail(msg) {
  console.error(`FAIL: видео-граница нарушена — ${msg}`);
  process.exit(1);
}

function pathDeps(file) {
  const text = readFileSync(file, 'utf8');
  const deps = [];
  let inDeps = false;
  for (const line of text.split('\n')) {
    const trimmed = line.trim();
    if (trimmed.startsWith('[')) {
      inDeps = /^\[(dependencies|dev-dependencies)\]$/.test(trimmed);
      continue;
    }
    if (!inDeps) continue;
    const m = trimmed.match(/^([A-Za-z0-9_-]+)\s*=\s*\{[^}]*\bpath\s*=/);
    if (m) deps.push(m[1]);
  }
  return deps;
}

let checkedCrates = 0;
for (const entry of readdirSync(cratesDir, { withFileTypes: true })) {
  if (!entry.isDirectory() || !entry.name.startsWith('video-')) continue;
  const cargo = join(cratesDir, entry.name, 'Cargo.toml');
  if (!existsSync(cargo)) continue;
  checkedCrates += 1;
  for (const dep of pathDeps(cargo)) {
    if (dep.startsWith('video-') || dep.startsWith('storage-')) continue;
    if (dep.startsWith('social-') && ALLOWED_SOCIAL.has(dep)) continue;
    fail(`крейт ${entry.name} зависит от ${dep} (разрешены только video-*, storage-*, ${[...ALLOWED_SOCIAL].join('/')})`);
  }
}

const vue = readFileSync(join(root, 'src/components/VideoSection.vue'), 'utf8');
const playerVue = readFileSync(join(root, 'src/components/VideoPlayer.vue'), 'utf8');
const script = vue.slice(0, vue.indexOf('</script>'));
const vueImports = [...script.matchAll(/from\s+['"]([^'"]+)['"]/g)].map((m) => m[1]);
const allowedVue = new Set(['vue', '../ui/video-section.js', './VideoPlayer.vue']);
for (const imp of vueImports) {
  if (!allowedVue.has(imp)) fail(`VideoSection.vue импортирует ${imp}`);
}

for (const imp of [...playerVue.matchAll(/from\s+['"]([^'"]+)['"]/g)].map((m) => m[1])) {
  if (imp !== '../ui/video-player.js') fail(`VideoPlayer.vue импортирует ${imp}`);
}
const ctrl = readFileSync(join(root, 'src/ui/video-section.js'), 'utf8');
const ctrlImports = [...ctrl.matchAll(/from\s+['"]([^'"]+)['"]/g)].map((m) => m[1]);
for (const imp of ctrlImports) {
  if (imp !== 'vue') fail(`video-section.js импортирует ${imp}`);
}
const playerJs = readFileSync(join(root, 'src/ui/video-player.js'), 'utf8');
for (const imp of [...playerJs.matchAll(/from\s+['"]([^'"]+)['"]/g)].map((m) => m[1])) {
  if (imp !== 'vue') fail(`video-player.js импортирует ${imp}`);
}

console.log(`OK: видео-граница — ${checkedCrates} крейтов и 2 UI-модуля изолированы`);
