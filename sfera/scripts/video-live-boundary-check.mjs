// Гейт изоляции фичи «эфиры» (video-live) — план docs/design/video-streaming.md §2/§5.4.
//
// Проверяет ФАКТИЧЕСКИЕ зависимости, а не обещания:
// 1) крейты video-live* зависят только от своих (video-live*), storage-api и
//    общих контрактных крейтов (social-model/social-keys/social-delivery);
//    никаких VOD-крейтов (video-policy, video-store, ...) и комнат;
// 2) исходники video-live* и social-ffi/src/video_live.rs не упоминают
//    внутренности VOD/комнат и не трогают существующие файлы состояния;
// 3) JS-модули эфира не импортируют VOD-плеер/секцию и другие фичи — только
//    vue, свой мост и свои модули;
// 4) релейный модуль video_live.rs не использует room_sfu и file-state релея,
//    а его маршруты живут в namespace /relay/live/.
//
// Запуск: node scripts/video-live-boundary-check.mjs [--selftest]
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const DEFAULT_ROOT = join(here, '..');

const LIVE_SOCIAL_ALLOWED = new Set([
  'social-model',
  'social-keys',
  'social-delivery',
  'social-rights',
]);
const FORBIDDEN_CRATE_PREFIXES = [
  'video-live', // разрешены только как свои (см. live prefix)
];
const VOD_CRATES = new Set([
  'video-policy', 'video-manifest', 'video-grant', 'video-issue',
  'video-transcode', 'video-runner', 'video-pipeline', 'video-delivery',
  'video-store', 'video-inbox', 'video-storage', 'video-sku',
  'video-moderation', 'video-replica',
]);
const FORBIDDEN_SYMBOLS = [
  ['video_policy::', 'VOD video-policy'],
  ['video_manifest::', 'VOD video-manifest'],
  ['video_grant::', 'VOD video-grant'],
  ['video_issue::', 'VOD video-issue'],
  ['video_transcode::', 'VOD video-transcode'],
  ['video_runner::', 'VOD video-runner'],
  ['video_pipeline::', 'VOD video-pipeline'],
  ['video_delivery::', 'VOD video-delivery'],
  ['video_store::', 'VOD video-store'],
  ['video_inbox::', 'VOD video-inbox'],
  ['video_storage::', 'VOD video-storage'],
  ['video_sku::', 'VOD video-sku'],
  ['video_moderation::', 'VOD video-moderation'],
  ['video_replica::', 'VOD video-replica'],
  ['room_audio::', 'комнаты room_audio'],
  ['room_sfu::', 'SFU комнат'],
];
const FORBIDDEN_STATE_FILES = [
  'videos.json', 'positions.json', 'skus.json', 'replicas.json',
  'reports.json', 'views.json', 'video-inbox.json', 'storage.json',
  'blocklist.json', 'vault-relay-state.json', 'video_chunks.json',
];

function listCrates(root) {
  const dir = join(root, 'crates');
  if (!existsSync(dir)) return [];
  return readdirSync(dir, { withFileTypes: true })
    .filter((e) => e.isDirectory() && e.name.startsWith('video-live'))
    .map((e) => e.name);
}

function cargoPathDeps(text) {
  const deps = [];
  let inDeps = false;
  for (const line of text.split('\n')) {
    const t = line.trim();
    if (t.startsWith('[')) {
      inDeps = /^\[(dependencies|dev-dependencies)\]$/.test(t);
      continue;
    }
    if (!inDeps) continue;
    const m = t.match(/^([A-Za-z0-9_-]+)\s*=\s*\{[^}]*\bpath\s*=/);
    if (m) deps.push(m[1]);
  }
  return deps;
}

