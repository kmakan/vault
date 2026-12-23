<script setup>
// Раздел видео: список своих роликов, плеер прогрессивного MP4 по URL из
// Rust и входящие пакеты доступа. Никаких ключей и решений о правах здесь нет.
import { onMounted, onUnmounted } from 'vue';
import { createVideoSectionController } from '../ui/video-section.js';
import VideoPlayer from './VideoPlayer.vue';

const props = defineProps({ state: Object, api: Object });
const {
  videos, inbox, playing, status, busy, selectedBlobId, title, visibility, passwordRequired,
  selectedSpheres, selectedFps, channelId, publishing, accessVideoId, grants, password,
  grantStatus, linkUrl, grantBusy, inboxPassword, inboxLink, packageJson, exportedPackage, entitlementRecipient, entitlementId, entitlementJson, issueEntitlement, grantOrderId, grantForOrder, autoGrantStatus, autoGrantOrders, offers, offerOrderLink, offerOrderStatus, orderFromOffer, invoiceOrderId, invoiceStatus, invoiceVideoOrder, receiptOrderId, receiptJson, receiptProvider, receiptStatus, attachReceipt, revokeOrderId, revokeStatus, revokeOrder, replicaFps, replicaStatus, saveReplica, refreshReplica, replicaFetchId, replicaFetchStatus, fetchReplica, replicaOffers, blockStatus, blockAuthor, reports, reportStatus, reportVideo, reportImportJson, reportImportStatus, importReport, lastReportJson, reportReason, reportDetail, moderationStatus, moderateReport, blockedAuthors, unblockAuthor, videoOrders, summary, blockedVideos, blockVideo, unblockVideo, backupJson, backupStatus, exportBackup, importBackup, skuPriceRub, skuPeriodDays, skuStatus, saveSku, clearSku, storageSettings, storageBusy, storagePreset, storageUrl, storageLogin, storageSecret, storageBucket, storageRegion, stats, storagePresetInfo, saveStorage, catalogSource, catalogVisibility, catalogSort,
  libraryVideos, spheres, contacts, paidChannels, loadAll, play, closePlayer, publishFromLibrary,
  visibilityKey, seconds, bytes,
  openAccess, closeAccess, issuePublic, issueLink, issuePassword, issueAudience, playInbox, importPackage, uploadBlobs, revokeGrant, sendGrant, exportPackage, deleteVideo, updateVisibility,  catalogQuery, catalogItems, catalogBusy, searchCatalog,
} = createVideoSectionController({ api: props.api, state: props.state });

let refreshTimer = null;
onMounted(() => { loadAll(); refreshTimer = setInterval(loadAll, 30000); });
onUnmounted(() => { if (refreshTimer) clearInterval(refreshTimer); });
</script>

