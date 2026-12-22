<template>
    <div v-if="restoringSession" class="login-screen">
      <div class="login-box">
        <h1><Icon name="lock" :size="26" gradient /> Vault</h1>
        <p class="login-hint">{{ t('restoring_session') }}</p>
      </div>
    </div>
    <!-- LOGIN SCREEN -->
    <div v-else class="login-screen">
      <div class="login-box">
        <h1><Icon name="lock" :size="26" gradient /> Vault</h1>
        <p>{{ t('app_tagline') }}</p>
        <!-- Переключатель языка на стартовой форме: язык интерфейса нужен ДО
             входа, иначе человек, не читающий английский, видит только
             английский экран и не знает, где его сменить. Список языков —
             из реестра локалей (ru/en/zh и любой добавленный файлом). -->
        <LanguageSelector class="login-language" />
        <form @submit.prevent="login">
          <input v-model="email" type="email" placeholder="Email" required />
          <input v-model="password" type="password" placeholder="Password" required />
          <label class="remember-label">
            <input type="checkbox" v-model="rememberMe" />
            <span>{{ t('login_remember') }}</span>
          </label>
          <!-- Настройки серверов почты: провайдер может сменить IMAP/SMTP,
               пользователь должен мочь исправить их вручную. -->
          <button type="button" class="server-toggle" @click="showServerSettings = !showServerSettings">
            <Icon name="settings" :size="14" /> {{ t('server_settings') }}
            <span class="server-toggle-arrow">{{ showServerSettings ? '▾' : '▸' }}</span>
          </button>
          <div v-if="showServerSettings" class="server-settings">
            <div class="server-row">
              <label>{{ t('provider') }}</label>
              <select v-model="mailProvider" class="server-provider" @change="onMailProviderChange">
                <option v-for="p in mailProviders" :key="p.id" :value="p.id">{{ p.label_key ? t(p.label_key) : p.label }}</option>
                <option :value="customProviderId">{{ t('provider_custom') }}</option>
              </select>
            </div>
            <div class="server-row">
              <label>IMAP</label>
              <input v-model="imapServer" type="text" placeholder="imap.gmail.com" />
              <input v-model="imapPort" type="text" placeholder="993" class="server-port" />
            </div>
            <div class="server-row">
              <label>SMTP</label>
              <input v-model="smtpServer" type="text" placeholder="smtp.gmail.com" />
              <input v-model="smtpPort" type="text" placeholder="587" class="server-port" />
            </div>
            <p v-if="mailProviderHint" class="server-hint">{{ mailProviderHint }}</p>
            <p class="server-hint">{{ t('server_hint') }}</p>
          </div>

          <!-- RuStore §5.2: согласие на обработку ПДн спрашивается ОДИН раз,
               до первого входа; решение помнит localStorage (features/pdn-notice.js).
               Здесь только вёрстка — правило «пускать или нет» в модуле. -->
          <div class="pdn-consent">
            <div class="pdn-consent-title">{{ t('pdn_consent_title') }}</div>
            <p class="pdn-consent-text">{{ t('pdn_consent_text') }}</p>
            <ul class="pdn-consent-list">
              <li v-for="(item, i) in pdnConsentItems" :key="i">{{ item }}</li>
            </ul>
            <div class="pdn-consent-links">
              <a v-for="doc in pdnConsentDocs" :key="doc.key" href="#" class="pdn-consent-link"
                 @click.prevent="openExternalUrl(doc.url)">{{ doc.label }}</a>
            </div>
            <label class="pdn-consent-label">
              <input type="checkbox" :checked="pdnConsent" @change="onPdnConsentChange($event)" />
              <span>{{ t('pdn_consent_checkbox') }}</span>
            </label>
          </div>

          <button type="submit" :disabled="loginLoading || !pdnConsent">
            {{ loginLoading ? '...' : t('login') }}
          </button>

          <!-- Восстановление аккаунта: для тех, кто уже
               пользовался Vault и потерял ключи (новое устройство/переустановка).
               Раскрывается по клику — не мешает новому пользователю.
               -->
          <button type="button" class="server-toggle" @click="showRecovery = !showRecovery">
            <Icon name="shield" :size="14" /> {{ t('recovery_toggle') }}
            <span class="server-toggle-arrow">{{ showRecovery ? '▾' : '▸' }}</span>
          </button>
          <div v-if="showRecovery" class="server-settings recovery-login">
            <p class="server-hint">{{ t('recovery_hint') }}</p>
            <textarea
              v-model="recoveryWordsInput"
              class="recovery-input"
              :placeholder="t('recovery_words_ph')"
              rows="2"
            ></textarea>
            <div class="recovery-file-row">
              <label class="btn-secondary recovery-file-label">
                {{ t('recovery_file_label') }}
                <input type="file" accept=".json,application/json" style="display:none" @change="onRecoveryFilePicked" />
              </label>
              <span v-if="recoveryFileName" class="recovery-filename">{{ recoveryFileName }}</span>
              <span v-else class="recovery-filename muted">{{ t('recovery_file_optional') }}</span>
            </div>
            <button type="button" class="btn-primary" :disabled="loginLoading || !recoveryWordsInput.trim()" @click="loginWithRecovery">
              {{ loginLoading ? '...' : t('recovery_btn') }}
            </button>
          </div>

          <p v-if="loginError" class="login-error">{{ loginError }}</p>
        </form>
        <p class="login-hint">{{ t('login_hint') }}</p>
      </div>
    </div>
