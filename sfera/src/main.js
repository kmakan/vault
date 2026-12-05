import { createApp } from 'vue';
import App from './App.vue';
import { createBridge } from './ui/bridge.js';
import { createAppState } from './ui/app.js';
import { tabForShortcut } from './ui/shell.js';
import { tauriInvoke } from './ui/tauri.js';
import './ui/styles.css';

const api = createAppState({ bridge: createBridge(tauriInvoke) });
// Состояние уже реактивное внутри createAppState: все методы и Vue видят
// один и тот же объект (иначе вкладки не переключаются).
const state = api.state;

api.init();

// Горячие клавиши вкладок: Ctrl+1…7 в порядке навигации. Решение, какая это
// вкладка, принимает shell.tabForShortcut — одна правда на тест и на окно.
window.addEventListener('keydown', (ev) => {
  const id = tabForShortcut(ev);
  if (!id) return;
  if (api.openTab(id)) ev.preventDefault();
});

createApp(App, { state, api }).mount('#app');