/** Собрать список нарушений по дереву `root` (чистая функция — её же гоняет --selftest). */
export function checkTree(root) {
  const problems = [];
  const crates = listCrates(root);
  if (crates.length === 0) {
    // До появления крейтов гейт обязан быть зелёным: фичи ещё нет.
    return { problems, crates: [] };
  }
  for (const name of crates) {
    const cargo = join(root, 'crates', name, 'Cargo.toml');
    if (!existsSync(cargo)) continue;
    const text = readFileSync(cargo, 'utf8');
    for (const dep of cargoPathDeps(text)) {
      if (VOD_CRATES.has(dep)) {
        problems.push(`крейт ${name} зависит от VOD-крейта ${dep}`);
        continue;
      }
      if (dep === 'video-live' || dep.startsWith('video-live-')) continue; // свои
      if (dep === 'storage-api') continue;
      if (LIVE_SOCIAL_ALLOWED.has(dep)) continue;
      problems.push(
        `крейт ${name} зависит от ${dep} (разрешены только video-live*, storage-api, ${[...LIVE_SOCIAL_ALLOWED].join('/')})`,
      );
    }
    // Исходники крейта: запрещённые символы/файлы состояния.
    const srcDir = join(root, 'crates', name, 'src');
    if (existsSync(srcDir)) {
      for (const f of readdirSync(srcDir)) {
        if (!f.endsWith('.rs')) continue;
        const code = readFileSync(join(srcDir, f), 'utf8');
        for (const [sym, why] of FORBIDDEN_SYMBOLS) {
          if (code.includes(sym)) problems.push(`${name}/src/${f} упоминает ${sym} (${why})`);
        }
        for (const sf of FORBIDDEN_STATE_FILES) {
          if (code.includes(sf)) problems.push(`${name}/src/${f} трогает чужой файл состояния ${sf}`);
        }
      }
    }
  }

  // social-ffi/src/video_live.rs — оркестрация эфира: те же запреты.
  const ffi = join(root, 'crates/social-ffi/src/video_live.rs');
  if (existsSync(ffi)) {
    const code = readFileSync(ffi, 'utf8');
    for (const [sym, why] of FORBIDDEN_SYMBOLS) {
      if (code.includes(sym)) problems.push(`social-ffi/src/video_live.rs упоминает ${sym} (${why})`);
    }
    for (const sf of FORBIDDEN_STATE_FILES) {
      if (code.includes(sf)) problems.push(`social-ffi/src/video_live.rs трогает чужой файл состояния ${sf}`);
    }
  }

  // JS-модули эфира: только vue, свой мост и свои модули.
  const uiDir = join(root, 'src/ui');
  const liveJs = existsSync(uiDir)
    ? readdirSync(uiDir).filter((f) => /^video-live.*\.js$/.test(f))
    : [];
  for (const f of liveJs) {
    const code = readFileSync(join(uiDir, f), 'utf8');
    for (const m of code.matchAll(/from\s+['"]([^'"]+)['"]/g)) {
      const imp = m[1];
      const own = imp === 'vue' || imp === './bridge.js' || imp === './video-live.js' || /^\.\/video-live[\w-]*\.js$/.test(imp);
      if (!own) problems.push(`src/ui/${f} импортирует ${imp} (разрешены только vue, bridge.js и свои video-live*)`);
    }
  }
  const compDir = join(root, 'src/components');
  const liveVue = existsSync(compDir)
    ? readdirSync(compDir).filter((f) => /^VideoLive.*\.vue$/.test(f))
    : [];
  for (const f of liveVue) {
    const code = readFileSync(join(compDir, f), 'utf8');
    const script = code.includes('</script>') ? code.slice(0, code.indexOf('</script>')) : code;
    for (const m of script.matchAll(/from\s+['"]([^'"]+)['"]/g)) {
      const imp = m[1];
      const own = imp === 'vue' || /^\.\.\/ui\/video-live[\w-]*\.js$/.test(imp) || /^\.\/VideoLive[\w-]*\.vue$/.test(imp);
      if (!own) problems.push(`src/components/${f} импортирует ${imp}`);
    }
  }

  // Релей: модуль video_live.rs не трогает room_sfu и файл состояния релея;
  // маршруты с префиксом /relay/live/ регистрируются только в нём (main.rs
  // ссылается на video_live::* и не смешивает namespace).
  const relayLive = join(root, '../vault-relay/src/video_live.rs');
  if (existsSync(relayLive)) {
    const code = readFileSync(relayLive, 'utf8');
    for (const [sym, why] of FORBIDDEN_SYMBOLS) {
      if (sym.startsWith('room_') && code.includes(sym)) {
        problems.push(`vault-relay/src/video_live.rs упоминает ${sym} (${why})`);
      }
    }
    if (code.includes('vault-relay-state.json')) {
      problems.push('vault-relay/src/video_live.rs трогает vault-relay-state.json');
    }
    for (const m of code.matchAll(/"(\.?\/relay\/[^"]*)"/g)) {
      if (!m[1].startsWith('/relay/live/')) {
        problems.push(`vault-relay/src/video_live.rs регистрирует чужой маршрут ${m[1]}`);
      }
    }
  }
  return { problems, crates: crates.length ? crates : [] };
}

