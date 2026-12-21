#!/usr/bin/env node
// Vault FOSS (F-Droid) source pre-check.
import { readFileSync, existsSync } from 'node:fs';
import { join } from 'node:path';
const root = process.cwd();
let failed = 0;
const ok = (c, m) => { if (c) console.log('ok:', m); else { console.error('FAIL:', m); failed++; } };
const read = (p) => readFileSync(join(root, p), 'utf8');
const cargo = read('src-tauri/Cargo.toml');
ok(!/default\s*=\s*\[[^\]]*barcode-scanner/.test(cargo), 'barcode-scanner not in default features');
ok(/barcode-scanner\s*=\s*\[/.test(cargo), 'barcode-scanner feature exists (normal Android build)');
const gradle = read('src-tauri/gen/android/app/build.gradle.kts');
ok(/VAULT_FOSS/.test(gradle) && /vaultFoss/.test(gradle), 'gradle has VAULT_FOSS switch');
ok(!/^\s*id\("com\.google\.gms\.google-services"\)/m.test(gradle), 'google-services plugin is conditional, not unconditional');
const foss = 'src-tauri/gen/android/app/src/foss/java/com/vault/vault/VaultFirebaseMessagingService.kt';
const fcm = 'src-tauri/gen/android/app/src/fcm/java/com/vault/vault/VaultFirebaseMessagingService.kt';
ok(existsSync(join(root, foss)), 'src/foss stub exists');
ok(existsSync(join(root, fcm)), 'src/fcm service exists');
if (existsSync(join(root, foss))) {
  const s = read(foss);
  ok(!/com\.google\.firebase/.test(s), 'foss stub has no Firebase imports');
  ok(/FCM disabled in FOSS build/.test(s), 'foss stub marker present');
}
ok(existsSync(join(root, 'scripts/build-vault-foss.sh')), 'build-vault-foss.sh exists');
ok(existsSync(join(root, 'scripts/check-foss-apk.py')), 'check-foss-apk.py exists');
if (failed) { console.error('foss-check: FAIL', failed); process.exit(1); }
console.log('foss-check: ok');
