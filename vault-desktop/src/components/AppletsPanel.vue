<template>
  <div class="applets-overlay" @click.self="$emit('close')">
    <div class="applets-panel">
      <header class="applets-head">
        <h2>{{ t('applets_title') }}</h2>
        <button class="close-x" @click="$emit('close')" :title="t('applets_close')">✕</button>
      </header>

      <p class="hint">
        {{ t('applets_hint') }}
      </p>

      <div class="install-row">
        <label class="file-label">
          <input ref="fileInput" type="file" accept=".zip,application/zip" @change="onPick" />
          <span>{{ t('applets_pick_zip') }}</span>
        </label>
        <span v-if="pickedName" class="picked">{{ pickedName }}</span>
        <button class="primary" :disabled="!pickedFile || busy" @click="install">
          {{ busy ? t('applets_installing') : t('applets_install') }}
        </button>
      </div>

      <p v-if="error" class="msg error">{{ error }}</p>
      <p v-if="ok" class="msg ok">{{ ok }}</p>

      <div class="list-head">
        <span>{{ t('applets_installed') }}</span>
        <button class="ghost" :disabled="loading" @click="refresh">{{ t('applets_refresh') }}</button>
      </div>

      <p v-if="loading" class="hint">{{ t('applets_installing') }}</p>
      <p v-else-if="!applets.length" class="hint">{{ t('applets_empty') }}</p>
      <ul v-else class="applet-list">
        <li v-for="a in applets" :key="a.id">
          <div class="meta">
            <strong>{{ a.name }}</strong>
            <span class="sub">{{ a.id }} · {{ a.version }}</span>
            <span v-if="pendingLabels(a)" class="perm warn">
              {{ t('applets_need_perms', { list: pendingLabels(a) }) }}
            </span>
            <span v-else-if="bridgeDenied(a) && !pendingLabels(a)" class="perm warn">
              {{ t('applets_no_permission_declared') }}
            </span>
            <span v-else-if="grantedLabels(a)" class="perm">
              {{ t('applets_granted', { list: grantedLabels(a) }) }}
            </span>
            <span v-if="paidStatus[a.id] === false" class="perm warn">
              {{ t('applets_demo_locked') }}
            </span>
          </div>
          <!-- Карточка апплета — строками сверху вниз, каждая единица информации
               и каждая кнопка на своей строке во всю ширину: название, id·версия,
               права, затем действия в порядке «права → в чат → удалить → открыть».
               Сетка из кнопок в ряд на узком экране уезжала за край. -->
          <div class="actions">
            <button v-if="pendingLabels(a)" class="ghost-btn" @click="grantAll(a)" :title="t('applets_allow')">{{ t('applets_allow') }}</button>
            <button v-else-if="grantedLabels(a)" class="ghost-btn" @click="revokeAll(a)" :title="t('applets_revoke')">{{ t('applets_revoke') }}</button>
            <button class="ghost-btn" :disabled="!chatId" @click="$emit('send', a)" :title="t('applets_to_chat')">{{ t('applets_to_chat') }}</button>
            <template v-if="pendingDelete === a.id">
              <button class="ghost-btn danger" @click="uninstall(a)">{{ t('applets_delete_ask') }}</button>
              <button class="ghost-btn" @click="pendingDelete = ''">{{ t('applets_cancel') }}</button>
            </template>
            <button v-else class="ghost-btn danger" @click="pendingDelete = a.id" :title="t('applets_delete')">{{ t('applets_delete') }}</button>
            <button class="primary" @click="open(a)">{{ t('applets_open') }}</button>
          </div>
        </li>
      </ul>

      <div class="list-head">
        <span>{{ t('applets_catalog') }}</span>
      </div>
      <p class="hint">
        {{ t('applets_catalog_hint') }}
      </p>
      <div class="install-row">
        <input class="catalog-url" v-model="catalogUrl" spellcheck="false" :placeholder="t('applets_mirror_placeholder')" />
        <button class="primary" :disabled="catalogBusy" @click="loadCatalog">
          {{ catalogBusy ? t('applets_installing') : t('applets_load') }}
        </button>
        <label class="file-label">
          <input type="file" accept=".json,application/json" @change="loadCatalogFile" />
          <span>{{ t('applets_from_file') }}</span>
        </label>
      </div>
      <p v-if="catalogError" class="msg error">{{ catalogError }}</p>
      <p v-if="catalogTrust === 'unknown_publisher'" class="msg warn">
        {{ t('applets_publisher_unverified') }} · {{ catalogFingerprint }}
        <button class="ghost-btn" @click="trustCatalogPublisher">{{ t('applets_trust_publisher') }}</button>
      </p>
      <ul v-if="catalogEntries.length" class="applet-list">
        <li v-for="e in catalogEntries" :key="e.id + e.version">
          <div class="meta">
            <strong>{{ entryName(e) }}</strong>
            <span class="sub">
              {{ e.id }} · {{ e.version }} · {{ Math.round(e.size / 1024) }} {{ t('applets_kb') }} · {{ priceLabel(e) }}
            </span>
            <span v-if="entryDesc(e)" class="desc">{{ entryDesc(e) }}</span>
          </div>
          <button class="primary" @click="installFromCatalog(e)">{{ t('applets_install') }}</button>
        </li>
      </ul>

      <div class="list-head">
        <span>{{ t('applets_trusted') }}</span>
      </div>
      <p v-if="!trusted.length" class="hint">
        {{ t('applets_trusted_empty') }}
      </p>
      <ul v-else class="applet-list">
        <li v-for="t in trusted" :key="t.key_hex">
          <div class="meta">
            <strong>{{ t.label || t('applets_trust_no_label') }}</strong>
            <span class="sub">{{ String(t.key_hex).slice(0, 8) }} · {{ t.added_ms ? new Date(t.added_ms).toLocaleDateString() : '' }}</span>
          </div>
          <button class="ghost-btn" @click="forget(t.key_hex)">{{ t('applets_revoke') }}</button>
        </li>
      </ul>
    </div>
  </div>
