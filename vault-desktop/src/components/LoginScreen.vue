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
// Экран входа вынесен из App.vue (Этап 3): разметка и формы; логика — в features/recovery-ui.js, auth-flow, ядре.
import Icon from './Icon.vue';
const email = defineModel('email');
const password = defineModel('password');
const rememberMe = defineModel('rememberMe');
const showServerSettings = defineModel('showServerSettings');
const mailProvider = defineModel('mailProvider');
const imapServer = defineModel('imapServer');
const imapPort = defineModel('imapPort');
const smtpServer = defineModel('smtpServer');
const smtpPort = defineModel('smtpPort');
const showRecovery = defineModel('showRecovery');
const recoveryWordsInput = defineModel('recoveryWordsInput');

defineProps([
  't',
  'restoringSession',
  'loginLoading',
  'pdnConsent',
  'pdnConsentItems',
  'pdnConsentDocs',
  'mailProviders',
  'customProviderId',
  'mailProviderHint',
  'loginError',
  'recoveryFileName',
  'login',
  'onMailProviderChange',
  'openExternalUrl',
  'onPdnConsentChange',
  'onRecoveryFilePicked',
  'loginWithRecovery'
]);
</script>
