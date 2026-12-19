// Оболочка Sfera: вкладки, локаль, тема и черновик композера.
import { hasLocale, translate } from '../locales/index.js';
import { THEMES } from '../themes/index.js';

export const DRAFT_KEY = 'sfera.draft';

export function createShellApi({ state, shell }) {
  return {
    t(key, params) {
      return translate(state.locale, key, params);
    },
    setLocale(code) {
      if (!hasLocale(code)) return false;
      state.locale = code;
      return true;
    },
    setTheme(id) {
      if (!THEMES[id]) return false;
      state.theme = id;
      return true;
    },
    themeVars() {
      return THEMES[state.theme].vars;
    },
    openTab(id) {
      const ok = shell.select(id);
      if (ok) state.tab = shell.active();
      return ok;
    },
    // Сохранение черновика — состояние UI, а не протокол: текст не подписы-
    // вается и в Rust не уходит до публикации.
    setDraft(text) {
      state.draft = String(text ?? '');
      if (typeof localStorage !== 'undefined') {
        try {
          localStorage.setItem(DRAFT_KEY, state.draft);
        } catch {
          // Приватный режим или квота: черновик живёт до конца сессии.
        }
      }
    },
    tabs() {
      return shell.tabs();
    },
  };
}