</template>

<script>
import { listApplets, installAppletFromFile, openApplet, uninstallApplet } from '../features/applets.js';
import { useI18n } from '../i18n.js';
import { permissionLabelWith } from '../features/applet-permissions.js';
import { errorText } from '../lib/errors.js';
import {
  trustList, trustForget, trustAdd,
  catalogDownload, catalogParse, packageDownload,
} from '../features/miniapp.js';
import { installAppletFromBase64 } from '../features/applets.js';
import {
  permissionStatus, grantPermissions, revokePermissions, isAppletPaid,
  permissionLabel as permissionLabelOf,
} from '../features/applet-permissions.js';

export default {
  name: 'AppletsPanel',
  props: {
    // Чат, из которого открыта панель: апплет привязывается к нему для моста.
    chatId: { type: String, default: 'local' },
  },
  emits: ['close', 'send'],
  data() {
    return {
      applets: [],
      // id апплета, у которого удаление ждёт подтверждения («Удалить?»).
      pendingDelete: '',
      // Язык интерфейса для имён/описаний каталога: <html lang> ставит i18n при
      // применении локали, отдельного источника истины не заводим.
      lang: (typeof document !== 'undefined' && document.documentElement.lang) || 'ru',
      trusted: [],
      // Адрес — только подсказка, откуда взять файл. Доверие даёт подпись
      // издателя (вшитый якорь официального каталога или ключ, добавленный
      // человеком), а не домен: подмена зеркала ничего не даёт.
      catalogUrl: '',
      // Зеркала официального каталога: обычный пользователь ничего не вводит,
      // авторы и сообщества могут указать своё зеркало или файл.
      catalogMirrors: ['https://vault-msg.ru/applets/index.json'],
      catalogEntries: [],
      catalogTrust: '',
      catalogPublisher: '',
      catalogFingerprint: '',
      catalogBusy: false,
      catalogError: '',
      loading: false,
      // Права по апплетам: запись `id -> статус` из ядра. Интерфейс не решает,
      // что выдано, он только показывает ответ Rust и просит выдать.
      permStatus: {},
      // Оплачен ли запуск (M3.5): платный без квитанции открывается в демо.
      paidStatus: {},
      busy: false,
      pickedFile: null,
      pickedName: '',
      error: '',
      ok: '',
    };
  },
  mounted() {
    this.refresh();
    this.loadTrusted();
    // Обычному пользователю каталог показываем сразу. Недоступность зеркала —
    // не ошибка продукта: установка из .zip и из сообщений работает и без него.
    this.loadCatalog({ silent: true });
    // Слушаем именно «применён»: к этому моменту Rust уже знает язык и отдаёт
    // локализованные имена (на «changed» список приходил на прежнем языке).
    window.addEventListener('vault:locale-applied', this.onLocaleChanged);
  },
  beforeUnmount() {
    window.removeEventListener('vault:locale-applied', this.onLocaleChanged);
  },
  computed: {
    // Строки панели берутся из локалей: интерфейс приложения переводится, и
    // мини-приложения не должны оставаться единственным русским островом.
    t() {
      return useI18n().t;
    },
  },
  methods: {
    // Имя апплета на языке интерфейса: каталог несёт карту `names` (ru/en/zh),
    // а `name` — язык издателя. Показывать русское имя в английском интерфейсе
    // значит снова получить смесь языков, за которую уже получали замечание.
    entryName(e) {
      const names = (e && e.names) || {};
      return names[this.lang] || names.en || (e && e.name) || (e && e.id) || '';
    },
    // Описание из каталога на языке интерфейса, с откатом на английский и
    // затем на поле `description` (каталоги без карты описаний).
    entryDesc(e) {
      const m = (e && e.descriptions) || {};
      const d = m[this.lang] || m.en || (e && e.description) || '';
      return String(d).trim();
    },
    // Язык сменили — имена апплетов приходят из Rust, поэтому перечитываем.
    async onLocaleChanged() {
      this.lang = (typeof document !== 'undefined' && document.documentElement.lang) || 'ru';
      try {
        await this.refresh();
        await this.loadPermissions();
      } catch (e) {
        /* панель могла быть закрыта */
      }
    },
    async refresh() {
      this.loading = true;
      this.error = '';
      try {
        this.applets = await listApplets();
        await this.loadPermissions();
      } catch (e) {
        this.error = this.t('applet_err_list_prefix') + errorText(e, this.t);
      } finally {
        this.loading = false;
      }
    },
    /** Статусы прав: панель должна работать и если ядро не ответило. */
    async loadPermissions() {
      const next = {};
      for (const a of this.applets) {
        try {
          next[a.id] = await permissionStatus(a.id);
        } catch (e) {
          next[a.id] = null;
        }
        try {
          this.paidStatus[a.id] = await isAppletPaid(a.id);
        } catch (e) {
          // Не смогли узнать — не показываем «демо» наугад.
          this.paidStatus[a.id] = true;
        }
      }
      this.permStatus = next;
    },
    /** Цена записи каталога: каталог присылает копейки, человек читает рубли. */
    priceLabel(entry) {
      const kopecks = Number(entry && entry.price);
      if (!Number.isFinite(kopecks) || kopecks <= 0) return this.t('applets_free');
      const rubles = kopecks / 100;
      // Копейки показываем только если они есть: «199 ₽», но «199,50 ₽».
      const text = Number.isInteger(rubles)
        ? rubles.toLocaleString('ru-RU')
        : rubles.toLocaleString('ru-RU', { minimumFractionDigits: 2, maximumFractionDigits: 2 });
      return `${text} ₽`;
    },
    permissionLabel(key) {
      return permissionLabelOf(key);
    },
    bridgeDenied(a) {
      const s = this.permStatus[a.id];
      return !!(s && s.bridge_denied);
    },
    pendingLabels(a) {
      const s = this.permStatus[a.id];
      return s && s.missing ? s.missing.map((k) => permissionLabelWith(k, this.t)).join(', ') : '';
    },
    grantedLabels(a) {
      const s = this.permStatus[a.id];
      return s && s.granted ? s.granted.map((k) => permissionLabelWith(k, this.t)).join(', ') : '';
    },
    async grantAll(a) {
      const s = this.permStatus[a.id];
      if (!s || !s.missing || !s.missing.length) return;
      this.error = '';
      try {
        await grantPermissions(a.id, s.missing);
        await this.loadPermissions();
      } catch (e) {
        this.error = typeof e === 'string' ? e : (e?.message || this.t('applet_err_grant'));
      }
    },
    async revokeAll(a) {
      this.error = '';
      try {
        await revokePermissions(a.id);
        await this.loadPermissions();
      } catch (e) {
        this.error = typeof e === 'string' ? e : (e?.message || this.t('applet_err_revoke'));
      }
    },
    onPick(evt) {
      const f = evt.target.files && evt.target.files[0];
      this.pickedFile = f || null;
      this.pickedName = f ? f.name : '';
      this.error = '';
      this.ok = '';
    },
    async install() {
      if (!this.pickedFile) return;
      this.busy = true;
      this.error = '';
      this.ok = '';
      try {
        const m = await installAppletFromFile(this.pickedFile);
        this.ok = this.t('applet_installed_toast', { name: m.name, version: m.version });
        this.pickedFile = null;
        this.pickedName = '';
        if (this.$refs.fileInput) this.$refs.fileInput.value = '';
        await this.refresh();
      } catch (e) {
        // Rust отдаёт текст отказа как строку — показываем его как есть.
        this.error = errorText(e, this.t);
      } finally {
        this.busy = false;
      }
    },
    async loadCatalogFile(evt) {
      const f = evt && evt.target && evt.target.files && evt.target.files[0];
      if (!f) return;
      this.catalogBusy = true;
      this.catalogError = '';
      try {
        const text = await f.text();
        const cat = await catalogParse(text);
        this.catalogEntries = cat.entries || [];
        this.catalogTrust = cat.trust || '';
        this.catalogPublisher = cat.publisher || '';
        this.catalogFingerprint = cat.publisher_fingerprint || '';
      } catch (e) {
        this.catalogEntries = [];
        this.catalogTrust = '';
        this.catalogError = typeof e === 'string' ? e : (e && e.message) || this.t('applets_catalog_unparsed');
      } finally {
        this.catalogBusy = false;
        if (evt && evt.target) evt.target.value = '';
      }
    },
    async loadCatalog(opts) {
      const silent = !!(opts && opts.silent);
      const explicit = String(this.catalogUrl || '').trim();
      const urls = explicit ? [explicit] : this.catalogMirrors.slice();
      this.catalogBusy = true;
      this.catalogError = '';
      let text = null;
      let lastErr = '';
      for (const u of urls) {
        try {
          text = await catalogDownload(u);
          break;
        } catch (e) {
          lastErr = typeof e === 'string' ? e : (e && e.message) || this.t('applets_catalog_not_loaded');
        }
      }
      if (!text) {
        this.catalogEntries = [];
        this.catalogTrust = '';
        // Молчаливый режим: каталог необязателен, шум на старте не нужен.
        if (!silent) this.catalogError = lastErr;
        this.catalogBusy = false;
        return;
      }
      try {
        const cat = await catalogParse(text);
        this.catalogEntries = cat.entries || [];
        this.catalogTrust = cat.trust || '';
        this.catalogPublisher = cat.publisher || '';
        this.catalogFingerprint = cat.publisher_fingerprint || '';
      } catch (e) {
        this.catalogEntries = [];
        this.catalogTrust = '';
        this.catalogError = errorText(e, this.t) || this.t('applet_catalog_not_loaded');
      } finally {
        this.catalogBusy = false;
      }
    },
    async trustCatalogPublisher() {
      try {
        await trustAdd(this.catalogPublisher, this.t('applet_catalog_publisher_label'), 'catalog');
        await this.loadCatalog();
        this.ok = this.t('applet_catalog_publisher_trusted');
      } catch (e) {
        this.catalogError = errorText(e, this.t) || this.t('applet_err_trust_failed');
      }
    },
    async installFromCatalog(entry) {
      this.catalogError = '';
      try {
        // Каталог от неизвестного издателя не устанавливает ничего: сначала
        // человек должен явно доверить ключ издателя.
        if (this.catalogTrust === 'unknown_publisher') {
          this.catalogError = this.t('applet_catalog_publisher_unverified');
          return;
        }
        const b64 = await packageDownload(entry.url);
        await installAppletFromBase64(b64, {
          sha256: entry.sha256,
          size: entry.size,
          price: entry.price,
        });
        this.ok = this.t('applets_installed_from_catalog', { name: entry.name, version: entry.version });
        await this.refresh();
      } catch (e) {
        this.catalogError = errorText(e, this.t);
      }
    },
    async loadTrusted() {
      try {
        this.trusted = await trustList();
      } catch (e) {
        // Доверие — вспомогательная функция: панель не должна падать из-за неё.
        this.trusted = [];
      }
    },
    async forget(keyHex) {
      try {
        await trustForget(keyHex);
        await this.loadTrusted();
      } catch (e) {
        this.error = errorText(e, this.t);
      }
    },
    // Удаление необратимо: правки апплета и выданные права пропадут, вернуть их
    // можно только установкой заново (квитанции об оплате сохраняются). Поэтому
    // подтверждение двухшаговое — кнопка «Удалить» превращается в «Удалить?».
    // Нативный window.confirm здесь не годится: в WebView на Android диалог
    // остаётся висеть поверх интерфейса после ответа (проверено на устройстве).
    async uninstall(a) {
      this.error = '';
      this.ok = '';
      const label = (a && (a.name || a.id)) || this.t('applet_word');
      this.pendingDelete = '';
      this.busy = true;
      try {
        await uninstallApplet(a.id);
        this.ok = this.t('applets_deleted', { name: label });
        await this.refresh();
        await this.loadPermissions();
      } catch (e) {
        this.error = errorText(e, this.t);
      } finally {
        this.busy = false;
      }
    },
    async open(a) {
      this.error = '';
      try {
        await openApplet(a.id, this.chatId);
      } catch (e) {
        this.error = errorText(e, this.t);
      }
    },
  },
};
</script>

