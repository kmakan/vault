<template>
  <div class="settings-page">
    <!-- Left: category list (на мобильном: отдельный «экран списка» —
         скрывается, когда открыт раздел; кнопка «←» возвращает к списку) -->
    <div class="settings-sidebar" v-show="!activeCategory || !isMobile">
      <div class="settings-profile">
        <AvatarUpload :email="email" :avatarUrl="userAvatarUrl" @update="$emit('avatar-update', $event)" />
        <div class="profile-name">{{ displayName || email }}</div>
      </div>
      <nav class="settings-nav">
        <button v-for="cat in categories" :key="cat.id"
          :class="['settings-nav-item', { active: activeCategory === cat.id }]"
          @click="activeCategory = cat.id">
          <span class="nav-icon"><Icon :name="cat.icon" :size="18" /></span>
          <span class="nav-label">{{ t('settings_' + cat.id) }}</span>
          <span class="nav-arrow">›</span>
        </button>
      </nav>
    </div>

    <!-- Right: category content (на мобильном показываем только когда
         раздел выбран; сверху — единая шапка с кнопкой «← Назад») -->
    <div class="settings-content" v-show="activeCategory || !isMobile">
      <button v-if="isMobile" class="settings-back-btn" @click="activeCategory = ''">
        <Icon name="back" :size="20" /><span>{{ t('settings_back') }}</span>
      </button>
      <!-- ПРОФИЛЬ -->
      <div v-if="activeCategory === 'profile'" class="settings-section">
        <h2>{{ t('settings_profile') }}</h2>
        <div class="setting-group">
          <label>{{ t('settings_name') }}</label>
          <input v-model="localDisplayName" type="text" :placeholder="t('settings_name_ph')" @change="saveDisplayName" @keyup.enter="saveDisplayName" />
        </div>
        <div class="setting-group">
          <label>{{ t('settings_bio') }}</label>
          <textarea v-model="localBio" rows="2" maxlength="200" :placeholder="t('settings_bio_ph')" class="bio-input"></textarea>
          <span class="bio-counter">{{ localBio.length }}/200</span>
        </div>
        <div class="profile-actions">
          <button @click="saveProfileFields" class="btn btn-primary">{{ t('settings_save_profile') }}</button>
          <button @click="$emit('logout')" class="btn btn-danger logout-btn">← {{ t('settings_logout') }}</button>
        </div>

        <!-- Связывание Sfera (ADR-009): QR с bundle, подписанным ключом аккаунта. -->
        <div class="sfera-link-block">
          <h3 class="sfera-link-title">{{ t('sfera_link_title') }}</h3>
          <p class="sfera-link-hint">{{ t('sfera_link_hint') }}</p>
          <input v-model="sferaDeviceKey" class="sfera-link-input"
                 :placeholder="t('sfera_link_device_key')" autocomplete="off" spellcheck="false" />
          <button @click="makeSferaLink" class="btn btn-primary" :disabled="sferaLinkBusy">
            {{ t('sfera_link_button') }}
          </button>
          <p v-if="sferaLinkUri" class="sfera-link-result">
            {{ t('sfera_link_ready') }}
            <a :href="sferaLinkUri" target="_blank" rel="noopener">{{ sferaLinkUri }}</a>
          </p>
          <p v-if="sferaLinkError" class="sfera-link-error">{{ sferaLinkError }}</p>
          <p class="sfera-link-hint">{{ t('sfera_install_hint') }}</p>
          <button @click="openExternalLink('https://vault-msg.ru/install-sfera.html')" class="btn">
            {{ t('sfera_install_button') }}
          </button>
        </div>
      </div>

      <!-- ВНЕШНИЙ ВИД -->
      <div v-if="activeCategory === 'appearance'" class="settings-section">
        <h2>{{ t('settings_appearance') }}</h2>
        <ThemeSelector />
        <IconPicker @icon-changed="onIconChanged" />
        <FontSelector />
      </div>

      <!-- ЧАТЫ -->
      <div v-if="activeCategory === 'chats'" class="settings-section">
        <h2>{{ t('settings_chats') }}</h2>
        <div class="setting-group">
          <label>{{ t('settings_media_quality') }}</label>
          <select v-model="localMediaQuality" @change="saveMediaQuality" class="media-quality-select">
            <option value="high">{{ t('media_high') }}</option>
            <option value="low">{{ t('media_low') }}</option>
            <option value="original">{{ t('media_original') }}</option>
          </select>
          <p class="setting-hint">{{ t('settings_media_hint') }}</p>
        </div>
        <!-- автоочистка — удалять старые
             письма с УСТРОЙСТВА (с сервера ничего не уходит; при возврате
             в чат они догрузятся по IMAP).
             -->
        <div class="setting-group">
          <label>{{ t('settings_autoclean') }}</label>
          <select v-model="localAutoclean" @change="saveAutoclean" class="media-quality-select">
            <option value="off">{{ t('autoclean_off') }}</option>
            <option value="1d">{{ t('autoclean_1d') }}</option>
            <option value="7d">{{ t('autoclean_7d') }}</option>
            <option value="30d">{{ t('autoclean_30d') }}</option>
            <option value="365d">{{ t('autoclean_365d') }}</option>
          </select>
          <p class="setting-hint">{{ t('settings_autoclean_hint') }}</p>
        </div>
        <AppBehavior />
      </div>

      <!-- ПОЧТА -->
      <div v-if="activeCategory === 'email'" class="settings-section">
        <h2>{{ t('settings_email_accounts') }}</h2>
        <EmailSettings />
        <!-- Смена почты: ключи E2E не зависят от email — можно сменить
             адрес, контакты и группы останутся. Контакты узнают новый адрес
             автоматически: broadcast-письмо несёт тот же fingerprint (ключ).
             -->
        <div class="change-email-block">
          <button @click="$emit('change-email')" class="btn btn-secondary"><Icon name="mail" :size="14" /> {{ t('settings_change_email') }}</button>
          <p class="change-email-note">{{ t('settings_change_email_note') }}</p>
        </div>
        <!-- Резервная копия: ключи + профили + пометки.
             «Экспорт резервной копии» — файл можно хранить и восстановить
             на другом устройстве / после переустановки.
             -->
        <div class="change-email-block">
          <h3 class="backup-title">{{ t('settings_backup_title') }}</h3>
          <button @click="exportBackup" :disabled="backupBusy" class="btn btn-secondary backup-btn"><Icon name="download" :size="14" /> {{ backupBusy ? '…' : t('settings_backup_export') }}</button>
          <label class="backup-import-label">
            <span class="btn btn-secondary backup-btn"><Icon name="upload" :size="14" /> {{ t('settings_backup_import') }}</span>
            <input type="file" accept=".json,application/json" class="backup-file-input" @change="importBackup" />
          </label>
          <p v-if="backupResult" class="change-email-note">{{ backupResult }}</p>
          <p class="change-email-note">{{ t('settings_backup_note') }}</p>
        </div>
        <!-- Подтверждение восстановления: свой модал вместо window.confirm().
             В Android-WebView нативные JS-диалоги не рисуются (Tauri не
             регистрирует WebViewClient.onJsDialog) и молча возвращают false —
             из-за этого importBackup() всегда отменялся. -->
        <div v-if="confirmRestore.show" class="backup-confirm-overlay" @click.self="cancelRestore">
          <div class="modal-settings backup-confirm-panel">
            <h3>{{ t('settings_restore_confirm') }}</h3>
            <p class="change-email-note">{{ confirmRestore.fileName }}</p>
            <div class="backup-confirm-actions">
              <button @click="cancelRestore" class="btn btn-secondary">{{ t('cancel') }}</button>
              <button @click="doRestore" class="btn btn-primary">{{ t('ok') }}</button>
            </div>
          </div>
        </div>
      </div>

      <!-- УВЕДОМЛЕНИЯ -->
      <div v-if="activeCategory === 'notifications'" class="settings-section">
        <h2>{{ t('settings_notifications') }}</h2>
        <div class="setting-row">
          <span>{{ t('settings_notif_system') }}</span>
          <label class="toggle"><input type="checkbox" v-model="notifSystem" /><span class="slider"></span></label>
        </div>
        <div class="setting-row">
          <span>{{ t('settings_notif_sound') }}</span>
          <label class="toggle"><input type="checkbox" v-model="notifSound" /><span class="slider"></span></label>
        </div>
        <div class="setting-row">
          <span>{{ t('settings_notif_tray') }}</span>
          <label class="toggle"><input type="checkbox" v-model="notifTray" /><span class="slider"></span></label>
        </div>
        <div class="setting-row">
          <span>{{ windowDecorations ? t('settings_window_title_shown') : t('settings_window_title_hidden') }}</span>
          <label class="toggle">
            <input type="checkbox" v-model="windowDecorations" @change="$emit('window-decorations', windowDecorations)" />
            <span class="slider"></span>
          </label>
        </div>
        <p class="setting-hint">
          {{ t('settings_window_decor_hint') }}
        </p>
      </div>

      <!-- ЗВОНКИ: тумблеры возможностей, рингтон входящего, сигнал ожидания, превью -->
      <div v-if="activeCategory === 'calls'" class="settings-section">
        <h2>{{ t('settings_calls') }}</h2>
        <!-- Переключатели самих возможностей живут здесь, а не в отдельной
             вкладке: пользователь ищет тумблер звонков в разделе «Звонки».
             Значение дефолта и форма записи — у Rust (vault-core::settings). -->
        <div class="setting-row">
          <span>{{ t('experiments_calls') }}{{ experimentsCalls ? t('experiments_calls_on') : '' }}</span>
          <label class="toggle"><input type="checkbox" v-model="experimentsCalls" @change="$emit('experiments-calls', experimentsCalls)" /><span class="slider"></span></label>
        </div>
        <p v-if="experimentsCalls" class="setting-hint">{{ t('experiments_calls_hint') }}</p>
        <div class="setting-row">
          <span>{{ t('experiments_video') }}{{ experimentsVideo ? t('experiments_video_on') : '' }}</span>
          <label class="toggle"><input type="checkbox" v-model="experimentsVideo" @change="$emit('experiments-video', experimentsVideo)" /><span class="slider"></span></label>
        </div>
        <p v-if="experimentsVideo" class="setting-hint">{{ t('experiments_video_hint') }}</p>
        <div class="setting-group">
          <label>{{ t('calls_ringtone_incoming') }}</label>
          <div class="ringtone-row">
            <select v-model="ringtoneIncoming" @change="saveRingtoneIncoming" class="media-quality-select">
              <option value="incoming">{{ t('calls_ring_vault') }}</option>
              <option value="incoming_classic">{{ t('calls_ring_classic') }}</option>
              <option value="incoming_pulse">{{ t('calls_ring_pulse') }}</option>
            </select>
            <button class="btn btn-secondary ringtone-preview" @click="previewSound(ringtoneIncoming, true)" :title="t('calls_preview')">
              <Icon name="volume" :size="16" />
            </button>
          </div>
        </div>
        <div class="setting-group">
          <label>{{ t('calls_ringtone_outgoing') }}</label>
          <div class="ringtone-row">
            <select v-model="ringtoneOutgoing" @change="saveRingtoneOutgoing" class="media-quality-select">
              <option value="outgoing">{{ t('calls_ring_vault') }}</option>
              <option value="outgoing_classic">{{ t('calls_ring_classic') }}</option>
            </select>
            <button class="btn btn-secondary ringtone-preview" @click="previewSound(ringtoneOutgoing, true)" :title="t('calls_preview')">
              <Icon name="volume" :size="16" />
            </button>
          </div>
        </div>
        <div class="setting-group">
          <label>{{ t('calls_duration') }}</label>
          <div class="ringtone-row">
            <select v-model="callDuration" @change="saveCallDuration" class="media-quality-select">
              <option :value="60">{{ t('calls_duration_60') }}</option>
              <option :value="120">{{ t('calls_duration_120') }}</option>
              <option :value="180">{{ t('calls_duration_180') }}</option>
              <option :value="300">{{ t('calls_duration_300') }}</option>
            </select>
          </div>
        </div>
        <button v-if="previewPlaying" class="btn btn-secondary" @click="stopPreview">■ {{ t('calls_stop_preview') }}</button>
        <p class="setting-hint">{{ t('calls_settings_hint') }}</p>
      </div>

      <!-- ПРИВАТНОСТЬ -->
      <div v-if="activeCategory === 'privacy'" class="settings-section">
        <h2>{{ t('settings_privacy') }}</h2>
        <div class="setting-row">
          <span>{{ t('settings_e2e') }}</span>
          <span class="badge badge-green">{{ t('settings_e2e_on') }}</span>
        </div>
        <div class="setting-row">
          <span>{{ t('settings_hide_last_seen') }}</span>
          <label class="toggle"><input type="checkbox" v-model="hideLastSeen" /><span class="slider"></span></label>
        </div>
        <!-- RuStore §5.1: политика и условия доступны ВНУТРИ приложения
             (помимо ссылки в карточке маркета). -->
        <div class="setting-row settings-link-row" role="link" tabindex="0"
             @click="openExternalLink('https://vault-msg.ru/privacy.html')">
          <span>{{ t('settings_privacy_policy') }}</span>
          <span class="settings-link-arrow">→</span>
        </div>
        <div class="setting-row settings-link-row" role="link" tabindex="0"
             @click="openExternalLink('https://vault-msg.ru/terms.html')">
          <span>{{ t('settings_terms_of_use') }}</span>
          <span class="settings-link-arrow">→</span>
        </div>

        <!-- RuStore §5.2/§3.5: «Данные и ПДн» — документы, оператор, категории
             обрабатываемых данных и контакты службы поддержки/модерации.
             Содержимое — из features/pdn-notice.js (контракт перед магазином),
             здесь только вёрстка. -->
        <div class="pdn-block">
          <h3 class="pdn-block-title">{{ t('pdn_block_title') }}</h3>
          <div v-for="link in pdnLinks" :key="link.key" class="setting-row settings-link-row"
               role="link" tabindex="0" @click="openExternalLink(link.url)">
            <span>{{ link.label }}</span>
            <span class="settings-link-arrow">→</span>
          </div>

          <div class="pdn-subtitle">{{ t('pdn_operator_title') }}</div>
          <div class="pdn-rows">
            <div v-for="row in pdnOperatorRows" :key="row.key" class="pdn-row">
              <span class="pdn-row-label">{{ row.label }}</span>
              <span class="pdn-row-value">{{ row.value }}</span>
            </div>
          </div>

          <div class="pdn-subtitle">{{ t('pdn_data_title') }}</div>
          <ul class="pdn-list">
            <li v-for="(item, i) in pdnProcessedItems" :key="i">{{ item }}</li>
          </ul>

          <div class="pdn-subtitle">{{ t('pdn_support_title') }}</div>
          <div class="setting-row settings-link-row" role="link" tabindex="0"
               @click="openExternalLink(pdnSupport.url)">
            <span>{{ pdnSupport.label }}</span>
            <span class="pdn-row-value">{{ pdnSupport.email }}</span>
          </div>
        </div>
        <div class="setting-row" style="display:block">
          <div style="display:flex;align-items:center;justify-content:space-between">
            <span>{{ t('presence_enable') }}</span>
            <label class="toggle"><input type="checkbox" v-model="presenceEnabled" @change="presenceSave" /><span class="slider"></span></label>
          </div>
          <p class="setting-hint" style="margin-top:6px">{{ t('presence_hint') }}</p>
        </div>

        <!-- Duress-защита: замок, panic-PIN, duress-PIN -->
      <div class="setting-row" style="display:block">
        <div style="margin-bottom:14px">
          <label class="toggle"><input type="checkbox" v-model="duressEnabled" @change="duressToggleLock" /><span class="slider"></span></label>
          <span style="margin-left:10px">{{ t('duress_lock_enable') }}</span>
        </div>
        <div v-if="duressEnabled" style="display:flex;flex-direction:column;gap:12px;padding-left:2px">
          <div>
            <div class="duress-label">{{ t('duress_lock_code') }}</div>
            <input v-model="duressLockCode" type="password" class="duress-input" :placeholder="t('duress_code_ph')" />
          </div>
          <div>
            <div class="duress-label">{{ t('duress_panic') }}</div>
            <input v-model="duressPanicCode" type="password" class="duress-input" :placeholder="t('duress_optional')" />
          </div>
          <div>
            <div class="duress-label">{{ t('duress_duress') }}</div>
            <input v-model="duressDuressCode" type="password" class="duress-input" :placeholder="t('duress_optional')" />
          </div>
          <div>
            <div class="duress-label">{{ t('duress_sos_text') }}</div>
            <input v-model="duressSosText" class="duress-input" :placeholder="t('sos_text_ph')" />
          </div>
          <div>
            <label class="toggle"><input type="checkbox" v-model="duressSosGeo" @change="onSosGeoChange" /><span class="slider"></span></label>
            <span style="margin-left:10px;font-size:13.5px;color:var(--text-secondary,#8b93a7)">{{ t('duress_geo') }}</span>
          </div>
          <div v-if="isAndroid">
            <label class="toggle"><input type="checkbox" v-model="duressBio" @change="onBioChange" /><span class="slider"></span></label>
            <span style="margin-left:10px;font-size:13.5px;color:var(--text-secondary,#8b93a7)">{{ t('duress_bio') }}</span>
          </div>
          <div>
            <div class="duress-label">{{ t('duress_recipients') }}</div>
            <div class="duress-contacts">
              <label v-for="c in duressContacts" :key="c" class="duress-contact">
                <input type="checkbox" :value="c" v-model="duressRecipients" />
                <span>{{ c }}</span>
              </label>
              <p v-if="!duressContacts.length" class="duress-warn">{{ t('duress_no_contacts') }}</p>
            </div>
          </div>
          <button class="btn-primary" style="align-self:flex-start;padding:8px 16px;border-radius:8px;border:none;cursor:pointer" @click="duressSave">
            {{ t('duress_save') }}
          </button>
          <div class="duress-warn">{{ t('duress_warn') }}</div>
        </div>
      </div>

      <!-- Платный тариф Pro (M2: монетизация).
           Экран показывает ТО, что подтвердил сервер: покупку обещает сервер,
           а не клиент, поэтому здесь нет «оплачено» без ответа сервера. -->
      <div class="setting-row" style="flex-direction:column;align-items:flex-start;gap:8px">
        <div style="display:flex;align-items:center;gap:8px">
          <span>{{ t('relay_pro_label') }}</span>
          <span v-if="proView.kind === 'active' || proView.kind === 'trial'"
                style="font-size:10px;letter-spacing:.6px;padding:2px 7px;border-radius:4px;background:linear-gradient(135deg,#f59e0b,#ef4444);color:#fff">PRO</span>
        </div>
        <div style="font-size:13px" :style="proView.kind === 'expired' ? 'color:#eab308' : ''">
          {{ proStatusText }}
        </div>
        <div v-if="proDetailsText" style="font-size:12px;opacity:.7">{{ proDetailsText }}</div>
        <!-- Покупка: список периодов и цены берём с сервера (/relay/plans),
             клиент не решает, сколько стоит и что можно купить (ADR-005). -->
        <!-- Надстройка «бот-профиль» (ADR-011): +500 действий в сутки для
             аккаунта бота. Включается сервером только после оплаты. -->
        <label v-if="purchasesAllowed" style="display:flex;align-items:center;gap:8px;font-size:13px;margin-top:2px">
          <input type="checkbox" v-model="proBotProfile" :disabled="proBusy" @change="proBotProfile && (proFeaturedSlot = false)">
          <span>{{ t('pro_bot_profile') }}</span>
        </label>
        <!-- Надстройка «платное размещение в каталоге ботов» (ADR-012): слот
             featured на 490 ₽/мес; взаимоисключающая с бот-профилем — сервер
             принимает одну надстройку на заказ. -->
        <label v-if="purchasesAllowed" style="display:flex;align-items:center;gap:8px;font-size:13px;margin-top:2px">
          <input type="checkbox" v-model="proFeaturedSlot" :disabled="proBusy" @change="proFeaturedSlot && (proBotProfile = false)">
          <span>{{ t('pro_featured_slot') }}</span>
        </label>
        <div v-if="purchasesAllowed" style="display:flex;gap:8px;flex-wrap:wrap;margin-top:2px">
          <button v-for="p in proPlans" :key="p.months" class="btn-primary"
                  style="padding:9px 14px;border-radius:8px;border:none;cursor:pointer"
                  :disabled="proBusy" @click="proBuy(p.months)">
            {{ proPeriodLabel(p.months) }} · {{ Math.round(p.kopecks / 100) }} ₽
          </button>
          <!-- Витрина не ответила — одна кнопка на месяц (дефолт дешёвого входа). -->
          <button v-if="!proPlans.length" class="btn-primary"
                  style="padding:9px 16px;border-radius:8px;border:none;cursor:pointer"
                  :disabled="proBusy" @click="proBuy()">
            {{ proBusy ? t('pro_buy_busy') : proActionLabel }}
          </button>
          <!-- Платёж создан, но банк/кошелёк ещё не подтвердил: показываем
               проверку вместо повторной покупки, иначе человек платит дважды. -->
          <button v-if="proPendingCheckout" class="btn-secondary"
                  style="padding:9px 14px;border-radius:8px;cursor:pointer"
                  :disabled="proBusy" @click="proCheckPayment">
            {{ proBusy ? t('pro_buy_busy') : t('pro_check_payment') }}
          </button>
        </div>
        <!-- Веб-канал: в сборке без покупок оплата на сайте. Код оплаты —
             отпечаток аккаунта: с ним платёж привязывается к этому fp, а
             приложение забирает подписку само (proRefresh → claim). -->
        <div v-if="webPayHint && proPayCode" style="display:flex;flex-direction:column;gap:6px;margin-top:4px">
          <div style="font-size:12px;opacity:.7">{{ t('pro_web_hint') }}</div>
          <div style="display:flex;gap:8px;align-items:center">
            <code style="font-size:11px;word-break:break-all;user-select:all">{{ proPayCode }}</code>
            <button class="btn-secondary"
                    style="padding:4px 10px;border-radius:6px;cursor:pointer;white-space:nowrap"
                    @click="copyProPayCode">{{ t('pro_web_copy') }}</button>
            <button class="btn-secondary"
                    style="padding:4px 10px;border-radius:6px;cursor:pointer;white-space:nowrap"
                    @click="openProPayPage">{{ t('pro_web_open') }}</button>
          </div>
        </div>
      </div>

      <!-- M2.2/M2.4: Push-релеи. Модель доставки: пользователь САМ выбирает
           режим — быстрый (релей) или прямой (только почта), с честным
           предупреждением о скорости у обоих. -->
      <div class="setting-row">
        <span>{{ t('relay_enable') }}</span>
        <label class="toggle"><input type="checkbox" v-model="relayEnabled" @change="relaySave" /><span class="slider"></span></label>
      </div>
      <!-- Что означает каждый режим — сразу под тумблером, интуитивно: -->
      <p v-if="!relayEnabled" class="setting-hint" style="margin-top:6px;color:#eab308">
        ⚠ {{ t('relay_off_warn') }}
      </p>
      <p v-else class="setting-hint" style="margin-top:6px">
        {{ t('relay_enable_hint') }}
      </p>

      <div v-if="relayEnabled" style="display:flex;flex-direction:column;gap:14px;margin-top:12px">
        <!-- Главное: подключение к нашему релею в один тап -->
        <div style="display:flex;flex-direction:column;gap:8px">
          <button class="btn-primary" style="padding:10px 16px;border-radius:8px;border:none;cursor:pointer;align-self:flex-start" @click="relayAutoRegister">
            {{ relayList.some(r => r.myToken) ? (t('relay_renew')) : (t('relay_auto')) }}
          </button>
          <!-- Промо-ключ выдаёт ТЕСТОВЫЙ токен (без суточного лимита) — это
               платная возможность мимо стора, поэтому в play-сборке поля нет.
               Сам тестовый токен никуда не девается: его выдаёт сервер (промо-
               ключ в прямой/RuStore-сборке или наша выдача по fp), а в play-
               сборке тестировщику передают готовый токен в обычное поле
               «токен релея» — это не предложение покупки. -->
          <input v-if="relayPromoOpen && purchasesAllowed" v-model="relayPromoKey" class="duress-input" :placeholder="t('relay_promo_ph')" />
          <button v-if="purchasesAllowed && !relayPromoOpen" style="background:none;border:none;color:var(--text-secondary,#8b8b9e);cursor:pointer;padding:0;font-size:12px;align-self:flex-start;text-decoration:underline" @click="relayPromoOpen = true">
            {{ t('relay_have_promo') }}
          </button>
        </div>

        <div v-if="relayNtfyLink" style="display:flex;flex-direction:column;gap:6px;padding:10px;border-radius:8px;background:rgba(245,158,11,.08)">
          <span style="font-size:12.5px">{{ t('relay_ntfy_step1') }} <a href="https://f-droid.org/packages/io.heckel.ntfy/" style="color:#f59e0b">F-Droid</a> / <a href="https://play.google.com/store/apps/details?id=io.heckel.ntfy" style="color:#f59e0b">Play</a></span>
          <span style="font-size:12.5px">{{ t('relay_ntfy_step2') }} <a :href="relayNtfyLink" style="color:#f59e0b">ntfy://…</a></span>
        </div>

        <!-- Расширенные: свой релей и токены собеседников -->
        <details>
          <summary style="cursor:pointer;font-size:13px;opacity:.75;margin-bottom:8px">{{ t('relay_advanced') }}</summary>
          <div style="display:flex;flex-direction:column;gap:12px">
            <div>
              <div class="duress-label">{{ t('relay_list') }}</div>
              <div v-for="(r, i) in relayList" :key="r.url" class="duress-contact" style="align-items:center;gap:8px">
                <span style="flex:1;font-size:12.5px">{{ r.label || r.url }}</span>
                <span :style="{color: r._health === true ? '#22c55e' : r._health === false ? '#ef4444' : 'inherit', fontSize:'12px'}" :title="t('relay_check')">{{ r._health === true ? '●' : r._health === false ? '○' : '·' }}</span>
                <button class="duress-remove" :title="t('relay_remove')" @click="relayRemoveRelay(i)">×</button>
              </div>
              <div style="display:flex;flex-direction:column;gap:8px;margin-top:8px">
                <input v-model="relayNewUrl" class="duress-input" :placeholder="t('relay_base_url_ph')" />
                <input v-model="relayNewToken" class="duress-input" type="password" :placeholder="t('relay_token_ph')" />
                <button class="btn-primary" style="padding:8px 14px;border-radius:8px;border:none;cursor:pointer;align-self:flex-start" @click="relayAddRelay">{{ t('add') }}</button>
              </div>
            </div>
            <div v-if="relayActiveUrl">
              <div class="duress-label">{{ t('relay_peer_tokens') }}</div>
              <div v-for="(tok, addr) in relayPeerTokens" :key="addr" class="duress-contact">
                <span>{{ addr }}</span>
                <button class="duress-remove" @click="relayRemovePeer(addr)">×</button>
              </div>
              <div style="display:flex;flex-direction:column;gap:8px;margin-top:8px">
                <input v-model="relayNewPeerAddr" class="duress-input" :placeholder="t('relay_peer_addr_ph')" />
                <input v-model="relayNewPeerToken" class="duress-input" type="password" :placeholder="t('relay_peer_token_ph')" />
                <button class="btn-primary" style="padding:8px 14px;border-radius:8px;border:none;cursor:pointer;align-self:flex-start" @click="relayAddPeer">{{ t('add') }}</button>
              </div>
            </div>
            <p class="duress-warn">{{ t('relay_note') }}</p>
          </div>
        </details>
      </div>

      <!-- M2.3: экономный режим -->
      <div class="setting-row" style="margin-top:18px;flex-wrap:wrap;row-gap:8px">
        <span style="flex:1;min-width:60%">{{ t('eco_mode') }}</span>
        <label class="toggle"><input type="checkbox" v-model="ecoMode" @change="ecoSave" /><span class="slider"></span></label>
      </div>
      <p class="setting-hint" style="margin-top:6px">{{ t('eco_mode_hint') }}</p>
      </div>

      <!-- ЯЗЫК -->
      <div v-if="activeCategory === 'language'" class="settings-section">
        <h2>{{ t('settings_language') }}</h2>
        <LanguageSelector />
      </div>

      <!-- ПОМОЩЬ -->
      <div v-if="activeCategory === 'help'" class="settings-section">
        <h2>{{ t('settings_help') }}</h2>
        <div class="help-links">
          <a href="https://vault-msg.ru" target="_blank"><Icon name="book" :size="15" /> {{ t('settings_docs') }}</a>
          <!-- RuStore §3.5: контакт службы поддержки/модерации — ящик оператора
               на домене проекта (support@vault-msg.tech), а не личный адрес. -->
          <a :href="pdnSupport.url"><Icon name="bug" :size="15" /> {{ t('settings_report_bug') }}</a>
          <div class="update-check">
            <button
              class="update-btn"
              :disabled="updateChecking"
              @click="checkForUpdates"
            >
              <Icon v-if="!updateChecking" name="refresh" :size="14" /> {{ updateChecking ? t('update_checking') : t('update_check_btn') }}
            </button>
            <template v-if="updateAvailable">
              <div class="update-banner">
                <span class="update-badge">{{ t('update_new') }} v{{ updateInfo.version }}</span>
                <button class="update-download-btn" @click="openDownloadPage">{{ t('update_download') }}</button>
              </div>
              <p v-if="updateInfo.changelog" class="update-changelog">{{ updateInfo.changelog }}</p>
            </template>
            <p v-else-if="updateStatus" :class="['update-status', { 'update-status-err': updateStatusIsErr }]">{{ updateStatus }}</p>
          </div>
          <!-- Обратная связь: письмо через SMTP пользователя (serverless-путь) -->
          <div class="feedback-block">
            <textarea
              v-model="feedbackText"
              class="feedback-input"
              rows="3"
              :placeholder="t('feedback_placeholder')"
            ></textarea>
            <div class="feedback-row">
              <button
                class="update-btn"
                :disabled="feedbackSending || !feedbackText.trim()"
                @click="sendFeedback"
              >
                <Icon v-if="!feedbackSending" name="send" :size="14" /> {{ feedbackSending ? t('feedback_sending') : t('feedback_send') }}
              </button>
              <span v-if="feedbackStatus" :class="['update-status', { 'update-status-err': feedbackStatusIsErr }]">{{ feedbackStatus }}</span>
            </div>
          </div>
          <div v-if="appVersion" class="version">Vault v{{ appVersion }}</div>
        </div>
      </div>

      <!-- ОЧИСТИТЬ ДАННЫЕ -->
      <div v-if="activeCategory === 'clear'" class="settings-section">
        <h2>{{ t('settings_clear') }}</h2>
        <div class="danger-zone">
          <p>{{ t('settings_clear_warning') }}</p>
          <button @click="clearLocalData" class="danger-btn">{{ t('settings_clear_btn') }}</button>
        </div>
        <!-- RuStore §5.4: удаление учётной записи без обращения в поддержку -->
        <div class="danger-zone" style="margin-top:16px">
          <p style="margin-bottom:6px;font-weight:600">{{ t('settings_delete_account') }}</p>
          <p>{{ t('settings_delete_account_warning') }}</p>
          <button @click="deleteAccount" class="danger-btn">{{ t('settings_delete_account_btn') }}</button>
        </div>
      </div>
    </div>
  </div>