<template>
  <section class="card video-section">
    <h2>
      {{ api.t('video_owner_title') }}
      <span v-if="reports.length" class="video-report-badge" :title="api.t('video_reports_title')">⚑ {{ reports.length }}</span>
    </h2>
    <div class="video-publish">
      <h3>{{ api.t('video_publish_title') }}</h3>
      <p class="muted video-legal">{{ api.t('video_legal_notice') }}</p>
      <p v-if="!libraryVideos.length" class="muted">{{ api.t('video_publish_empty') }}</p>
      <div v-else class="video-publish-form">
        <select v-model="selectedBlobId" :aria-label="api.t('video_publish_file')">
          <option value="">{{ api.t('video_publish_file') }}</option>
          <option v-for="item in libraryVideos" :key="item.blob_id" :value="item.blob_id">
            {{ item.blob_id.slice(0, 12) }}…
          </option>
        </select>
        <input v-model="title" type="text" :placeholder="api.t('video_publish_name')" />
        <select v-model="visibility" :aria-label="api.t('video_publish_visibility')">
          <option value="private">{{ api.t('video_visibility_private') }}</option>
          <option value="public">{{ api.t('video_visibility_public') }}</option>
          <option value="unlisted">{{ api.t('video_visibility_unlisted') }}</option>
          <option value="contacts">{{ api.t('video_visibility_contacts') }}</option>
          <option value="spheres">{{ api.t('video_visibility_spheres') }}</option>
          <option value="selected">{{ api.t('video_visibility_selected') }}</option>
          <option value="subscribers">{{ api.t('video_visibility_subscribers') }}</option>
        </select>
        <div v-if="visibility === 'spheres'" class="video-audience">
          <label v-for="s in spheres" :key="s.id" class="video-check">
            <input v-model="selectedSpheres" type="checkbox" :value="s.id" />
            {{ s.id }}
          </label>
        </div>
        <div v-if="visibility === 'selected'" class="video-audience">
          <label v-for="c in contacts" :key="c.fp" class="video-check">
            <input v-model="selectedFps" type="checkbox" :value="c.fp" />
            {{ c.fp }}
          </label>
        </div>
        <select v-if="visibility === 'subscribers'" v-model="channelId" :aria-label="api.t('video_publish_channel')">
          <option value="">{{ api.t('video_publish_channel') }}</option>
          <option v-for="ch in paidChannels" :key="ch.id" :value="ch.id">{{ ch.title }}</option>
        </select>
        <label class="video-check">
          <input v-model="passwordRequired" type="checkbox" />
          {{ api.t('video_publish_password') }}
        </label>
        <button type="button" class="primary" :disabled="publishing" @click="publishFromLibrary">
          {{ api.t('video_publish_action') }}
        </button>
      </div>
    </div>
    <p v-if="status" class="error">{{ status }}</p>
    <p class="muted video-summary">
      {{ api.t('video_summary') }}: {{ api.t('video_summary_videos') }} {{ summary.videos }} ·
      {{ api.t('video_summary_inbox') }} {{ summary.inbox }} ·
      {{ api.t('video_summary_offers') }} {{ summary.offers }} ·
      {{ api.t('video_summary_orders') }} {{ summary.orders }} ·
      {{ api.t('video_summary_grants') }} {{ summary.activeGrants }}/{{ summary.grants }} ·
      {{ api.t('video_summary_reports') }} {{ summary.reports }}
    </p>
    <div v-if="offers.length" class="video-offers">
      <h3>{{ api.t('video_offers_title') }}</h3>
      <ul>
        <li v-for="offer in offers" :key="offer.video_id">
          <strong>{{ offer.title }}</strong>
          — {{ (offer.price_kopecks / 100).toFixed(2) }} ₽
          / {{ offer.period_days ? offer.period_days + ' ' + api.t('video_offers_days') : api.t('video_offers_forever') }}
          <code>{{ offer.link }}</code>
          <code>{{ offer.offer_link }}</code>
        </li>
      </ul>
    </div>
    <div class="video-offer-order">
      <h3>{{ api.t('video_buy_offer_title') }}</h3>
      <input v-model="offerOrderLink" type="text" :placeholder="api.t('video_offer_order_link')" />
      <button type="button" :disabled="busy || !offerOrderLink.trim()" @click="orderFromOffer">
        {{ api.t('video_offer_order_action') }}
      </button>
      <span v-if="offerOrderStatus">{{ offerOrderStatus }}</span>
    </div>
    <div class="video-order-auto">
      <button type="button" :disabled="grantBusy" @click="autoGrantOrders">{{ api.t('video_orders_grant') }}</button>
      <span v-if="autoGrantStatus">{{ autoGrantStatus }}</span>
      <input v-model="invoiceOrderId" type="text" :placeholder="api.t('video_order_id')" />
      <button type="button" :disabled="grantBusy || !invoiceOrderId.trim()" @click="invoiceVideoOrder">
        {{ api.t('video_order_invoice') }}
      </button>
      <span v-if="invoiceStatus">{{ invoiceStatus }}</span>
      <input v-model="receiptOrderId" type="text" :placeholder="api.t('video_order_id')" />
      <input v-model="receiptProvider" type="text" :placeholder="api.t('video_receipt_provider')" />
      <textarea v-model="receiptJson" rows="2" :placeholder="api.t('video_receipt_json')"></textarea>
      <button type="button" :disabled="grantBusy || !receiptOrderId.trim()" @click="attachReceipt">
        {{ api.t('video_receipt_attach') }}
      </button>
      <span v-if="receiptStatus">{{ receiptStatus }}</span>
      <input v-model="revokeOrderId" type="text" :placeholder="api.t('video_order_id')" />
      <button type="button" :disabled="grantBusy || !revokeOrderId.trim()" @click="revokeOrder">
        {{ api.t('video_order_revoke') }}
      </button>
      <span v-if="revokeStatus">{{ revokeStatus }}</span>
      <input v-model="replicaFps" type="text" :placeholder="api.t('video_replica_placeholder')" />
      <button type="button" :disabled="grantBusy" @click="saveReplica">{{ api.t('video_replica_save') }}</button>
      <button type="button" :disabled="grantBusy" @click="refreshReplica">{{ api.t('video_replica_refresh') }}</button>
      <span v-if="replicaStatus">{{ replicaStatus }}</span>
      <input v-model="replicaFetchId" type="text" :placeholder="api.t('video_replica_fetch_placeholder')" />
      <button type="button" :disabled="busy || !replicaFetchId.trim()" @click="fetchReplica">{{ api.t('video_replica_fetch') }}</button>
      <span v-if="replicaFetchStatus">{{ replicaFetchStatus }}</span>
    </div>
    <div class="video-storage-settings">
      <h3>{{ api.t('video_storage_settings_title') }}</h3>
      <div class="video-publish-form">
        <select v-model="storagePreset" :aria-label="api.t('video_storage_settings_title')">
          <option v-for="p in storageSettings?.presets ?? []" :key="p.id" :value="p.id">{{ p.label }}</option>
        </select>
        <span class="muted">{{ storagePresetInfo?.hint }}</span>
        <input v-if="storagePresetInfo?.needs_url" v-model="storageUrl" type="text" placeholder="URL" />
        <input v-if="storagePresetInfo?.needs_login" v-model="storageLogin" type="text" placeholder="Login" />
        <input v-if="storagePresetInfo?.needs_secret" v-model="storageSecret" type="password" :placeholder="api.t('video_storage_secret_placeholder')" />
        <input v-if="storagePresetInfo?.needs_bucket" v-model="storageBucket" type="text" placeholder="Bucket" />
        <input v-if="storagePresetInfo?.needs_region" v-model="storageRegion" type="text" placeholder="Region" />
        <button type="button" class="primary" :disabled="storageBusy" @click="saveStorage">{{ api.t('video_storage_save') }}</button>
        <span v-if="storageSettings?.has_secret" class="muted">{{ api.t('video_storage_secret_set') }}</span>
      </div>
      <p v-if="storageSettings" class="muted">
        {{ api.t('video_storage_stats', {
          videos: storageSettings.videos_count,
          bytes: bytes(storageSettings.total_bytes),
          device: storageSettings.device_count,
          partial: storageSettings.partial_count,
          remote: storageSettings.remote_count,
        }) }}
      </p>
    </div>
    <div class="video-catalog">
      <h3>{{ api.t('video_catalog_title') }}</h3>
      <input v-model="catalogQuery" type="search" :placeholder="api.t('video_catalog_placeholder')" @keyup.enter="searchCatalog" />
      <select v-model="catalogSource" :aria-label="api.t('video_catalog_source')">
        <option value="">{{ api.t('video_catalog_all') }}</option>
        <option value="own">{{ api.t('video_catalog_own') }}</option>
        <option value="inbox">{{ api.t('video_catalog_inbox') }}</option>
      </select>
      <select v-model="catalogVisibility" :aria-label="api.t('video_publish_visibility')">
        <option value="">{{ api.t('video_catalog_all') }}</option>
        <option value="private">{{ api.t('video_visibility_private') }}</option>
        <option value="public">{{ api.t('video_visibility_public') }}</option>
        <option value="unlisted">{{ api.t('video_visibility_unlisted') }}</option>
        <option value="contacts">{{ api.t('video_visibility_contacts') }}</option>
        <option value="spheres">{{ api.t('video_visibility_spheres') }}</option>
        <option value="selected">{{ api.t('video_visibility_selected') }}</option>
        <option value="subscribers">{{ api.t('video_visibility_subscribers') }}</option>
      </select>
      <select v-model="catalogSort" :aria-label="api.t('video_catalog_sort')">
        <option value="">{{ api.t('video_catalog_sort_default') }}</option>
        <option value="newest">{{ api.t('video_catalog_sort_newest') }}</option>
        <option value="size">{{ api.t('video_catalog_sort_size') }}</option>
      </select>
      <button type="button" :disabled="catalogBusy" @click="searchCatalog">{{ api.t('video_catalog_search') }}</button>
      <div v-if="catalogItems.length" class="video-list">
        <article v-for="item in catalogItems" :key="item.source + item.video_id" class="video-item">
          <div class="video-meta">
            <strong>{{ item.title }}</strong>
            <span class="muted">{{ seconds(item.duration_ms) }} · {{ api.t(visibilityKey(item.visibility)) }} · {{ item.source === 'inbox' ? api.t('video_catalog_inbox') : api.t('video_catalog_own') }}</span>
          </div>
          <button v-if="item.source === 'own'" type="button" class="primary" :disabled="busy" @click="play(item.video_id)">{{ api.t('video_watch') }}</button>
          <button v-else type="button" class="primary" :disabled="busy" @click="playInbox(item.video_id)">{{ api.t('video_watch') }}</button>
        </article>
      </div>
      <p v-else class="muted">{{ api.t('video_catalog_empty') }}</p>
    </div>
    <p v-if="stats" class="muted video-stats">{{ api.t('video_stats_line', { videos: stats.videos, views: stats.views, completions: stats.completions }) }}</p>
    <p v-if="!videos.length" class="muted">{{ api.t('video_empty') }}</p>
    <div v-else class="video-list">
      <article v-for="v in videos" :key="v.video_id" class="video-item">
        <div class="video-meta">
          <strong>{{ v.title }}</strong>
          <span class="muted">{{ seconds(v.duration_ms) }} · {{ v.width }}×{{ v.height }} · {{ api.t(visibilityKey(v.visibility)) }} · {{ api.t('video_storage_' + v.storage_state) }} · {{ v.locators_count }}/{{ v.blobs_total }} · {{ bytes(v.size_bytes) }} · {{ api.t('video_grants_active') }}: {{ v.active_grants }}/{{ v.grants_count }} · {{ api.t('video_views') }}: {{ v.views }} · {{ api.t('video_completions') }}: {{ v.completions }}</span>
        </div>
        <div class="video-actions">
          <button type="button" class="primary" :disabled="busy" @click="play(v.video_id)">
            {{ api.t('video_watch') }}
          </button>
          <button type="button" :disabled="grantBusy" @click="openAccess(v.video_id)">
            {{ api.t('video_access') }}
          </button>
          <button type="button" :disabled="grantBusy" @click="uploadBlobs(v.video_id)">
            {{ api.t('video_upload_store') }}
          </button>
          <select
            class="video-vis-select"
            :disabled="grantBusy"
            :value="v.visibility"
            :aria-label="api.t('video_publish_visibility')"
            @change="updateVisibility(v.video_id, $event.target.value)"
          >
            <option v-for="vis in ['private','public','unlisted','contacts','spheres','selected','subscribers']" :key="vis" :value="vis">
              {{ api.t(visibilityKey(vis)) }}
            </option>
          </select>
          <label class="video-pw-toggle">
            <input
              type="checkbox"
              :checked="v.password_required"
              :disabled="grantBusy"
              @change="updateVisibility(v.video_id, v.visibility, $event.target.checked)"
            />
            {{ api.t('video_publish_password') }}
          </label>
          <select
            class="video-vis-select"
            :disabled="grantBusy"
            :aria-label="api.t('video_expiry')"
            @change="updateVisibility(v.video_id, v.visibility, v.password_required, $event.target.value)"
          >
            <option value="" selected>{{ api.t('video_expiry') }}</option>
            <option value="0">{{ api.t('video_expiry_never') }}</option>
            <option value="86400">{{ api.t('video_expiry_1d') }}</option>
            <option value="604800">{{ api.t('video_expiry_7d') }}</option>
            <option value="2592000">{{ api.t('video_expiry_30d') }}</option>
          </select>
          <span v-if="v.expires_at" class="muted">{{ api.t('video_expires_at') }} {{ new Date(v.expires_at * 1000).toLocaleDateString() }}</span>
          <button type="button" :disabled="grantBusy" @click="deleteVideo(v.video_id)">
            {{ api.t('video_delete') }}
          </button>
        </div>
      </article>
      <div v-if="accessVideoId === v.video_id" class="video-access">
        <div class="video-access-actions">
          <button type="button" :disabled="grantBusy" @click="issuePublic">{{ api.t('video_grant_public') }}</button>
          <button type="button" :disabled="grantBusy" @click="issueLink">{{ api.t('video_grant_link') }}</button>
          <input v-model="password" type="password" :placeholder="api.t('video_grant_password_placeholder')" />
          <button type="button" :disabled="grantBusy" @click="issuePassword">{{ api.t('video_grant_password') }}</button>
          <button type="button" :disabled="grantBusy" @click="issueAudience">{{ api.t('video_grant_contacts') }}</button>
          <input v-model="entitlementRecipient" type="text" :placeholder="api.t('video_entitlement_recipient')" />
          <input v-model="entitlementId" type="text" :placeholder="api.t('video_entitlement_id')" />
          <textarea v-model="entitlementJson" rows="2" :placeholder="api.t('video_entitlement_token')"></textarea>
          <button type="button" :disabled="grantBusy" @click="issueEntitlement">{{ api.t('video_entitlement_issue') }}</button>
          <input v-model="grantOrderId" type="text" :placeholder="api.t('video_order_id')" />
          <button type="button" :disabled="grantBusy || !grantOrderId.trim()" @click="grantForOrder">{{ api.t('video_order_grant') }}</button>
          <input v-model="skuPriceRub" type="number" min="0" step="1" :placeholder="api.t('video_sku_price')" />
          <input v-model="skuPeriodDays" type="number" min="0" step="1" :placeholder="api.t('video_sku_period')" />
          <button type="button" :disabled="grantBusy" @click="saveSku">{{ api.t('video_sku_save') }}</button>
          <button type="button" :disabled="grantBusy" @click="clearSku">{{ api.t('video_sku_clear') }}</button>
          <span v-if="skuStatus">{{ skuStatus }}</span>
          <button type="button" @click="closeAccess">{{ api.t('video_close') }}</button>
        </div>
        <p v-if="grantStatus" class="muted">{{ grantStatus }}</p>
        <p v-if="linkUrl" class="video-link">{{ linkUrl }}</p>
        <p v-if="!grants.length" class="muted">{{ api.t('video_grants_empty') }}</p>
        <ul v-else class="video-grants">
          <li v-for="g in grants" :key="g.grant_id">
            {{ g.subject_kind }} · {{ g.grant_id }}
            <button type="button" :disabled="grantBusy" @click="sendGrant(g.grant_id)">
              {{ api.t('video_grant_send') }}
            </button>
            <button type="button" :disabled="grantBusy" @click="exportPackage(g.grant_id)">
              {{ api.t('video_grant_package') }}
            </button>
            <button type="button" :disabled="grantBusy" @click="revokeGrant(g.grant_id)">
              {{ api.t('video_grant_revoke') }}
            </button>
          </li>
        </ul>
        <textarea v-if="exportedPackage" v-model="exportedPackage" readonly rows="4" class="video-package-out"></textarea>
        <p class="muted">{{ api.t('video_grant_revoke_hint') }}</p>
      </div>
    </div>

    <VideoPlayer v-if="playing" :playing="playing" :api="api" @close="closePlayer" />

    <div v-if="replicaOffers.length" class="video-replica-offers">
      <h3>{{ api.t('video_replica_offers_title') }}</h3>
      <ul>
        <li v-for="ro in replicaOffers" :key="ro.video_id">
          <strong>{{ ro.title }}</strong> — {{ ro.video_id.slice(0, 12) }}… — {{ api.t('video_replica_locators') }}: {{ ro.locators_count }}
          <button type="button" :disabled="busy" @click="fetchReplica(ro.video_id)">{{ api.t('video_replica_fetch') }}</button>
        </li>
      </ul>
    </div>
    <div v-if="videoOrders.length" class="video-orders">
      <h3>{{ api.t('video_orders_title') }}</h3>
      <ul>
        <li v-for="o in videoOrders" :key="o.order_id">
          <code>{{ o.order_id }}</code>
          — {{ o.role === 'buyer' ? api.t('video_order_buyer') : api.t('video_order_seller') }}
          — {{ o.video_id.slice(0, 12) }}… — {{ o.status }}
          <span v-if="o.amount_kopecks != null">— {{ (o.amount_kopecks / 100).toFixed(2) }} ₽</span>
        </li>
      </ul>
    </div>
    <div v-if="reports.length || reportImportStatus" class="video-reports">
      <h3>{{ api.t('video_reports_title') }}</h3>
      <ul>
        <li v-for="r in reports" :key="r.sig">
          {{ r.video_id.slice(0, 12) }}… — {{ r.reason }} — {{ r.detail }}
          <button type="button" :disabled="busy" @click="moderateReport(r.sig, 'dismiss')">{{ api.t('video_moderation_dismiss') }}</button>
          <button type="button" :disabled="busy" @click="moderateReport(r.sig, 'delete')">{{ api.t('video_moderation_delete') }}</button>
        </li>
      </ul>
      <textarea v-model="reportImportJson" rows="2" :placeholder="api.t('video_report_import_placeholder')"></textarea>
      <button type="button" :disabled="busy || !reportImportJson.trim()" @click="importReport">
        {{ api.t('video_report_import') }}
      </button>
      <span v-if="reportImportStatus">{{ reportImportStatus }}</span>
      <span v-if="moderationStatus">{{ moderationStatus }}</span>
    </div>
    <h2>{{ api.t('video_inbox_title') }}</h2>
    <div class="video-inbox-creds">
      <input v-model="inboxPassword" type="password" :placeholder="api.t('video_grant_password_placeholder')" />
      <input v-model="inboxLink" type="text" :placeholder="api.t('video_inbox_link_placeholder')" />
    </div>
    <div class="video-import">
      <textarea v-model="packageJson" rows="3" :placeholder="api.t('video_package_placeholder')"></textarea>
      <button type="button" :disabled="busy" @click="importPackage">{{ api.t('video_package_import') }}</button>
    </div>
    <div class="video-report-reason">
      <select v-model="reportReason" :aria-label="api.t('video_report_reason')">
        <option value="spam">{{ api.t('video_report_spam') }}</option>
        <option value="abuse">{{ api.t('video_report_abuse') }}</option>
        <option value="copyright">{{ api.t('video_report_copyright') }}</option>
        <option value="minor">{{ api.t('video_report_minor') }}</option>
        <option value="other">{{ api.t('video_report_other') }}</option>
      </select>
      <input v-model="reportDetail" type="text" :placeholder="api.t('video_report_detail')" />
    </div>
    <p v-if="reportStatus" class="muted">{{ reportStatus }}</p>
    <textarea v-if="lastReportJson" readonly rows="2" class="video-report-json">{{ lastReportJson }}</textarea>
    <p v-if="blockStatus" class="muted">{{ blockStatus }}</p>
    <div class="video-backup">
      <h3>{{ api.t('video_backup_title') }}</h3>
      <textarea v-model="backupJson" rows="2" :placeholder="api.t('video_backup_placeholder')"></textarea>
      <button type="button" :disabled="busy" @click="exportBackup">{{ api.t('video_backup_export') }}</button>
      <button type="button" :disabled="busy || !backupJson.trim()" @click="importBackup">{{ api.t('video_backup_import') }}</button>
      <span v-if="backupStatus">{{ backupStatus }}</span>
    </div>
    <div v-if="blockedVideos.length" class="video-blocked">
      <h3>{{ api.t('video_blocked_videos_title') }}</h3>
      <ul>
        <li v-for="vid in blockedVideos" :key="vid">
          <code>{{ vid.slice(0, 16) }}…</code>
          <button type="button" :disabled="busy" @click="unblockVideo(vid)">{{ api.t('video_unblock_video') }}</button>
        </li>
      </ul>
    </div>
    <div v-if="blockedAuthors.length" class="video-blocked">
      <h3>{{ api.t('video_blocked_title') }}</h3>
      <ul>
        <li v-for="fp in blockedAuthors" :key="fp">
          <code>{{ fp }}</code>
          <button type="button" :disabled="busy" @click="unblockAuthor(fp)">{{ api.t('video_unblock_author') }}</button>
        </li>
      </ul>
    </div>
    <p v-if="!inbox.length" class="muted">{{ api.t('video_inbox_empty') }}</p>
    <div v-else class="video-list">
      <article v-for="item in inbox" :key="item.grant_id" class="video-item">
        <div class="video-meta">
          <strong>{{ item.title }}</strong>
          <span class="muted">{{ seconds(item.duration_ms) }} · {{ api.t(visibilityKey(item.visibility)) }}</span>
        </div>
        <button type="button" class="primary" :disabled="busy" @click="playInbox(item.video_id)">
          {{ api.t('video_watch') }}
        </button>
        <button type="button" :disabled="grantBusy" @click="deleteVideo(item.video_id)">
          {{ api.t('video_delete') }}
        </button>
        <button v-if="item.owner_fp" type="button" :disabled="busy" @click="blockAuthor(item.owner_fp)">
          {{ api.t('video_block_author') }}
        </button>
        <button v-if="item.owner_fp" type="button" :disabled="busy" @click="reportVideo(item.video_id)">
          {{ api.t('video_report_action') }}
        </button>
        <button type="button" :disabled="busy" @click="blockVideo(item.video_id)">
          {{ api.t('video_block_video') }}
        </button>
      </article>
    </div>
  </section>
