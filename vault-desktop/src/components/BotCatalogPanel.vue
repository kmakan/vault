<template>
  <div class="botcat-overlay" @click.self="$emit('close')">
    <div class="botcat-panel">
      <header class="botcat-head">
        <h2>{{ t('bots_catalog_title') }}</h2>
        <button class="close-x" :title="t('bots_catalog_close')" @click="$emit('close')">✕</button>
      </header>

      <p class="hint">{{ t('bots_catalog_hint') }}</p>

      <div class="botcat-actions">
        <button class="primary" :disabled="busy" @click="load">
          {{ busy ? t('bots_catalog_loading') : t('bots_catalog_refresh') }}
        </button>
        <span v-if="updatedAt" class="sub">{{ updatedAt }}</span>
      </div>

      <p v-if="error" class="msg error">{{ error }}</p>

      <!-- Доверие каталога решает ядро по подписи. Показываем как есть: домен
           ничего не доказывает, подпись доказывает. -->
      <p v-if="trust" class="trust" :class="trust">
        {{ trust === 'trusted' ? t('bots_catalog_trusted') : t('bots_catalog_unknown') }}
        <span v-if="fingerprint" class="fp" :title="fingerprint">{{ shortFp }}</span>
      </p>

      <p v-if="!busy && !rows.length && !error" class="hint">{{ t('bots_catalog_empty') }}</p>

      <ul v-else class="botcat-list">
        <li v-for="r in rows" :key="r.id" class="botcat-row">
          <div class="meta">
            <div class="name-line">
              <strong>{{ r.name }}</strong>
              <!-- ADR-012: платное размещение помечается ОБЯЗАТЕЛЬНО, иначе
                   реклама выглядит как обычная запись каталога. -->
              <span v-if="r.promoted" class="badge-promoted">{{ t('bots_catalog_promoted') }}</span>
            </div>
            <span class="sub addr">
              {{ r.address }}
              <button v-if="r.address" class="copy-addr" type="button"
                      :title="copiedId === r.id ? t('bots_catalog_copied') : t('bots_catalog_copy')"
                      :aria-label="t('bots_catalog_copy')" @click="copyAddress(r)">⧉</button>
            </span>
            <span v-if="r.description" class="desc">{{ r.description }}</span>
            <span v-if="r.docs" class="sub">
              <a :href="r.docs" target="_blank" rel="noopener noreferrer"
                 @click.prevent="openDocs(r.docs)">{{ t('bots_catalog_docs') }}</a>
            </span>
          </div>
          <button class="ghost" :disabled="!r.address" @click="$emit('add-contact', r)">
            {{ t('bots_catalog_add') }}
          </button>
        </li>
      </ul>
    </div>
  </div>
</template>

<script>
import { useI18n } from '../i18n.js';
import { copyTextToClipboard } from '../clipboard.js';
import {
  botCatalogLoad,
  botCatalogRows,
  botCatalogTrust,
} from '../bot-catalog.js';