</template>

<script>
import { useI18n } from '../i18n.js';
import { invoke } from '@tauri-apps/api/core';
import { openUrl as shellOpen } from '@tauri-apps/plugin-opener';
import { notificationsEnabled, setNotificationsEnabled } from '../notify.js';
import * as relayClient from '../relay-client.js';
import { copyTextToClipboard } from '../clipboard.js';
import {
  api, db, duressApi, accountNamespace,
  EXP_CALLS_FLAG, EXP_VIDEO_FLAG, ProPlan, PdnNotice, uiStore,
} from '../settings-service.js';
import AvatarUpload from './AvatarUpload.vue';
import Icon from './Icon.vue';
import ThemeSelector from './ThemeSelector.vue';
import IconPicker from './IconPicker.vue';
import FontSelector from './FontSelector.vue';
import AppBehavior from './AppBehavior.vue';
import LanguageSelector from './LanguageSelector.vue';
import EmailSettings from './EmailSettings.vue';

export default {
  name: 'SettingsPage',
  components: { AvatarUpload, ThemeSelector, IconPicker, FontSelector, AppBehavior, LanguageSelector, EmailSettings, Icon },
  props: {
    email: String, userAvatarUrl: String, displayName: String, bio: String,
    // Раздел, который надо открыть сразу (paywall-баннер ведёт в тарифы):
    // пустая строка — обычное поведение (профиль).
    startSection: { type: String, default: '' },
  },
  emits: ['avatar-update', 'logout', 'icon-changed', 'name-update', 'change-email', 'bio-save', 'experiments-calls', 'experiments-video', 'autoclean-change', 'eco-mode', 'relay-enabled', 'keys-changed', 'pro-state'],
  setup() { const { t, currentLocale } = useI18n(); return { t, currentLocale }; },
  data() {
    return {
      // Связывание Sfera (ADR-009)
      sferaDeviceKey: '',
      sferaLinkUri: '',
      sferaLinkError: '',
      sferaLinkBusy: false,
      // Duress
      duressEnabled: false,
      duressLockCode: '',
      duressPanicCode: '',
      duressDuressCode: '',
      duressSosText: '',
      duressSosGeo: false,
      duressBio: false,
      isAndroid: /android/i.test(navigator.userAgent),
      duressContacts: [],
      duressRecipients: [],
      // M2.2: релеи (список)
      relayEnabled: false,
      // M2.3: экономный режим
      ecoMode: false,
      relayList: [],
      relayActive: 0,
      relayActiveUrl: '',
      relayPeerTokens: {},
      relayNewPeerAddr: '',
      relayNewPeerToken: '',
      relayNewUrl: '',
      relayNewToken: '',
      relayNtfyLink: '',
      relayPromoOpen: false,
      relayPromoKey: '',
      // Платный тариф Pro (M2: монетизация). Состояние — то, что подтвердил
      // сервер (плюс офлайн-грейс, когда сервер недоступен).
      proState: null,
      proBusy: false,
      // Чекаут, по которому платёж создан, но сервер ещё не подтвердил оплату.
      // Непустое значение = на экране есть кнопка «Проверить оплату».
      proPendingCheckout: '',
      // fp аккаунта — «код оплаты» для веб-канала (покупка на сайте).
      proPayCode: '',
      // Витрина тарифов — ОТ СЕРВЕРА (/relay/plans): [{plan, months, kopecks,
      // amount, currency}, …]. Клиент не хранит и не считает цены сам (ADR-005):
      // что отдаст реле, то и показываем; пусто — значит сеть не ответила, и
      // кнопка откатывается на одиночный «Купить Pro» на месяц.
      proPlans: [],
      // Тумблер надстройки «бот-профиль»: по умолчанию выключен — это
      // осознанная доплата, а не скрытая галочка.
      proBotProfile: false,
      proFeaturedSlot: false,
      // Мобильный режим: на телефоне список разделов и контент
      // отдельные «экраны» (v-show), на десктопе оба видны всегда.
      isMobile: window.matchMedia('(max-width: 767px)').matches,
      // На мобильном стартуем со списка разделов, на десктопе — «Профиль».
      // startSection приходит извне (баннер «лимит исчерпан»): он важнее
      // дефолта и мобильного «закрытого» состояния — человек нажал кнопку.
      activeCategory: this.startSection || (window.matchMedia('(max-width: 767px)').matches ? '' : 'profile'),
      localDisplayName: this.displayName || '',
      localBio: this.bio || '',
      localMediaQuality: 'high',
      // период автоочистки ('off'|'1d'|'7d'|'30d'|'365d').
      localAutoclean: 'off',
      experimentsCalls: false,
      experimentsVideo: false,
      notifSound: true,
      // RELEASE-PREP: проверка обновлений через latest.json.
      appVersion: '',
      updateChecking: false,
      updateAvailable: false,
      updateStatus: '',
      updateStatusIsErr: false,
      updateInfo: { version: '', changelog: '', apk_url: '', desktop_url: '' },
      // Обратная связь: письмо через SMTP пользователя.
      feedbackText: '',
      feedbackSending: false,
      feedbackStatus: '',
      feedbackStatusIsErr: false,
      notifTray: true,
      // Заголовок окна: значение приходит из App.vue (kv + умолчание среды).
      windowDecorations: true,
      notifSystem: notificationsEnabled(),
      hideLastSeen: false,
      presenceEnabled: false,
      categories: [
        // Подпись не храним: заголовок берётся из локали по id
        // (`settings_<id>`), иначе при смене языка меню оставалось прежним.
        { id: 'profile', icon: 'user' },
        { id: 'appearance', icon: 'palette' },
        { id: 'chats', icon: 'chat' },
        { id: 'calls', icon: 'phone' },
        { id: 'email', icon: 'mail' },
        { id: 'notifications', icon: 'bell' },
        { id: 'privacy', icon: 'lock' },
        { id: 'language', icon: 'globe' },
        { id: 'help', icon: 'help' },
        { id: 'clear', icon: 'trash' }
      ],
      // Звонки: выбранные рингтоны (имена WAV без ring_/.wav).
      ringtoneIncoming: 'incoming',
      ringtoneOutgoing: 'outgoing',
      // Длительность гудка в СЕКУНДАХ (60/120/180/300). Нативная сторона
      // хранит то же значение в МИЛЛИСЕКУНДАХ (prefs call_ring_duration).
      callDuration: 180,
      previewPlaying: false,
      backupBusy: false,
      backupResult: '',
      // Импорт копии: своё подтверждение (нативный confirm() на Android
      // не рисуется и всегда «отменял» восстановление).
      confirmRestore: { show: false, fileName: '' },
    };
  },
  created() {
    // Служебное поле (вне data(), без реактивности): File, выбранный для
    // восстановления, ждёт подтверждения в модале.
    this._pendingBackup = null;
  },
  watch: {
    // Персист переключателя «Системные уведомления» (notify.js читает его
    // при каждом вызове notifyNewMessage).
    notifSystem(on) { setNotificationsEnabled(on); },
  },
  async mounted() {
    // Версия приложения для отображения в «Помощи» (без клика «Проверить»).
    try {
      const { getVersion } = await import('@tauri-apps/api/app');
      this.appVersion = await getVersion();
    } catch (e) { /* dev-окружение без Tauri — остаётся data-дефолт */ }
    // Настройки чатов/экспериментов (kv_store)
    try {
      this.localMediaQuality = (await db.kvGet('anon', 'media-quality')) || 'high';
      this.localAutoclean = (await db.kvGet('anon', 'autoclean-period')) || 'off';
      // Тумблеры возможностей: значение отдаёт Rust (vault-core::settings),
      // ошибок чтения не подменяем — остаётся показанное.
      const calls = await api.settingsFlag(EXP_CALLS_FLAG);
      if (calls !== null) this.experimentsCalls = calls;
      const video = await api.settingsFlag(EXP_VIDEO_FLAG);
      if (video !== null) this.experimentsVideo = video;
      this.ecoMode = (await db.kvGet('anon', 'eco-mode')) === '1';
      // Presence (M2): per-account тумблер heartbeat-зелёной точки.
      this.presenceEnabled = (await db.kvGet(await accountNamespace(this.email), 'presence-enabled')) === '1';
      // Звонки: выбранные рингтоны.
      this.ringtoneIncoming = (await db.kvGet('anon', 'call-ringtone-incoming')) || 'incoming';
      this.ringtoneOutgoing = (await db.kvGet('anon', 'call-ringtone-outgoing')) || 'outgoing';
      // Длительность гудка (секунды). Значение из опций — Number, а kv
      // отдаёт строку: приводим и клампим, иначе select не покажет выбранное.
      try {
        const dsec = parseInt(await db.kvGet('anon', 'call-ring-duration'), 10);
        if (Number.isFinite(dsec) && dsec > 0) this.callDuration = dsec;
      } catch (e) { /* дефолт 180 */ }
      // Duress: восстановить состояние тумблера из конфига — иначе
      // после перезапуска тумблер выглядит выключенным, даже если замок активен.
      try {
        const dcfg = await duressApi.getConfig();
        this.duressEnabled = !!(dcfg && dcfg.lock_enabled && dcfg.lock_hash);
        if (this.duressEnabled) {
          this.duressSosText = dcfg.sos_text || '';
          this.duressSosGeo = !!dcfg.sos_geo;
          this.duressBio = !!dcfg.bio_enabled;
          this.duressRecipients = [...(dcfg.sos_recipients || [])];
          const all = await api.getContacts();
          this.duressContacts = (all || []).map(c => c.email).filter(Boolean);
        }
      } catch (e) { /* ignore */ }
      // M2.2: список релеев (per-account).
      try {
        const rs = await relayClient.getSettings(this.email || 'anon');
        this.relayEnabled = rs.enabled;
        this.relayList = rs.relays.map(r => ({ ...r }));
        this.relayActive = rs.active;
        this.relayRefreshPeersView();
      } catch (e) { /* ignore */ }
      // Состояние платного тарифа (Pro). Ошибка не критична: без него экран
      // покажет «бесплатный тариф» — это правда, а не поломка.
      try { await this.proRefresh(); } catch (e) { /* ignore */ }
      // Витрина тарифов для кнопок покупки. Только там, где покупка вообще
      // разрешена каналом (в Play-сборке флаг VITE_NO_PURCHASES — запрос не нужен).
      try {
        if (ProPlan.purchasesAllowed()) {
          const pl = await relayClient.purchasePlans();
          this.proPlans = (pl && pl.plans) || [];
        }
      } catch (e) { /* без витрины — одиночная кнопка на месяц */ }
      // Код оплаты для веб-канала — только там, где магазин разрешает
      // показывать внешнюю оплату (RuStore); в Play-сборке блока нет.
      if (this.webPayHint) {
        try { this.proPayCode = await relayClient.myFingerprint(this.email || 'anon') || ''; } catch (e) { /* нет кода — нет блока */ }
      }
    } catch (e) { /* ignore */ }
  },
  computed: {
    // Вид экрана тарифа — ПРАВИЛО фичи features/pro-plan.js, а не логика
    // компонента (ADR-001: правило одно, чтобы экран настроек, заголовок чата
    // и офлайн-грейс показывали одно и то же).
    proView() {
      return ProPlan.proView(this.proState, Math.floor(Date.now() / 1000));
    },
    proStatusText() { return ProPlan.proStatusText(this.proView, this.t); },
    proActionLabel() { return ProPlan.proActionLabel(this.proView, this.t); },
    // Покупка и промо-ключ — только в сборке, где канал это разрешает
    // (Play-сборка: флаг VITE_NO_PURCHASES=1). Статус подписки показываем
    // всегда: это то, что подтвердил сервер, а не предложение покупки.
    purchasesAllowed() { return ProPlan.purchasesAllowed(); },
    // Код оплаты и подсказка про сайт — только в сборке, где магазин это
    // допускает (RuStore — да, Play — нет: внешний платёж запрещён политикой).
    webPayHint() { return ProPlan.webPayHintEnabled(); },
    proDetailsText() {
      return ProPlan.proDetailsText(this.proView, this.t, this.currentLocale);
    },
    // «Данные и ПДн» (§5.2/§3.5): состав блока решает фича, компонент рисует.
    pdnLinks() { return PdnNotice.settingsLinks(this.t); },
    pdnSupport() { return PdnNotice.supportLink(this.t); },
    pdnOperatorRows() { return PdnNotice.operatorFields(this.t); },
    pdnProcessedItems() { return PdnNotice.processedItems(this.t); },
  },
  methods: {
    // ── Платный тариф Pro (M2: монетизация) ────────────────────
    // Перечитать состояние подписки: сперва локально (грейс держит и при
    // недоступном сервере), затем у сервера — он источник правды.
    async proRefresh() {
      // Сначала молча забираем веб-покупку: если на сайте оплатили по нашему
      // коду, сервер выдаёт токен, и состояние ниже уже будет «Pro активен».
      // Ошибка получки не важна: экран покажет последнее подтверждённое.
      try { await relayClient.purchaseClaim(this.email || 'anon'); } catch (e) { /* ignore */ }
      try {
        const st = await relayClient.proState(this.email || 'anon');
        this.proState = st;
        const info = await relayClient.fetchTokenInfo(this.email || 'anon');
        if (info && !info.expired) {
          this.proState = { ...st, ...info, offline: false };
        }
        // Сообщаем наверх: бейдж Pro в шапке чата читает состояние у
        // владельца (relay-store), а не из своей копии. Две копии состояния
        // разошлись бы: экран показал бы «Pro активен», а шапка — нет.
        this.$emit('pro-state', this.proState);
      } catch (e) { /* офлайн: показываем последнее известное состояние */ }
    },
    // Подпись периода кнопки. Локализация месяца/года — это представление, а не
    // решение о цене: срок и цену даёт сервер, мы лишь переводим «1/12 месяцев»
    // в слово.
    proPeriodLabel(m) {
      if (m === 1) return this.t('pro_period_month');
      if (m === 12) return this.t('pro_period_year');
      // 0 месяцев — пожизненная покупка: подпись «навсегда», а не «0 мес.».
      if (m === 0) return this.t('pro_period_lifetime');
      return this.t('pro_period_months', { n: m });
    },
    async proBuy(months) {
      if (this.proBusy) return;
      this.proBusy = true;
      try {
        const r = await ProPlan.buyPro({
          months,
          botProfile: this.proBotProfile,
          featuredSlot: this.proFeaturedSlot,
          checkout: (plan, m, addon) => relayClient.purchaseCheckout(this.email || 'anon', plan, m, this.currentLocale, addon),
          verify: (id) => relayClient.purchaseVerify(this.email || 'anon', id),
          open: (url) => this.openExternalLink(url),
          sleep: (ms) => new Promise((r) => setTimeout(r, ms)),
          refresh: () => this.proRefresh(),
          toast: (m) => uiStore.toast(m),
          tr: (k, p) => this.t(k, p),
        });
        // Платёж создан, но не подтверждён — держим чекаут, чтобы «Проверить
        // оплату» спрашивала сервер по нему, а не создавала вторую покупку.
        this.proPendingCheckout = (r && r.pending) ? (r.checkoutId || '') : '';
      } finally {
        this.proBusy = false;
      }
    },
    async proCheckPayment() {
      if (this.proBusy || !this.proPendingCheckout) return;
      this.proBusy = true;
      try {
        const r = await ProPlan.checkPending({
          checkoutId: this.proPendingCheckout,
          verify: (id) => relayClient.purchaseVerify(this.email || 'anon', id),
          refresh: () => this.proRefresh(),
          toast: (m) => uiStore.toast(m),
          tr: (k, p) => this.t(k, p),
        });
        // Ожидание снимаем при любом окончательном ответе (оплачено, истёк,
        // отклонён). Пока платёж в силе — кнопка остаётся.
        if (!r || !r.pending) this.proPendingCheckout = '';
      } finally {
        this.proBusy = false;
      }
    },
    // Копирование кода оплаты: фолбэк execCommand — внутри примитива
    // clipboard.js (в WebView clipboard API бывает недоступен).
    async copyProPayCode() {
      const ok = await copyTextToClipboard(this.proPayCode);
      uiStore.toast(ok ? this.t('pro_web_copied') : this.t('pro_web_copy_fail'));
    },
    async openProPayPage() {
      const base = this.currentLocale === 'en'
        ? 'https://vault-msg.tech/pay.html'
        : 'https://vault-msg.ru/pay.html';
      await this.openExternalLink(base + '?fp=' + encodeURIComponent(this.proPayCode || ''));
    },
    // ── M2.2: релеи (список с фолбэком) ─────────────────────
    async relayRefreshPeersView() {
      const rs = await relayClient.getSettings(this.email || 'anon');
      const active = rs.relays[rs.active];
      this.relayActiveUrl = active ? active.url : '';
      this.relayPeerTokens = (rs.peers && active && rs.peers[active.url]) || {};
    },
    async ecoSave() {
      try {
        await db.kvSet('anon', 'eco-mode', this.ecoMode ? '1' : '0');
        // Запоминаем ВЫБОР пользователя: ручное выключение тумблера
        // блокирует автоматическое включение эко от живого релея
        // («не выключен пользователем» — приоритет ручной настройки).
        if (!this.ecoMode) await db.kvSet('anon', 'eco-user-disabled', '1');
        else await db.kvSet('anon', 'eco-user-disabled', '0');
        // Применение — живое: сообщаем ядру (App слушает kv-событие простым полем)
        this.$emit('eco-mode', this.ecoMode);
      } catch (e) { /* kv */ }
    },
    // Presence (M2): тумблер «Показывать, что я онлайн». Ядро (App) запускает
    // или глушит heartbeat-таймер; kv пишет и сам App-обработчик (per-account).
    async presenceSave() {
      this.$emit('presence-enabled', this.presenceEnabled);
    },
    async relaySave() {
      try {
        await relayClient.setEnabled(this.email || 'anon', this.relayEnabled);
        // Живое применение: App кэширует relayEnabled для гейтов
        // автообмена токенами (env.tok) — иначе после выключения здесь
        // конверты продолжали бы нести токен до перезапуска.
        this.$emit('relay-enabled', this.relayEnabled);
      } catch (e) { /* kv недоступен */ }
    },
    async relayAddRelay() {
      const url = (this.relayNewUrl || '').trim();
      const token = (this.relayNewToken || '').trim();
      if (!url) return;
      try {
        await relayClient.addRelay(this.email || 'anon', url, token, '');
        this.relayNewUrl = ''; this.relayNewToken = '';
        const rs = await relayClient.getSettings(this.email || 'anon');
        this.relayList = rs.relays.map(r => ({ ...r }));
        this.relayActive = rs.active;
        this.relayRefreshPeersView();
      } catch (e) { alert(e && e.message || e); }
    },
    // M2.4: авто-получение read-токена на нашем релее (freemium, rate-limit
    // 3/день на сервере). Токен = адрес очереди + ntfy-topic.
    async relayAutoRegister() {
      try {
        const base = 'https://vault-msg.ru';
        const promo = (this.relayPromoKey || '').trim();
        // fp — привязка «один токен = один аккаунт» (анти-шаринг).
        let fp = '';
        try {
          const crypto = await import('../crypto.js');
          fp = await crypto.default.fingerprint();
        } catch (e) { /* опционально */ }
        const r = await fetch(base + '/relay/register', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ ...(promo ? { promo } : {}), fp: fp || '' }),
        });
        const dataUnlimited = (await r.clone().json().catch(() => ({}))).unlimited;
        if (!r.ok) { alert('register: HTTP ' + r.status); return; }
        const d = await r.json();
        const url = base + '/relay';
        const rs = await relayClient.getSettings(this.email || 'anon');
        const list = rs.relays.filter(x => x.url !== url);
        list.unshift({ url, myToken: d.token, label: 'Vault' });
        await relayClient.saveRelays(this.email || 'anon', list);
        await relayClient.setEnabled(this.email || 'anon', true);
        this.relayEnabled = true;
        const rs2 = await relayClient.getSettings(this.email || 'anon');
        this.relayList = rs2.relays.map(r => ({ ...r }));
        this.relayActive = rs2.active;
        this.relayNtfyLink = 'ntfy://' + 'ntfy.vault-msg.ru/' + d.topic;
        this.relayPromoKey = '';
        // Текст честный относительно выданного токена: установочный живёт
        // 10 лет и имеет суточную квоту Free (не «30 дней»), тестовый/промо —
        // 10 лет без ограничения. Квоту Free не дублируем числом: её предел
        // задаётся сервером и показан на экране тарифа.
        // ntfy-клиент нужен на Android; на десктопе та же строка лишняя — поэтому
        // подсказка отдельным ключом, а не склейкой с основным текстом.
        alert(dataUnlimited
          ? this.t('relay_token_test_ok') + ' ' + this.t('relay_ntfy_hint')
          : this.t('relay_token_ok', { screen: this.t('relay_pro_label') }) + ' ' + this.t('relay_ntfy_hint'));
      } catch (e) { alert('register failed: ' + (e && e.message || e)); }
    },
    async relayRemoveRelay(i) {
      const list = [...this.relayList];
      const gone = list.splice(i, 1);
      await relayClient.saveRelays(this.email || 'anon', list.map(({ _health, ...r }) => r));
      this.relayList = list;
      const rs = await relayClient.getSettings(this.email || 'anon');
      this.relayActive = rs.active;
      this.relayRefreshPeersView();
    },
    async relayAddPeer() {
      const addr = (this.relayNewPeerAddr || '').trim().toLowerCase();
      const tok = (this.relayNewPeerToken || '').trim();
      if (!addr || !tok || !addr.includes('@') || !this.relayActiveUrl) return;
      await relayClient.setPeerToken(this.email || 'anon', this.relayActiveUrl, addr, tok);
      this.relayNewPeerAddr = '';
      this.relayNewPeerToken = '';
      this.relayRefreshPeersView();
    },
    async relayRemovePeer(addr) {
      if (!this.relayActiveUrl) return;
      await relayClient.setPeerToken(this.email || 'anon', this.relayActiveUrl, addr, null);
      this.relayRefreshPeersView();
    },
    // ── RELEASE-PREP: проверка обновлений ─────────────────
    // Rust-команда check_app_update сравнивает semver-численно и возвращает
    // latest.json только если версия новее текущей. Скачивание — через
    // браузер на страницу релизов (t('update_download') → shell-open).
    // ── Duress ─────────────────────────────────────────────
    async duressToggleLock() {
      try {
        const cfg = await duressApi.getConfig();
        if (this.duressEnabled) {
          // Включили: тянем существующий конфиг (если уже настраивали)
          this.duressSosText = cfg.sos_text || '';
          this.duressSosGeo = !!cfg.sos_geo;
          this.duressBio = !!cfg.bio_enabled;
          this.duressRecipients = [...(cfg.sos_recipients || [])];
          const all = await api.getContacts();
          this.duressContacts = (all || []).map(c => c.email).filter(Boolean);
          // Если коды уже были заданы ранее — сразу включаем замок (не заставляем
          // повторно вводить): иначе тумблер выглядит «слетевшим».
          if (cfg.lock_hash) {
            cfg.lock_enabled = true;
            await duressApi.saveConfig(cfg);
          }
        } else {
          // Выключили: lock_enabled=false, остальное сохраняем
          cfg.lock_enabled = false;
          await duressApi.saveConfig(cfg);
        }
      } catch (e) {
        console.warn('[duress] toggle failed:', e);
      }
    },
    onSosGeoChange(on) {
      if (on && /android/i.test(navigator.userAgent)) {
        // Мост в MainActivity: runtime-запрос ACCESS_FINE_LOCATION
        try { window.__vaultRequestGeo && window.__vaultRequestGeo(); } catch (e) { /* ignore */ }
      }
    },
    // писал только duressSave — требовал повторного ввода кода разблокировки;
    // юзер переключал тумблер и выходил, bio не доезжал до prefs → замок
    // открывался без предложения отпечатка.
    async onBioChange() {
      try {
        const cfg = await duressApi.getConfig();
        cfg.bio_enabled = this.isAndroid && this.duressBio;
        await duressApi.saveConfig(cfg);
        console.log('[duress] bio toggle saved, bio_enabled =', cfg.bio_enabled);
      } catch (e) {
        console.warn('[duress] bio toggle save failed:', e);
      }
    },
    async duressSave() {
      try {
        const cfg = await duressApi.getConfig();
        // Пустое поле кода = «без изменений» (hash сохраняется из cfg):
        // иначе повторное сохранение (после очистки полей) валидилось по
        // пустому коду, сбрасывало тумблер и стирало panic/duress-коды.
        if (this.duressLockCode) {
          if (this.duressLockCode.length < 4) {
            alert(this.t('duress_err_short'));
            return;
          }
          cfg.lock_hash = await duressApi.hashSecret(this.duressLockCode);
        } else if (!cfg.lock_hash) {
          alert(this.t('duress_err_short'));
          this.duressEnabled = false; // замок реально не настроен
          return;
        }
        if (this.duressPanicCode) {
          if (this.duressPanicCode === this.duressLockCode) {
            alert(this.t('duress_err_same'));
            return;
          }
          cfg.panic_hash = await duressApi.hashSecret(this.duressPanicCode);
        }
        if (this.duressDuressCode) {
          if (this.duressDuressCode === this.duressLockCode ||
              this.duressDuressCode === this.duressPanicCode) {
            alert(this.t('duress_err_same'));
            return;
          }
          cfg.duress_hash = await duressApi.hashSecret(this.duressDuressCode);
        }
        cfg.lock_enabled = this.duressEnabled;
        cfg.sos_text = this.duressSosText || '';
        cfg.sos_geo = this.duressSosGeo;
        cfg.bio_enabled = this.isAndroid && this.duressBio;
        // Получатели SOS: пока из существующих контактов через запятую (этап 3 — UI-выбор)
        cfg.sos_recipients = [...this.duressRecipients];
        await duressApi.saveConfig(cfg);
        console.log('[duress] config saved, lock_enabled =', cfg.lock_enabled);
        alert(this.t('duress_saved'));
        // Очистить введённое в память
        this.duressLockCode = ''; this.duressPanicCode = ''; this.duressDuressCode = '';
      } catch (e) {
        alert('Duress save failed: ' + (e && e.message || e));
      }
    },
    async checkForUpdates() {
      this.updateChecking = true;
      this.updateAvailable = false;
      this.updateStatus = '';
      this.updateStatusIsErr = false;
      try {
        // Реальная версия из tauri.conf (не хардкод в data).
        const { getVersion } = await import('@tauri-apps/api/app');
        this.appVersion = await getVersion();
      } catch (e) { /* dev-окружение без Tauri — остаётся data-дефолт */ }
      try {
        const res = await invoke('check_app_update', { currentVersion: this.appVersion });
        if (res) {
          this.updateInfo = {
            version: res.version || '',
            changelog: res.changelog || '',
            apk_url: res.apk_url || '',
            desktop_url: res.desktop_url || '',
          };
          this.updateAvailable = true;
        } else {
          this.updateStatus = this.t('update_uptodate').replace('{v}', this.appVersion);
        }
      } catch (e) {
        this.updateStatus = this.t('update_error');
        this.updateStatusIsErr = true;
      } finally {
        this.updateChecking = false;
      }
    },
    // «Обновить»: Android-сборка обновляется из магазина приложений
    // (RuStore/NashStore/Google Play) — market-ссылка на карточку пакета.
    // Установка из магазина поверх старой версии сохраняет данные
    // пользователя (контакты, настройки, чаты, каналы); скачивание APK с
    // сайта — только запасной путь для десктопа/сборок без магазина.
    async openDownloadPage() {
      const isAndroid = /android/i.test(navigator.userAgent);
      if (isAndroid) {
        try {
          await invoke('android_open_url', { url: 'market://details?id=com.vault.vault' });
          return;
        } catch (e) {
          console.warn('[settings] store update link failed, fallback to release page:', e);
        }
      }
      const url = (isAndroid && this.updateInfo.apk_url) ||
        this.updateInfo.desktop_url ||
        'https://vault-msg.ru';
      await this.openExternalLink(url);
    },
    // Внешняя ссылка (релизы, политика конфиденциальности, условия): window.open
    // в Tauri WebView молча НЕ открывает внешние ссылки — Android ведём
    // НАТИВНОЙ командой android_open_url (Rust→JNI→VaultForegroundService
    // .openUrlCompat→ACTION_VIEW), desktop — anchor-click, фолбэк системный
    // opener-плагин (shell:allow-open в capabilities).
    async openExternalLink(url) {
      if (/android/i.test(navigator.userAgent)) {
        try {
          await invoke('android_open_url', { url });
        } catch (e) {
          console.warn('[settings] android_open_url failed:', e);
        }
        return;
      }
      try {
        const a = document.createElement('a');
        a.href = url;
        a.target = '_blank';
        a.rel = 'noopener';
        document.body.appendChild(a);
        a.click();
        a.remove();
      } catch (e) {
        console.warn('anchor click failed:', e);
        shellOpen(url).catch((e2) => console.warn('shellOpen failed:', e2));
      }
    },
    async sendFeedback() {
      const text = this.feedbackText.trim();
      if (!text || this.feedbackSending) return;
      this.feedbackSending = true;
      this.feedbackStatus = '';
      this.feedbackStatusIsErr = false;
      try {
        let ver = this.appVersion;
        try {
          const { getVersion } = await import('@tauri-apps/api/app');
          ver = await getVersion();
        } catch (e) { /* dev-окружение без Tauri */ }
        const sent = await this._feedbackPost({
          text, version: ver, account: this.email || '', ua: navigator.userAgent,
        });
        if (!sent) {
          const body = text + '\n\n—\nVault v' + ver + '\n' + navigator.userAgent +
            (this.email ? '\nAccount: ' + this.email : '');
          await invoke('email_send', {
            to: PdnNotice.PDN_SUPPORT_EMAIL,
            subject: '[feedback] v' + ver,
            body,
          });
        }
        this.feedbackStatus = this.t('feedback_sent');
        this.feedbackText = '';
      } catch (e) {
        this.feedbackStatus = this.t('feedback_err') + ': ' + (e.message || e);
        this.feedbackStatusIsErr = true;
      } finally {
        this.feedbackSending = false;
      }
    },
    // Основной канал — сервер (структурированно, без SMTP-настроек).
    // false = недоступен → вызывающий делает email fallback.
    async _feedbackPost(payload) {
      const ctrl = new AbortController();
      const timer = setTimeout(() => ctrl.abort(), 8000);
      try {
        const r = await fetch('https://vault-msg.ru/api/feedback', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(payload),
          signal: ctrl.signal,
        });
        return r.ok;
      } catch (e) {
        return false;
      } finally {
        clearTimeout(timer);
      }
    },
    async saveDisplayName() {
      // Имя — настройка аккаунта: хранится в kv_store (db.kvSet), не localStorage.
      try { await api.setDisplayName(this.localDisplayName); } catch (e) { console.error(e); }
      this.$emit('name-update', this.localDisplayName);
    },
    async saveMediaQuality() {
      try {
        await db.kvSet('anon', 'media-quality', this.localMediaQuality);
      } catch (e) { /* ignore */ }
    },
    // событие autoclean-change).
    async saveAutoclean() {
      try {
        await db.kvSet('anon', 'autoclean-period', this.localAutoclean);
      } catch (e) { /* ignore */ }
      this.$emit('autoclean-change', this.localAutoclean);
    },
    // ── Звонки: сохранение + превью рингтонов ──────────────────
    // syncCallPrefsAndroid дублирует ВСЕ три настройки звонка в Android
    // SharedPreferences (vault_prefs) через таури-команду sync_call_prefs —
    // иначе при СМАХНУТОМ приложении (JS мёртв) нативный FGS играл бы
    // системный рингтон и считал 180с в обход настроек. Вызывается из всех
    // трёх сохранений — в prefs пишем полный снимок, поэтому порядок
    // сохранения неважен.
    async syncCallPrefsAndroid() {
      try {
        await api.syncCallPrefs(
          this.ringtoneIncoming, this.ringtoneOutgoing, this.callDuration * 1000
        );
      } catch (e) { /* desktop — no-op */ }
    },
    async saveRingtoneIncoming() {
      try { await db.kvSet('anon', 'call-ringtone-incoming', this.ringtoneIncoming); } catch (e) { /* ignore */ }
      await this.syncCallPrefsAndroid();
    },
    async saveRingtoneOutgoing() {
      try { await db.kvSet('anon', 'call-ringtone-outgoing', this.ringtoneOutgoing); } catch (e) { /* ignore */ }
      await this.syncCallPrefsAndroid();
    },
    async saveCallDuration() {
      const sec = parseInt(this.callDuration, 10);
      if (!Number.isFinite(sec) || sec <= 0) this.callDuration = 180;
      try { await db.kvSet('anon', 'call-ring-duration', String(this.callDuration)); } catch (e) { /* ignore */ }
      await this.syncCallPrefsAndroid();
    },
    // Превью: тот же путь, что у самого звонка (#71) — имя в мост
    // media_sound_play, WAV и аудиоканал выбирает Rust (audio::SOUNDS).
    // Своя HTML5-ветка на Android играла превью в USAGE_MEDIA: человек
    // выбирал рингтон и слышал его на другой громкости, чем услышит при
    // звонке (ровно тот канал, из-за которого гудок молчал — #70).
    // Зацикленный звук — стоп кнопкой.
    previewSound(name, looped) {
      this.stopPreview();
      try {
        api.mediaSoundPlay(name, !!looped).catch(e => console.warn('[calls] preview failed:', e));
        this.previewPlaying = !!looped;
      } catch (e) {
        console.warn('[calls] preview failed:', e && e.message || e);
      }
    },
    stopPreview() {
      try { api.mediaSoundStop().catch(() => {}); } catch (_) {}
      this.previewPlaying = false;
    },
    // Имя + статус «О себе» одной кнопкой; bio уходит контактам broadcast-письмом.
    async saveProfileFields() {
      await this.saveDisplayName();
      this.$emit('bio-save', this.localBio);
      // Единое письмо с именем+аватаром+статусом: чтобы все три
      // сущности ушли вместе с одним ts — иначе три отдельных письма с
      // разными ts создают чехарду на приёме (аватар «возвращается» старый).
      this.$emit('profile-save');
    },
    // --- Резервная копия
    // Экспорт: ключи + kv_store (профили, пометки, курсоры) в JSON-файл.
    async exportBackup() {
      this.backupBusy = true;
      this.backupResult = '';
      try {
        const json = await invoke('export_backup');
        // Файл пишет Rust-команда: Blob + <a download>.click() в Android-
        // WebView ничего не делает (нет DownloadListener) — «ничего не
        // происходит». save_backup_to_disk кладёт файл в системные «Загрузки»
        // (MediaStore) и возвращает путь для показа пользователю.
        const path = await invoke('save_backup_to_disk', { json });
        this.backupResult = t('settings_backup_ok') + ' ' + t('settings_backup_saved_to') + path;
      } catch (e) {
        this.backupResult = t('settings_backup_fail') + (e.message || e);
      } finally {
        this.backupBusy = false;
      }
    },
    // Выбор файла: только запоминаем его и показываем подтверждение.
    // window.confirm() здесь не используется — в Android-WebView он молча
    // возвращает false и восстановление отменялось без каких-либо сообщений.
    importBackup(event) {
      const file = event.target.files && event.target.files[0];
      if (!file) return;
      this._pendingBackup = file;
      this.confirmRestore = { show: true, fileName: file.name };
      event.target.value = '';
    },
    cancelRestore() {
      this.confirmRestore.show = false;
      this._pendingBackup = null;
    },
    // Подтверждено: читаем файл и восстанавливаем (как раньше, но без confirm).
    async doRestore() {
      const file = this._pendingBackup;
      this.confirmRestore.show = false;
      if (!file) { this._pendingBackup = null; return; }
      this.backupBusy = true;
      this.backupResult = '';
      try {
        const text = await file.text();
        const result = await invoke('import_backup', { jsonData: text });
        this.backupResult = t('settings_restore_ok') + result + t('settings_restart_hint');
        this.$emit('keys-changed');
      } catch (e) {
        this.backupResult = t('settings_restore_fail') + (e.message || e);
      } finally {
        this.backupBusy = false;
        this._pendingBackup = null;
      }
    },
    async makeSferaLink() {
      const key = this.sferaDeviceKey.trim();
      if (!/^[0-9a-fA-F]{64}$/.test(key)) {
        this.sferaLinkError = t('sfera_link_device_key');
        return;
      }
      this.sferaLinkBusy = true;
      this.sferaLinkError = '';
      this.sferaLinkUri = '';
      try {
        const seq = Math.floor(Date.now() / 1000);
        const dto = await invoke('vault_sfera_link_bundle', { devicePubKey: key, seq });
        this.sferaLinkUri = dto.uri;
      } catch (e) {
        this.sferaLinkError = t('sfera_link_fail') + ': ' + (e.message || e);
      } finally {
        this.sferaLinkBusy = false;
      }
    },
    onIconChanged(id) {
      // Forward to the app root so the visible header logo swaps live
      this.$emit('icon-changed', id);
    },
    async clearLocalData() {
      if (!(await confirm(t('settings_clear_confirm1')))) return;
      if (!(await confirm(t('settings_clear_confirm2')))) return;
      localStorage.clear();
      indexedDB.deleteDatabase('vault');
      location.reload();
    },
    // Удалить аккаунт (RuStore §5.4): полная очистка, включая Rust-хранилища
    // (ключи ~/.vault/keys, vault.db, IMAP-сессии — delete_account_data).
    // Двойное подтверждение — как у clearLocalData.
    async deleteAccount() {
      if (!(await confirm(this.t('settings_delete_account_confirm1')))) return;
      if (!(await confirm(this.t('settings_delete_account_confirm2')))) return;
      try {
        await api.deleteAccount();
      } catch (e) {
        console.error('[settings] deleteAccount failed:', e);
        alert(String((e && e.message) || e));
      }
    }
  }
};
</script>