</template>

<script setup>
import { computed } from 'vue';
import Icon from './Icon.vue';
import LanguageSelector from './LanguageSelector.vue';
import { useI18n } from '../i18n.js';
import { uiStore } from '../ui-store.js';
import { sessionStore } from '../session-state.js';
import { openExternalUrl } from '../external-links.js';
import {
  MAIL_PROVIDERS, CUSTOM_PROVIDER_ID,
  pdnConsentDocs as pdnDocsFn, pdnConsentItems as pdnItemsFn,
  mailProviderHint as mailHintFn,
  login, onMailProviderChange, onPdnConsentChange,
  onRecoveryFilePicked, loginWithRecovery,
} from '../login-service.js';

const { t } = useI18n();
const uiForm = (key) => computed({ get: () => uiStore.getFormField(key), set: (v) => uiStore.setFormField(key, v) });
const uiModal = (key) => computed({ get: () => !!uiStore.getModal(key), set: (v) => uiStore.setModal(key, !!v) });

const email = computed({ get: () => sessionStore.getCurrentEmail(), set: (v) => sessionStore.setCurrentEmail(v) });
const password = computed({ get: () => sessionStore.getPassword(), set: (v) => sessionStore.setPassword(v) });
const rememberMe = uiForm('rememberMe');
const showServerSettings = uiModal('showServerSettings');
const mailProvider = uiForm('mailProvider');
const imapServer = uiForm('imapServer');
const imapPort = uiForm('imapPort');
const smtpServer = uiForm('smtpServer');
const smtpPort = uiForm('smtpPort');
const showRecovery = uiModal('showRecovery');
const recoveryWordsInput = uiForm('recoveryWordsInput');

const restoringSession = computed(() => sessionStore.state.restoringSession);
const loginLoading = computed(() => sessionStore.state.loginLoading);
const pdnConsent = computed({ get: () => !!uiStore.getFormField('pdnConsent'), set: (v) => uiStore.setFormField('pdnConsent', !!v) });
const mailProviders = MAIL_PROVIDERS;
const customProviderId = CUSTOM_PROVIDER_ID;
const loginError = computed(() => sessionStore.state.loginError);
const recoveryFileName = uiForm('recoveryFileName');
const mailProviderHint = computed(() => mailHintFn());
const pdnConsentDocs = computed(() => pdnDocsFn());
const pdnConsentItems = computed(() => pdnItemsFn());
</script>

<style scoped>
/* Компактный переключатель языка в шапке формы входа: заметен до ввода
   пароля, не спорит с заголовком и влезает в узкий экран телефона. */
.login-language {
  justify-content: center;
  margin: 0 0 14px;
}
.login-language :deep(label) {
  font-size: 0.85rem;
}
.login-language :deep(select) {
  padding: 0.35rem 0.65rem;
  font-size: 0.85rem;
}
</style>
