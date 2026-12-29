import { defineConfig } from 'vite';
import vue from '@vitejs/plugin-vue';

// Sfera UI: Vue 3 без роутера и без состояния в компонентах. Пять вкладок —
// это `src/ui/shell.js`, данные — Tauri-команды (ADR-006 §17).
export default defineConfig({
  plugins: [vue()],
  build: {
    // Телефон Sfera собирается ИЗ ЭТОГО дерева (sfera/src/ui), а minSdk = 24
    // (Android 7.0): системный WebView на Android 7-9 — Chrome 50-80, он не
    // разбирает ES2020 (`?.`, `??`, `??=`, `||=`, `&&=`). С target 'es2022'
    // (29.12.2026) в бандле было 329 `?.` и 290 `??` — на старом телефоне
    // приложение открылось бы белым экраном, на новом симптома нет. Та же дыра
    // у Vault закрыта 12.11 (t_cca47c2c); меряется scripts/es-target-gate.mjs
    // по разбору готового бандла, а не по грепу.
    target: 'es2018',
    outDir: 'dist',
  },
});