<style scoped>
.applets-overlay {
  position: fixed; inset: 0; background: rgba(0, 0, 0, 0.55);
  display: flex; align-items: center; justify-content: center; z-index: 60;
}
.applets-panel {
  width: min(560px, calc(100vw - 32px)); max-height: calc(100vh - 64px); overflow: auto;
  background: var(--bg-secondary, #1b1f26); color: var(--text-primary, #e7e9ee);
  border: 1px solid var(--border-color, #2b303a); border-radius: 12px; padding: 18px;
}
.applets-head { display: flex; align-items: center; justify-content: space-between; }
.applets-head h2 { margin: 0; font-size: 17px; }
/* Кнопка закрытия: зона нажатия 40×40 (как у остальных окон), иначе по крестику
   в 16 px палец не попадает — проверено на устройстве: тап не закрывал панель. */
.close-x {
  display: flex; align-items: center; justify-content: center;
  width: 40px; height: 40px; flex-shrink: 0;
  background: none; border: 0; border-radius: var(--radius-full, 999px);
  color: inherit; font-size: 18px; cursor: pointer; opacity: .8;
}
.close-x:hover { opacity: 1; }

/* Телефон: панель целиком в безопасной зоне, шапка с крестиком не уезжает.
   Что было: панель начиналась на y=32 (под статус-баром), а при прокрутке
   крестик уходил на −39 и закрыть её можно было только прокрутив вверх. */
@media (max-width: 767px), (max-height: 479px) {
  .applets-overlay {
    box-sizing: border-box;
    align-items: flex-start;
    padding: var(--safe-top, 0px) 8px var(--safe-bottom, 0px);
  }
  .applets-panel {
    box-sizing: border-box;
    width: 100%;
    max-height: 100%;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .applets-head {
    position: sticky;
    top: 0;
    z-index: 3;
    background: var(--bg-secondary, #1b1f26);
    padding-bottom: 6px;
  }
  /* Прокручивается содержимое, а не панель: так шапка с крестиком остаётся. */
  .applets-panel > .hint,
  .applets-panel > .install-row,
  .applets-panel > .applet-list,
  .applets-panel > section,
  .applets-panel > div {
    flex: 0 0 auto;
  }
  .applets-panel { overflow-y: auto; }
}
.hint { color: #8b93a1; font-size: 12px; line-height: 1.4; margin: 8px 0 14px; }
.install-row { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
.file-label { position: relative; overflow: hidden; display: inline-block; }
.file-label input { position: absolute; inset: 0; opacity: 0; cursor: pointer; }
.file-label span {
  display: inline-block; padding: 8px 12px; border-radius: 8px;
  border: 1px solid var(--border-color, #2b303a); font-size: 13px; cursor: pointer;
}
.picked { font-size: 12px; color: #8b93a1; max-width: 160px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
button.primary {
  padding: 8px 14px; border: 0; border-radius: 8px; color: #fff; font-size: 13px; cursor: pointer;
  background: linear-gradient(135deg, var(--accent-primary, #6366f1), var(--accent-secondary, #818cf8));
}
button.primary:hover { filter: brightness(1.07); }
button.primary:disabled { background: rgba(255, 255, 255, .08); color: inherit; opacity: .5; cursor: default; filter: none; }
button.ghost { background: none; border: 0; color: #7f8ba3; font-size: 12px; cursor: pointer; }
.msg { font-size: 13px; margin: 10px 0 0; }
.msg.error { color: #f2777a; }
.msg.ok { color: #86c58b; }
.list-head {
  display: flex; align-items: center; justify-content: space-between;
  margin: 18px 0 8px; font-size: 12px; color: #8b93a1; text-transform: uppercase; letter-spacing: .04em;
}
.applet-list { list-style: none; margin: 0; padding: 0; }
.applet-list li {
  /* Карточка — колонка строк: название, id·версия, права, затем по кнопке на
     строку. Раньше был ряд с align-items: center — кнопки сжимались до своей
     ширины, а на узком экране вылезали за край. */
  display: flex; flex-direction: column; align-items: stretch; gap: 8px;
  padding: 10px 0; border-top: 1px solid var(--border-color, #2b303a);
}
.applet-list .meta { display: flex; flex-direction: column; }
.catalog-url {
  flex: 1 1 220px; min-width: 180px; padding: 7px 9px; border-radius: 8px;
  border: 1px solid var(--border-color, #2b303a); background: #1b1f26; color: inherit; font-size: 12px;
}
.msg.warn { color: #f59e0b; }
/* Карточка апплета — семь строк: название, id·версия, права и по кнопке на
   строку (права → в чат → удалить → открыть). Сетка в ряд на узком экране
   уезжала за край, и «Открыть» требовало прокрутки. */
.applet-list .meta { display: flex; flex-direction: column; align-items: flex-start; gap: 2px; }
.applet-list .actions { display: flex; flex-direction: column; gap: 6px; }
.applet-list .actions > button { width: 100%; text-align: center; }
button.ghost-btn {
  padding: 6px 10px; border-radius: 8px; border: 1px solid var(--border-color, #2b303a);
  background: none; color: inherit; font-size: 12px; cursor: pointer;
}
button.ghost-btn:disabled { opacity: .45; cursor: default; }
.applet-list .sub { font-size: 11px; color: #8b93a1; }
/* Описание апплета из каталога: строка под названием, до установки — чтобы
   человек понимал, что ставит, не открывая страницу проекта. */
.applet-list .desc {
  display: block; margin-top: 3px; font-size: 12px; line-height: 1.35;
  color: #a7aeb9; max-width: 52ch;
}
.perm { font-size: 11px; color: #8b93a1; margin-top: 2px; }
.perm.warn { color: #f59e0b; }
</style>