<style scoped>
/* Цвета — только из темы (themes.js → CSS-переменные на documentElement).
   Хардкод GitHub-dark здесь означал, что экран настроек не следовал
   выбранной теме: светлая тема получала тёмный фон попапа. */
.settings-page {
  display: flex;
  height: 100%;
  background: var(--bg-primary, #0d1117);
  color: var(--text-primary, #e6edf3);
}

.settings-sidebar {
  width: 260px;
  min-width: 260px;
  background: var(--bg-secondary, #161b22);
  border-right: 1px solid var(--border-subtle, #30363d);
  display: flex;
  flex-direction: column;
}

.settings-profile {
  padding: 24px 20px 16px;
  text-align: center;
  border-bottom: 1px solid var(--border-subtle, #30363d);
}

.profile-name {
  margin-top: 8px;
  font-size: 16px;
  font-weight: 600;
  color: var(--text-primary, #e6edf3);
}

.settings-nav {
  flex: 1;
  overflow-y: auto;
  padding: 8px 0;
}

.settings-nav-item {
  display: flex;
  align-items: center;
  width: 100%;
  padding: 12px 20px;
  background: none;
  border: none;
  color: var(--text-secondary, #8b949e);
  font-size: 14px;
  cursor: pointer;
  transition: all 0.15s;
  text-align: left;
}

.settings-nav-item:hover {
  background: var(--bg-hover, #21262d);
  color: var(--text-primary, #e6edf3);
}

.settings-nav-item.active {
  background: var(--accent-glow, #1f6feb22);
  color: var(--accent-primary, #58a6ff);
  border-right: 2px solid var(--accent-primary, #58a6ff);
}

.nav-icon {
  margin-right: 12px;
  font-size: 18px;
  width: 24px;
  text-align: center;
}

.nav-label { flex: 1; }

.nav-arrow {
  color: var(--text-muted, #484f58);
  font-size: 18px;
}

.settings-content {
  flex: 1;
  overflow-y: auto;
  padding: 24px 32px;
}

.settings-section h2 {
  margin: 0 0 20px;
  font-size: 20px;
  color: var(--text-primary, #e6edf3);
  border-bottom: 1px solid var(--border-subtle, #30363d);
  padding-bottom: 12px;
}

.setting-group {
  margin-bottom: 16px;
}

/* Селект настроек */
.media-quality-select {
  width: 100%;
  max-width: 320px;
  /* нативная стрелка убрана, своя chevron-иконка с отступом справа. */
  appearance: none;
  -webkit-appearance: none;
  padding: 10px 36px 10px 14px;
  background: var(--bg-primary, #0d1117);
  background-image: url("data:image/svg+xml;charset=UTF-8,%3Csvg xmlns='http://www.w3.org/2000/svg' width='12' height='12' viewBox='0 0 24 24' fill='none' stroke='%238b949e' stroke-width='2.5' stroke-linecap='round' stroke-linejoin='round'%3E%3Cpolyline points='6 9 12 15 18 9'/%3E%3C/svg%3E");
  background-repeat: no-repeat;
  background-position: right 12px center;
  border: 1px solid var(--border-hover, #30363d);
  border-radius: 8px;
  color: var(--text-primary, #e6edf3);
  font-size: 14px;
  box-sizing: border-box;
}

/* Ряд «селект + кнопка превью» */
.ringtone-row {
  display: flex;
  align-items: center;
  gap: 10px;
}
.ringtone-row .media-quality-select {
  flex: 1;
}
.ringtone-preview {
  flex-shrink: 0;
  width: 40px;
  height: 40px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 0;
}

.setting-hint {
  margin-top: 14px;
  font-size: 12px;
  color: var(--text-secondary, #8b949e);
  line-height: 1.5;
}

.setting-group label {
  display: block;
  margin-bottom: 6px;
  color: var(--text-secondary, #8b949e);
  font-size: 13px;
}

.setting-group input[type="text"] {
  width: 100%;
  max-width: 320px;
  padding: 10px 14px;
  background: var(--bg-primary, #0d1117);
  border: 1px solid var(--border-hover, #30363d);
  border-radius: 8px;
  color: var(--text-primary, #e6edf3);
  font-size: 14px;
  box-sizing: border-box;
}

.setting-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 14px 0;
  border-bottom: 1px solid var(--border-subtle, #21262d);
  font-size: 14px;
  color: var(--text-primary, #c9d1d9);
}

/* Строки-ссылки (политика конфиденциальности / условия использования) */
.settings-link-row { cursor: pointer; }
.settings-link-row:hover { color: var(--text-primary, #e6edf3); }
.settings-link-arrow { color: var(--accent-primary, #58a6ff); }

/* Строка поддержки в блоке «Данные и ПДн»: подпись и адрес стоят рядом, и
   без зазора они слипаются в «Написать в поддержкуsupport@vault-msg.tech». */
.pdn-block .settings-link-row { gap: 8px; }

/* «Данные и ПДн» (§5.2/§3.5): карточка с документами, реквизитами оператора и
   перечнем обрабатываемых данных. Только оформление — состав даёт
   features/pdn-notice.js. */
.pdn-block {
  margin: 12px 0;
  padding: 12px 14px;
  border: 1px solid var(--border-subtle, #30363d);
  border-radius: 8px;
  background: var(--bg-secondary, #161b22);
}
.pdn-block-title {
  margin: 0 0 8px;
  font-size: 14px;
  font-weight: 600;
}
.pdn-subtitle {
  margin: 14px 0 6px;
  font-size: 12px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.04em;
  color: var(--text-secondary, #8b949e);
}
.pdn-rows { display: flex; flex-direction: column; gap: 4px; }
.pdn-row { display: flex; gap: 8px; font-size: 13px; line-height: 1.4; }
.pdn-row-label { flex: 0 0 auto; min-width: 132px; color: var(--text-secondary, #8b949e); }
.pdn-row-value { flex: 1 1 auto; word-break: break-word; }
.pdn-list {
  margin: 0;
  padding-left: 18px;
  font-size: 13px;
  line-height: 1.5;
  color: var(--text-primary, #e6edf3);
}

/* Единая система кнопок (глобальная в App.vue): .btn, .btn-primary,
   .btn-secondary, .btn-danger, .btn-ghost, .btn-sm, .btn-lg.
   Здесь только локальные доводки. */
.logout-btn { margin-top: 8px; }

/* Toggle switch */
.toggle {
  position: relative;
  display: inline-block;
  width: 44px;
  height: 24px;
  cursor: pointer;
}

.toggle input { opacity: 0; width: 0; height: 0; }

.slider {
  position: absolute;
  inset: 0;
  background: var(--bg-active, #30363d);
  border-radius: 12px;
  transition: 0.2s;
}

.slider::before {
  content: '';
  position: absolute;
  height: 18px;
  width: 18px;
  left: 3px;
  bottom: 3px;
  background: white;
  border-radius: 50%;
  transition: 0.2s;
}

.toggle input:checked + .slider { background: #238636; }
.toggle input:checked + .slider::before { transform: translateX(20px); }

/* Badges */
.badge {
  padding: 4px 10px;
  border-radius: 12px;
  font-size: 12px;
  font-weight: 600;
}

.badge-green { background: #23863622; color: #3fb950; border: 1px solid #238636; }

/* Danger zone */
.danger-zone {
  padding: 20px;
  background: #da363322;
  border: 1px solid #da3633;
  border-radius: 8px;
}

.danger-zone p { color: #f85149; margin: 0 0 16px; }

.danger-btn {
  padding: 10px 24px;
  background: #da3633;
  color: white;
  border: none;
  border-radius: 8px;
  cursor: pointer;
  font-size: 14px;
  font-weight: 600;
}

.danger-btn:hover { background: #f85149; }

.logout-btn {
  margin-top: 12px;
  padding: 10px 24px;
  background: transparent;
  color: #f85149;
  border: 1px solid #f85149;
  border-radius: 8px;
  cursor: pointer;
  font-size: 14px;
  font-weight: 600;
}

.logout-btn:hover { background: rgba(248, 81, 73, 0.15); }

/* Блоки в секции «Почта»: смена почты + резервная копия */
.change-email-block { margin-top: 16px; padding-top: 16px; border-top: 1px solid var(--border-subtle, rgba(255,255,255,0.08)); }
.change-email-note { color: var(--text-secondary, #8b949e); font-size: 12px; margin-top: 8px; }
.backup-title { color: var(--text-primary, #e6edf3); font-size: 14px; margin: 0 0 10px; }
.backup-btn { display: inline-block; margin-right: 8px; margin-bottom: 4px; }
.backup-import-label { display: inline-block; cursor: pointer; }
.backup-file-input { display: none; }

/* Подтверждение восстановления из копии (ин-апп модал вместо window.confirm,
   который в Android-WebView не рисуется) */
.backup-confirm-overlay {
  position: fixed; inset: 0; z-index: 1200;
  background: rgba(0, 0, 0, 0.55);
  display: flex; align-items: center; justify-content: center;
  padding: 24px;
}
.backup-confirm-panel {
  max-width: 340px; width: 100%; padding: 16px;
  background: var(--bg-secondary, #1b1b24);
  border-radius: 12px; text-align: center;
}
.backup-confirm-panel h3 { margin: 0 0 8px; font-size: 15px; color: var(--text-primary, #e6edf3); line-height: 1.35; }
.backup-confirm-actions { display: flex; gap: 8px; margin-top: 12px; justify-content: center; }

/* Help */

/* Help */
.help-links { display: flex; flex-direction: column; gap: 12px; }
.help-links a { color: var(--accent-primary, #58a6ff); text-decoration: none; font-size: 14px; display: inline-flex; align-items: center; gap: 8px; }
.help-links a:hover { text-decoration: underline; }
.version { color: var(--text-muted, #484f58); font-size: 12px; margin-top: 16px; }

/* RELEASE-PREP: блок проверки обновлений */
.update-check { display: flex; flex-direction: column; gap: 10px; }
.feedback-block { display: flex; flex-direction: column; gap: 8px; margin-top: 4px; }
.feedback-input {
  width: 100%; max-width: 420px; box-sizing: border-box; resize: vertical;
  padding: 10px 12px; border-radius: 8px; font-size: 13px; line-height: 1.4;
  border: 1px solid var(--border-hover, #30363d); background: var(--bg-secondary, #0d1117);
  color: var(--text-primary, #e6edf3); font-family: inherit;
}
.feedback-input:focus { outline: none; border-color: var(--accent-primary, #58a6ff); }
.feedback-row { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
.update-btn {
  align-self: flex-start; padding: 8px 14px; border-radius: 8px;
  border: 1px solid var(--accent-primary, #58a6ff); background: transparent;
  color: var(--accent-primary, #58a6ff); font-size: 13px; cursor: pointer;
  transition: background .15s;
}
.update-btn:hover:not(:disabled) { background: rgba(88, 166, 255, .12); }
.update-btn:disabled { opacity: .5; cursor: wait; }
.update-banner {
  display: flex; align-items: center; gap: 10px; flex-wrap: wrap;
  padding: 10px 12px; border-radius: 8px;
  border: 1px solid rgba(63, 185, 80, .4); background: rgba(63, 185, 80, .08);
}
.update-badge { color: #3fb950; font-weight: 600; font-size: 14px; }
.update-download-btn {
  padding: 6px 12px; border-radius: 6px; border: none; cursor: pointer;
  background: #238636; color: #fff; font-size: 13px; font-weight: 600;
}
.update-download-btn:hover { background: #2ea043; }
.update-changelog { color: var(--text-secondary, #8b949e); font-size: 13px; margin: 0; white-space: pre-line; }
.update-status { color: var(--text-secondary, #8b949e); font-size: 13px; margin: 0; }
.update-status-err { color: #f85149; }

/* Мобильный режим: список разделов и контент — два «экрана»
   переключаются v-show (см. шаблон): экран списка (профиль + вертикальный
   список) → тап по разделу → экран раздела с кнопкой «← Назад» сверху.
   пункты с width:100% уезжали в скролл и полоса выглядела пустой.
   ВАЖНО: media query после базовых правил — scoped-специфичность равная
   побеждает последний.
   */
@media (max-width: 767px) {
  .settings-page {
    display: block;
    height: 100%;
  }
  .settings-sidebar {
    width: 100%;
    min-width: 0;
    height: 100%;
    overflow-y: auto;
    border-right: none;
  }
  .settings-profile {
    padding: 20px 16px 16px;
    border-bottom: 1px solid var(--border-subtle, #30363d);
  }
  .settings-nav {
    display: flex;
    flex-direction: column;
    overflow: visible;
    padding: 4px 0;
    /* Android: env(safe-area-inset-bottom) в WebView часто = 0, поэтому
       при полной прокрутке остаётся под панелью жестов/кнопок и на него
       невозможно нажать.
       */
    padding-bottom: calc(48px + var(--safe-bottom, 0px));
  }
  .settings-nav-item {
    width: 100%;
    padding: 14px 20px;
  }
  .settings-content {
    height: 100%;
    overflow-y: auto;
    padding: 0 16px calc(72px + var(--safe-bottom, 0px));
    box-sizing: border-box;
  }
}

/* Кнопка «← Назад» (мобильный, экран раздела): липкая шапка, фирменная
   янтарная иконка back — единый стиль иконок Vault. На десктопе кнопка
   не рендерится (v-if), правило ни на что не влияет. */
.settings-back-btn {
  position: sticky;
  top: 0;
  z-index: 2;
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0 -16px 8px;
  padding: 12px 16px;
  background: var(--bg-primary, #0d1117);
  border: none;
  color: var(--text-primary, #e6edf3);
  font-size: 15px;
  cursor: pointer;
  text-align: left;
}
.settings-back-btn:hover { background: var(--bg-secondary, #161b22); }

/* Статус «О себе» */
.bio-input {
  width: 100%; max-width: 320px;
  padding: 10px 14px;
  background: var(--bg-primary, #0d1117); border: 1px solid var(--border-hover, #30363d); border-radius: 8px;
  color: var(--text-primary, #e6edf3); font-size: 14px; box-sizing: border-box; resize: vertical;
}
.bio-counter { display: block; margin-top: 4px; color: var(--text-secondary, #8b949e); font-size: 11px; text-align: right; max-width: 320px; }

/* Кнопки профиля: столбик с зазором */
.profile-actions {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-top: 16px;
}
.profile-actions .btn { width: 100%; max-width: 320px; }
.profile-actions .logout-btn { margin-top: 0; }



.duress-block{display:flex;flex-direction:column;align-items:stretch;gap:8px}
.duress-title{font-size:15px;color:var(--text-primary,#e7ecf5)}
.duress-toggle-row{display:flex;align-items:center;gap:10px;width:100%;padding:6px 0}
.duress-toggle-row .slider{flex:none}
.duress-toggle-label{flex:1;font-size:14px;color:var(--text-primary,#e7ecf5)}
.duress-label{display:block;width:100%;font-size:13px;color:var(--text-secondary,#8b93a7);margin-top:6px}
.duress-input{display:block;width:100%;box-sizing:border-box;padding:9px 12px;border-radius:8px;border:1px solid var(--border-hover,#1f2940);background:var(--bg-primary,#0f1522);color:var(--text-primary,#e7ecf5);font-size:14px}
.duress-warn{display:block;width:100%;font-size:12.5px;color:var(--gold,#f59e0b);margin:6px 0 0}
.duress-contacts{width:100%;max-height:160px;overflow-y:auto;border:1px solid var(--border-hover,#1f2940);border-radius:8px;padding:8px;display:flex;flex-direction:column;gap:6px}
.duress-contact{display:flex;align-items:center;gap:8px;font-size:14px;color:var(--text-primary,#e7ecf5);cursor:pointer}
.duress-block .btn-primary{align-self:flex-start}


/* Связывание Sfera (ADR-009) */
.sfera-link-block{display:flex;flex-direction:column;align-items:stretch;gap:8px;margin-top:20px;padding-top:16px;border-top:1px solid var(--border-subtle,#30363d)}
.sfera-link-title{font-size:15px;color:var(--text-primary,#e7ecf5)}
.sfera-link-hint{font-size:12.5px;color:var(--text-secondary,#8b93a7);margin:0}
.sfera-link-input{width:100%;max-width:420px;box-sizing:border-box;padding:9px 12px;border-radius:8px;border:1px solid var(--border-hover,#30363d);background:var(--bg-primary,#0d1117);color:var(--text-primary,#e6edf3);font-size:13px;font-family:monospace}
.sfera-link-result{font-size:12.5px;color:var(--text-secondary,#8b93a7);word-break:break-all}
.sfera-link-result a{color:var(--accent,#6366f1)}
.sfera-link-error{font-size:12.5px;color:var(--gold,#f59e0b)}
.sfera-link-block .btn{align-self:flex-start}
</style>