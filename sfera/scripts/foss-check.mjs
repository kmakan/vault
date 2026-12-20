#!/usr/bin/env node
// F-Droid pre-check for Sfera: FLOSS license and no proprietary Google deps.
import { readFileSync, existsSync, readdirSync } from 'node:fs';
import { join } from 'node:path';

const root = process.cwd();
let failed = 0;
function check(ok, msg) { if (ok) console.log('ok:', msg); else { console.error('FAIL:', msg); failed += 1; } }

const workspace = readFileSync(join(root, 'Cargo.toml'), 'utf8');
const appCargo = readFileSync(join(root, 'src-tauri/Cargo.toml'), 'utf8');
check(/license\s*=\s*"[^"]*(AGPL|GPL|Apache|MIT|BSD|MPL)/i.test(workspace), 'workspace license is FLOSS');
check(/license\s*=\s*"[^"]*(AGPL|GPL|Apache|MIT|BSD|MPL)/i.test(appCargo), 'src-tauri license is FLOSS');

const androidFiles = [
  'src-tauri/gen/android/app/build.gradle.kts',
  'src-tauri/gen/android/app/src/main/AndroidManifest.xml',
];
let androidBlob = '';
for (const rel of androidFiles) {
  const p = join(root, rel);
  if (existsSync(p)) androidBlob += readFileSync(p, 'utf8') + '\n';
}
// Scan Kotlin/Java sources of the app (not generated build dirs).
function scanTree(dir) {
  if (!existsSync(dir)) return;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const p = join(dir, entry.name);
    if (entry.isDirectory()) scanTree(p);
    else if (/\.(kt|java|xml)$/.test(entry.name)) androidBlob += readFileSync(p, 'utf8') + '\n';
  }
}
scanTree(join(root, 'src-tauri/gen/android/app/src/main/java'));
check(!/google-services|firebase-messaging|com\.google\.firebase|play-services|mlkit/i.test(androidBlob), 'no Firebase/GMS/MLKit in Android config');

for (const rel of ['fastlane/metadata/android/ru-RU/full_description.txt', 'fastlane/metadata/android/en-US/full_description.txt']) {
  check(existsSync(join(root, rel)), `fastlane metadata exists: ${rel}`);
}
if (failed) { console.error('foss-check: FAIL', failed); process.exit(1); }
console.log('foss-check: ok');
