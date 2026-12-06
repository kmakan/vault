<template>
  <!-- Мобильный апплет: iframe на локальном сервере Rust (127.0.0.1, свой порт
       и токен на апплет). Второй WebView на Android голодит IPC главного окна,
       а навигация главного WebView оставила бы апплету IPC приложения. -->
  <div v-if="frame.open" class="applet-frame">
    <header class="applet-frame__bar">
      <span class="applet-frame__title">{{ frame.id }}<template v-if="frame.version"> · {{ frame.version }}</template></span>
      <span v-if="!frame.paid" class="applet-frame__demo">{{ demoLabel }}</span>
      <button class="applet-frame__close" type="button" :title="closeLabel" @click="close">✕</button>
    </header>
    <iframe
      ref="el"
      class="applet-frame__view"
      :src="frame.url"
      sandbox="allow-scripts allow-forms allow-same-origin"
      referrerpolicy="no-referrer"
    ></iframe>
  </div>
</template>

<script>
import { appletFrame, closeAppletFrame, setFrameElement } from '../features/applet-frame.js';
import { useI18n } from '../i18n.js';

export default {
  name: 'AppletFrame',
  data() {
    return { frame: appletFrame };
  },
  watch: {
    'frame.open'(open) {
      if (open) this.$nextTick(() => setFrameElement(this.$refs.el || null));
      else setFrameElement(null);
    },
  },
  computed: {
    demoLabel() {
      return useI18n().t('applets_demo_badge');
    },
    closeLabel() {
      return useI18n().t('applet_close_title');
    },
  },
  methods: {
    close() {
      return closeAppletFrame();
    },
  },
};
</script>

<style scoped>
.applet-frame {
  position: fixed;
  inset: 0;
  /* Выше панели мини-приложений (у неё 60): апплет открывается ИЗ панели, и
     при равном z-index панель (позже в DOM) перекрывает его целиком — видно
     только шапку, а содержимое как будто не загрузилось. */
  z-index: 200;
  display: flex;
  flex-direction: column;
  background: #14121a;
}
.applet-frame__bar {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 12px;
  background: #1c1926;
  border-bottom: 1px solid #2e2940;
  color: #d9d3ea;
  font-size: 13px;
}
.applet-frame__title {
  flex: 1;
  opacity: 0.85;
}
.applet-frame__demo {
  padding: 1px 6px;
  border-radius: 6px;
  background: #4a3a12;
  color: #f0c15a;
  font-size: 11px;
}
.applet-frame__close {
  width: 28px;
  height: 28px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: #d9d3ea;
  font-size: 16px;
  cursor: pointer;
}
.applet-frame__close:hover {
  background: #2e2940;
}
.applet-frame__view {
  flex: 1;
  width: 100%;
  border: 0;
  background: #14121a;
}
</style>