</template>

<style scoped>
.video-section { margin-bottom: 12px; }
.video-storage-settings { margin: 10px 0 14px; }
.video-storage-settings h3 { font-size: 13px; margin: 0 0 8px; }
.video-storage-settings input { padding: 6px 8px; border-radius: var(--radius-sm); border: 1px solid var(--border-subtle); background: var(--bg-primary); color: var(--text-primary); }
.video-catalog { margin: 10px 0 14px; }
.video-catalog h3 { font-size: 13px; margin: 0 0 8px; }
.video-catalog input { padding: 6px 8px; border-radius: var(--radius-sm); border: 1px solid var(--border-subtle); background: var(--bg-primary); color: var(--text-primary); margin-right: 6px; }
.video-publish { margin-bottom: 12px; }
.video-publish h3 { font-size: 13px; margin: 0 0 8px; }
.video-publish-form { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
.video-publish-form input, .video-publish-form select {
  padding: 6px 8px; border-radius: var(--radius-sm); border: 1px solid var(--border-subtle);
  background: var(--bg-primary); color: var(--text-primary);
}
.video-section h2 { font-size: 15px; margin: 0 0 10px; }
.video-list { display: flex; flex-direction: column; gap: 8px; margin-bottom: 12px; }
.video-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 10px;
  border-radius: var(--radius-md);
  background: var(--bg-secondary);
}
.video-meta { display: flex; flex-direction: column; gap: 4px; font-size: 12px; }
.video-player-wrap { margin: 12px 0; }
.video-player-head { display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px; }
.video-player { width: 100%; max-height: 420px; border-radius: var(--radius-md); background: #000; }
.video-actions { display: flex; gap: 6px; }
.video-check { display: flex; align-items: center; gap: 6px; font-size: 12px; }
.video-audience { display: flex; flex-wrap: wrap; gap: 8px; width: 100%; }
.video-access { padding: 10px; border-radius: var(--radius-md); background: var(--bg-secondary); display: flex; flex-direction: column; gap: 8px; }
.video-access-actions { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
.video-access-actions input { padding: 6px 8px; border-radius: var(--radius-sm); border: 1px solid var(--border-subtle); background: var(--bg-primary); color: var(--text-primary); }
.video-link { font-size: 11px; word-break: break-all; }
.video-pw-toggle { display: inline-flex; align-items: center; gap: 4px; font-size: 12px; color: var(--text-secondary); }
.video-vis-select { font-size: 12px; padding: 4px 6px; border-radius: var(--radius-sm); border: 1px solid var(--border-subtle); background: var(--bg-primary); color: var(--text-primary); }
.video-package-out { width: 100%; box-sizing: border-box; font-size: 10px; padding: 6px; border-radius: var(--radius-sm); border: 1px solid var(--border-subtle); background: var(--bg-primary); color: var(--text-primary); }
.video-grants { margin: 0; padding-left: 18px; font-size: 11px; }
.video-grants li { margin-bottom: 4px; }
.video-inbox-creds { display: flex; gap: 8px; margin-bottom: 8px; flex-wrap: wrap; }
.video-inbox-creds input { padding: 6px 8px; border-radius: var(--radius-sm); border: 1px solid var(--border-subtle); background: var(--bg-primary); color: var(--text-primary); }
.video-import { display: flex; flex-direction: column; gap: 6px; margin-bottom: 10px; }
.video-import textarea { width: 100%; box-sizing: border-box; padding: 8px; border-radius: var(--radius-sm); border: 1px solid var(--border-subtle); background: var(--bg-primary); color: var(--text-primary); font-size: 11px; }
</style>