export default {
  name: 'BotCatalogPanel',
  emits: ['close', 'add-contact'],
  data() {
    return {
      parsed: null,
      rows: [],
      trust: '',
      fingerprint: '',
      updatedAt: '',
      busy: false,
      error: '',
      // Карточка каталога: адрес бота надо уметь скопировать одной кнопкой
      // (адрес длинный, выделять его мышью на телефоне неудобно). Показываем
      // «скопировано» 1.5 с через подсказку кнопки.
      copiedId: '',
    };
  },
  computed: {
    // Строки панели — из локалей: каталог не должен быть русским островом в
    // английском интерфейсе.
    t() {
      return useI18n().t;
    },
    // Отпечаток ключа целиком — в подсказке, короткий — на экране: человек
    // должен узнавать каталог, а не читать 64 символа hex.
    shortFp() {
      return this.fingerprint ? this.fingerprint.slice(0, 16) + '…' : '';
    },
  },
  methods: {
    async load() {
      if (this.busy) return;
      this.busy = true;
      this.error = '';
      try {
        const parsed = await botCatalogLoad();
        this.parsed = parsed;
        this.rows = botCatalogRows(parsed);
        this.trust = botCatalogTrust(parsed);
        this.fingerprint = String((parsed && parsed.publisher_fingerprint) || '');
        this.updatedAt = this.formatUpdated(parsed && parsed.updated_ms);
      } catch (e) {
        // Каталог не показан: неподписанный или битый список хуже пустого —
        // человек не должен ставить бота из источника, который не проверен.
        this.parsed = null;
        this.rows = [];
        this.trust = '';
        this.error = this.describe(e);
      } finally {
        this.busy = false;
      }
    },
    formatUpdated(ms) {
      if (!ms) return '';
      try {
        const d = new Date(Number(ms));
        if (Number.isNaN(d.getTime())) return '';
        return d.toLocaleDateString();
      } catch {
        return '';
      }
    },
    describe(e) {
      const code = typeof e === 'string' ? e : (e && e.message) || '';
      if (code.includes('catalog_https_only')) return this.t('bots_catalog_err_https');
      if (code.includes('catalog_too_big')) return this.t('bots_catalog_err_big');
      if (code.includes('catalog_unavailable')) return this.t('bots_catalog_err_unavailable');
      // Причина от ядра — с префиксом домена: показываем её, чтобы «не
      // открылось» не превращалось в загадку.
      return code || this.t('bots_catalog_err_generic');
    },
    async copyAddress(r) {
      if (!r || !r.address) return;
      const ok = await copyTextToClipboard(String(r.address));
      if (!ok) return;
      this.copiedId = r.id;
      if (this._copyTimer) clearTimeout(this._copyTimer);
      this._copyTimer = setTimeout(() => { this.copiedId = ''; }, 1500);
    },
    openDocs(url) {
      try {
        window.open(url, '_blank', 'noopener,noreferrer');
      } catch {
        // Ссылка не открылась — это не повод ломать панель.
      }
    },
  },
  mounted() {
    this.load();
  },
};
</script>

<style scoped>
.botcat-overlay {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.55);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 60;
}
.botcat-panel {
  width: min(560px, 94vw);
  max-height: 86vh;
  overflow: auto;
  background: var(--panel-bg, #1b1530);
  color: var(--text, #ece9f7);
  border: 1px solid var(--violet-border, #4b3b7a);
  border-radius: 14px;
  padding: 16px 18px 18px;
}
.botcat-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.botcat-head h2 {
  font-size: 16px;
  margin: 0;
}
.close-x {
  background: none;
  border: 0;
  color: inherit;
  font-size: 16px;
  cursor: pointer;
}
.hint {
  color: var(--text-dim, #a89fc7);
  font-size: 12px;
  margin: 8px 0;
}
.botcat-actions {
  display: flex;
  align-items: center;
  gap: 10px;
  margin: 10px 0;
}
.trust {
  font-size: 12px;
  margin: 6px 0 10px;
}
.trust.trusted {
  color: #7ad6a1;
}
.trust.unknown_publisher {
  color: #e5b567;
}
.fp {
  font-family: monospace;
  opacity: 0.8;
  margin-left: 6px;
}
.botcat-list {
  list-style: none;
  margin: 0;
  padding: 0;
}
.botcat-row {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  padding: 10px 0;
  border-top: 1px solid rgba(255, 255, 255, 0.08);
}
.meta {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}
.name-line {
  display: flex;
  align-items: center;
  gap: 8px;
}
.badge-promoted {
  font-size: 10px;
  text-transform: uppercase;
  letter-spacing: 0.04em;
  padding: 1px 6px;
  border-radius: 999px;
  background: rgba(229, 181, 103, 0.18);
  border: 1px solid rgba(229, 181, 103, 0.5);
  color: #e5b567;
}
.sub {
  font-size: 12px;
  color: var(--text-dim, #a89fc7);
}
.addr {
  font-family: monospace;
  word-break: break-all;
}
.copy-addr {
  background: none;
  border: 0;
  color: inherit;
  cursor: pointer;
  font-size: 13px;
  padding: 0 0 0 6px;
  opacity: 0.8;
}
.copy-addr:hover {
  opacity: 1;
}
.desc {
  font-size: 13px;
}
.msg.error {
  color: #ff8a8a;
  font-size: 12px;
  margin: 6px 0;
}
</style>