function selftest() {
  const tmp = mkdtempSync(join(tmpdir(), 'live-boundary-'));
  const fail = (m) => {
    console.error(`SELFTEST FAIL: ${m}`);
    rmSync(tmp, { recursive: true, force: true });
    process.exit(1);
  };
  try {
    // 1) пустое дерево — зелёное
    if (checkTree(tmp).problems.length !== 0) fail('пустое дерево должно быть зелёным');
    // 2) крейт с зависимостью на VOD — красный
    mkdirSync(join(tmp, 'crates/video-live-test/src'), { recursive: true });
    writeFileSync(join(tmp, 'crates/video-live-test/Cargo.toml'),
      '[package]\nname = "video-live-test"\n[dependencies]\nvideo-live = { path = "../video-live" }\nvideo-policy = { path = "../video-policy" }\n');
    if (!checkTree(tmp).problems.some((p) => p.includes('video-policy'))) fail('зависимость от video-policy не поймана');
    // 3) свой файл состояния — красный
    writeFileSync(join(tmp, 'crates/video-live-test/src/lib.rs'), 'pub const F: &str = "videos.json";\n');
    if (!checkTree(tmp).problems.some((p) => p.includes('videos.json'))) fail('чужой файл состояния не пойман');
    // 4) JS-импорт VOD-плеера — красный
    mkdirSync(join(tmp, 'src/ui'), { recursive: true });
    writeFileSync(join(tmp, 'src/ui/video-live-player.js'), "import { x } from './video-player.js';\n");
    if (!checkTree(tmp).problems.some((p) => p.includes('video-player.js'))) fail('импорт VOD-плеера не пойман');
    // 5) релейный модуль с чужим маршрутом — красный
    const relayDir = join(tmp, '../vault-relay/src');
    mkdirSync(relayDir, { recursive: true });
    writeFileSync(join(relayDir, 'video_live.rs'), 'const R: &str = "/relay/video/chunk/x";\n');
    if (!checkTree(tmp).problems.some((p) => p.includes('/relay/video/chunk/x'))) fail('чужой маршрут релея не пойман');
    console.log('OK: video-live-boundary-check selftest — 5/5 нарушений ловятся, пустое дерево зелёное');
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
}

const isMain = process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1];
if (isMain) {
  if (process.argv.includes('--selftest')) {
    selftest();
    process.exit(0);
  }
  const { problems, crates } = checkTree(DEFAULT_ROOT);
  if (problems.length) {
    for (const p of problems) console.error(`FAIL: видео-стриминг-граница нарушена — ${p}`);
    process.exit(1);
  }
  console.log(`OK: видео-стриминг-граница — крейтов video-live*: ${crates.length ?? 0}, нарушений 0`);
}
