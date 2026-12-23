// Sfera UI: контроллер раздела видео. Только вызовы Rust-команд и
// отображение DTO: права, ключи и формат плеера решает Rust.
import { computed, ref } from 'vue';

export function createVideoSectionController({ api, state = null }) {
  const videos = ref([]);
  const inbox = ref([]);
  const playing = ref(null);
  const status = ref('');
  const busy = ref(false);
  const selectedBlobId = ref('');
  const title = ref('');
  const visibility = ref('private');
  const passwordRequired = ref(false);
  const selectedSpheres = ref([]);
  const selectedFps = ref([]);
  const channelId = ref('');
  const publishing = ref(false);
  const accessVideoId = ref('');
  const grants = ref([]);
  const password = ref('');
  const grantStatus = ref('');
  const linkUrl = ref('');
  const grantBusy = ref(false);
  const inboxPassword = ref('');
  const inboxLink = ref('');
  const packageJson = ref('');
  const exportedPackage = ref('');
  const entitlementRecipient = ref('');
  const skuPriceRub = ref('');
  const skuPeriodDays = ref('0');
  const skuStatus = ref('');
  const grantOrderId = ref('');
  const autoGrantStatus = ref('');
  const offers = ref([]);
  const offerOrderLink = ref('');
  const offerOrderStatus = ref('');
  const invoiceOrderId = ref('');
  const invoiceStatus = ref('');
  const receiptOrderId = ref('');
  const receiptJson = ref('');
  const receiptProvider = ref('');
  const receiptStatus = ref('');
  const revokeOrderId = ref('');
  const revokeStatus = ref('');
  const replicaFps = ref('');
  const replicaStatus = ref('');
  const replicaFetchId = ref('');
  const replicaFetchStatus = ref('');
  const replicaOffers = ref([]);
  const blockStatus = ref('');
  const reports = ref([]);
  const reportStatus = ref('');
  const reportImportJson = ref('');
  const reportImportStatus = ref('');
  const lastReportJson = ref('');
  const reportReason = ref('spam');
  const reportDetail = ref('');
  const moderationStatus = ref('');
  const blockedAuthors = ref([]);
  const videoOrders = ref([]);
  const blockedVideos = ref([]);
  const backupJson = ref('');
  const backupStatus = ref('');
  const summary = computed(() => ({
    videos: videos.value.length,
    inbox: inbox.value.length,
    offers: offers.value.length,
    orders: videoOrders.value.length,
    reports: reports.value.length,
    activeGrants: videos.value.reduce((a, v) => a + (Number(v.active_grants) || 0), 0),
    grants: videos.value.reduce((a, v) => a + (Number(v.grants_count) || 0), 0),
  }));
  const entitlementId = ref('');
  const entitlementJson = ref('');
  const catalogQuery = ref('');
  const catalogItems = ref([]);
  const catalogBusy = ref(false);
  const catalogSource = ref('');
  const catalogVisibility = ref('');
  const catalogSort = ref('');
  const storageSettings = ref(null);
  const storageBusy = ref(false);
  const storagePreset = ref('device');
  const storageUrl = ref('');
  const storageLogin = ref('');
  const storageSecret = ref('');
  const storageBucket = ref('');
  const storageRegion = ref('');
  const stats = ref(null);

  async function loadStats() {
    try {
      stats.value = await api.videoStats();
    } catch (_) {
      stats.value = null;
    }
  }

  async function loadVideos() {
    try {
      videos.value = await api.videoList();
    } catch (e) {
      status.value = api.t('video_load_fail') + ': ' + (e?.message ?? e);
    }
  }

  async function loadInbox() {
    try {
      inbox.value = await api.videoInbox();
    } catch (e) {
      status.value = api.t('video_load_fail') + ': ' + (e?.message ?? e);
    }
  }

  async function loadStorage() {
    try {
      const dto = await api.videoStorageGet();
      storageSettings.value = dto;
      storagePreset.value = dto?.preset ?? 'device';
      storageUrl.value = dto?.url ?? '';
      storageLogin.value = dto?.login ?? '';
      storageBucket.value = dto?.bucket ?? '';
      storageRegion.value = dto?.region ?? '';
      storageSecret.value = '';
    } catch (e) {
      status.value = api.t('video_storage_load_fail') + ': ' + (e?.message ?? e);
    }
  }

  async function saveStorage() {
    if (storageBusy.value) return null;
    storageBusy.value = true;
    status.value = '';
    try {
      const dto = await api.videoStorageSet({
        preset: storagePreset.value,
        url: storageUrl.value,
        login: storageLogin.value,
        secret: storageSecret.value,
        bucket: storageBucket.value,
        region: storageRegion.value,
      });
      storageSettings.value = dto;
      storageSecret.value = '';
      storageSettings.value.has_secret = dto?.has_secret ?? storageSettings.value?.has_secret;
      status.value = dto?.locators_cleared > 0
        ? api.t('video_storage_saved_reupload', { count: dto.locators_cleared })
        : api.t('video_storage_saved');
      return dto;
    } catch (e) {
      status.value = api.t('video_storage_save_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      storageBusy.value = false;
    }
  }

  async function loadVideoOrders() {
    try {
      videoOrders.value = await api.videoOrders();
    } catch (_) {
      videoOrders.value = [];
    }
  }

  async function loadReplicaOffers() {
    try {
      replicaOffers.value = await api.videoReplicaOffers();
    } catch (_) {
      replicaOffers.value = [];
    }
  }

  async function loadBlocked() {
    try {
      blockedAuthors.value = await api.videoBlockedAuthors();
      blockedVideos.value = await api.videoBlockedVideos();
    } catch (_) {
      blockedAuthors.value = [];
      blockedVideos.value = [];
    }
  }

  async function loadReports() {
    try {
      reports.value = await api.videoReports();
    } catch (_) {
      reports.value = [];
    }
  }

  async function loadOffers() {
    try {
      offers.value = await api.videoOffers();
    } catch (_) {
      offers.value = [];
    }
  }

  async function loadAll() {
    await Promise.all([loadVideos(), loadInbox(), loadStorage(), loadOffers(), loadReports(), loadBlocked(), loadVideoOrders(), loadReplicaOffers(), loadStats()]);
  }

  async function play(videoId) {
    busy.value = true;
    status.value = '';
    try {
      const dto = await api.videoPlay(videoId);
      let startMs = 0;
      try {
        const pos = await api.videoPositionGet(videoId);
        startMs = Number(pos?.position_ms) || 0;
      } catch (_) {}
      playing.value = { ...dto, start_ms: startMs };
    } catch (e) {
      status.value = api.t('video_play_fail') + ': ' + (e?.message ?? e);
    } finally {
      busy.value = false;
    }
  }

  function closePlayer() {
    playing.value = null;
  }

  async function searchCatalog() {
    if (catalogBusy.value) return;
    catalogBusy.value = true;
    try {
      const dto = await api.videoCatalog(
        catalogQuery.value,
        catalogSource.value || undefined,
        catalogVisibility.value || undefined,
        catalogSort.value || undefined,
      );
      catalogItems.value = Array.isArray(dto) ? dto : (dto?.items ?? []);
    } catch (e) {
      status.value = api.t('video_load_fail') + ': ' + (e?.message ?? e);
    } finally {
      catalogBusy.value = false;
    }
  }

  function visibilityKey(value) {
    return 'video_visibility_' + value;
  }

  const storagePresetInfo = computed(() => {
    const presets = storageSettings.value?.presets ?? [];
    return presets.find((p) => p.id === storagePreset.value) ?? null;
  });
  const libraryVideos = computed(() =>
    (state?.library ?? []).filter((item) => item.kind === 'Video'));
  const spheres = computed(() => state?.audiences ?? []);
  const contacts = computed(() => state?.contacts ?? []);
  const paidChannels = computed(() => state?.paidChannels ?? []);

  function seconds(ms) {
    return Math.round((Number(ms) || 0) / 1000);
  }

  function bytes(value) {
    const n = Number(value) || 0;
    if (n < 1024) return n + ' B';
    if (n < 1024 * 1024) return (n / 1024).toFixed(1) + ' KB';
    if (n < 1024 * 1024 * 1024) return (n / (1024 * 1024)).toFixed(1) + ' MB';
    return (n / (1024 * 1024 * 1024)).toFixed(2) + ' GB';
  }

  async function publishFromLibrary() {
    if (publishing.value) return null;
    publishing.value = true;
    status.value = '';
    try {
      if (!selectedBlobId.value) throw new Error(api.t('video_publish_need_file'));
      if (!title.value.trim()) throw new Error(api.t('video_publish_need_title'));
      if (visibility.value === 'spheres' && !selectedSpheres.value.length) {
        throw new Error(api.t('video_publish_need_audience'));
      }
      if (visibility.value === 'selected' && !selectedFps.value.length) {
        throw new Error(api.t('video_publish_need_audience'));
      }
      if (visibility.value === 'subscribers' && !channelId.value) {
        throw new Error(api.t('video_publish_need_audience'));
      }
      const result = await api.videoPublishFromLibrary(
        selectedBlobId.value,
        title.value.trim(),
        visibility.value,
        {
          passwordRequired: passwordRequired.value,
          spheres: [...selectedSpheres.value],
          selectedFps: [...selectedFps.value],
          channelId: channelId.value,
        },
      );
      selectedBlobId.value = '';
      title.value = '';
      passwordRequired.value = false;
      selectedSpheres.value = [];
      selectedFps.value = [];
      channelId.value = '';
      status.value = api.t('video_published') + ': ' + result.video_id;
      await loadVideos();
      return result;
    } catch (e) {
      status.value = api.t('video_publish_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      publishing.value = false;
    }
  }

  async function loadGrants(videoId) {
    try {
      grants.value = await api.videoGrants(videoId);
    } catch (e) {
      grantStatus.value = api.t('video_grants_fail') + ': ' + (e?.message ?? e);
    }
  }

  async function openAccess(videoId) {
    accessVideoId.value = videoId;
    grants.value = [];
    linkUrl.value = '';
    password.value = '';
    exportedPackage.value = '';
    grantStatus.value = '';
    skuPriceRub.value = '';
    skuPeriodDays.value = '0';
    skuStatus.value = '';
    grantOrderId.value = '';
    replicaFps.value = '';
    replicaStatus.value = '';
    await Promise.all([loadGrants(videoId), loadSku(videoId), loadReplica(videoId)]);
  }

  async function loadReplica(videoId) {
    try {
      const replica = await api.videoReplicaGet(videoId);
      if (replica) replicaFps.value = (replica.allowed || []).join(', ');
    } catch (_) {}
  }

  async function fetchReplica(videoId) {
    const id = (videoId ?? replicaFetchId.value).trim();
    if (busy.value || !id) return null;
    busy.value = true;
    replicaFetchStatus.value = '';
    try {
      const result = await api.videoReplicaFetch(id);
      replicaFetchStatus.value = `${api.t('video_replica_fetched')}: ${result.fetched}/${result.total}`;
      return result;
    } catch (e) {
      replicaFetchStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      busy.value = false;
    }
  }

  async function refreshReplica() {
    if (grantBusy.value || !accessVideoId.value) return null;
    grantBusy.value = true;
    replicaStatus.value = '';
    try {
      const result = await api.videoReplicaRefresh(
        accessVideoId.value,
        Math.floor(Date.now() / 1000),
      );
      replicaStatus.value = `${api.t('video_replica_refreshed')}: ${result.delivered}/${result.locators}`;
      return result;
    } catch (e) {
      replicaStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function saveReplica() {
    if (grantBusy.value || !accessVideoId.value) return null;
    grantBusy.value = true;
    replicaStatus.value = '';
    try {
      const allowed = replicaFps.value
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean);
      const result = await api.videoReplicaSet(
        accessVideoId.value,
        allowed,
        Math.floor(Date.now() / 1000),
      );
      replicaStatus.value = api.t('video_replica_saved') + ': ' + allowed.length;
      return result;
    } catch (e) {
      replicaStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function clearSku() {
    if (grantBusy.value || !accessVideoId.value) return null;
    grantBusy.value = true;
    skuStatus.value = '';
    try {
      await api.videoSkuClear(accessVideoId.value);
      skuPriceRub.value = '';
      skuPeriodDays.value = '0';
      skuStatus.value = api.t('video_sku_cleared');
      await loadOffers();
      return true;
    } catch (e) {
      skuStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function loadSku(videoId) {
    try {
      const sku = await api.videoSkuGet(videoId);
      if (sku) {
        skuPriceRub.value = String((Number(sku.price_kopecks) || 0) / 100);
        skuPeriodDays.value = String(sku.period_days ?? 0);
      }
    } catch (_) {}
  }

  async function saveSku() {
    if (grantBusy.value || !accessVideoId.value) return null;
    grantBusy.value = true;
    skuStatus.value = '';
    try {
      const kopecks = Math.round(Number(skuPriceRub.value) * 100);
      const result = await api.videoSkuSet(
        accessVideoId.value,
        kopecks,
        Math.max(0, Math.floor(Number(skuPeriodDays.value) || 0)),
        Math.floor(Date.now() / 1000),
      );
      skuStatus.value = api.t('video_sku_saved');
      return result;
    } catch (e) {
      skuStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  function closeAccess() {
    accessVideoId.value = '';
    skuStatus.value = '';
    grants.value = [];
    linkUrl.value = '';
    password.value = '';
    exportedPackage.value = '';
    grantStatus.value = '';
  }

  async function withGrant(action, successKey) {
    if (grantBusy.value || !accessVideoId.value) return null;
    grantBusy.value = true;
    grantStatus.value = '';
    try {
      const result = await action(accessVideoId.value);
      grantStatus.value = api.t(successKey);
      await Promise.all([loadGrants(accessVideoId.value), loadVideos()]);
      return result;
    } catch (e) {
      grantStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function issuePublic() {
    return withGrant((id) => api.videoIssuePublic(id), 'video_grant_issued');
  }

  async function issueLink() {
    if (grantBusy.value || !accessVideoId.value) return null;
    grantBusy.value = true;
    grantStatus.value = '';
    try {
      const result = await api.videoIssueLink(accessVideoId.value);
      linkUrl.value = result.url ?? '';
      grantStatus.value = api.t('video_grant_link_issued');
      await Promise.all([loadGrants(accessVideoId.value), loadVideos()]);
      return result;
    } catch (e) {
      grantStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function issuePassword() {
    if (!password.value) {
      grantStatus.value = api.t('video_grant_need_password');
      return null;
    }
    const result = await withGrant(
      (id) => api.videoIssuePassword(id, password.value),
      'video_grant_password_issued',
    );
    if (result) password.value = '';
    return result;
  }

  async function playInbox(videoId) {
    busy.value = true;
    status.value = '';
    try {
      playing.value = await api.videoInboxPlay(videoId, inboxPassword.value, inboxLink.value);
    } catch (e) {
      status.value = api.t('video_play_fail') + ': ' + (e?.message ?? e);
    } finally {
      busy.value = false;
    }
  }

  async function exportPackage(grantId) {
    if (grantBusy.value || !accessVideoId.value) return null;
    grantBusy.value = true;
    grantStatus.value = '';
    try {
      const result = await api.videoExportPackage(accessVideoId.value, grantId);
      exportedPackage.value = result.package_json ?? '';
      grantStatus.value = api.t('video_grant_package_ready');
      return result;
    } catch (e) {
      grantStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function sendGrant(grantId) {
    if (grantBusy.value || !accessVideoId.value) return null;
    grantBusy.value = true;
    grantStatus.value = '';
    try {
      const result = await api.videoSendGrant(accessVideoId.value, grantId);
      grantStatus.value = api.t('video_grant_sent');
      return result;
    } catch (e) {
      grantStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function revokeOrder() {
    if (grantBusy.value || !revokeOrderId.value.trim()) return null;
    grantBusy.value = true;
    revokeStatus.value = '';
    try {
      const result = await api.videoRevokeOrder(revokeOrderId.value.trim());
      revokeStatus.value = api.t('video_order_revoked') + ': ' + result.revoked;
      revokeOrderId.value = '';
      await loadAll();
      return result;
    } catch (e) {
      revokeStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function attachReceipt() {
    if (grantBusy.value || !receiptOrderId.value.trim()) return null;
    grantBusy.value = true;
    receiptStatus.value = '';
    try {
      const event = await api.videoOrderAttachReceipt(
        receiptOrderId.value.trim(),
        receiptJson.value.trim(),
        receiptProvider.value.trim(),
        Math.floor(Date.now() / 1000),
      );
      receiptStatus.value = api.t('video_receipt_attached');
      receiptOrderId.value = '';
      receiptJson.value = '';
      return event;
    } catch (e) {
      receiptStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function invoiceVideoOrder() {
    if (grantBusy.value || !invoiceOrderId.value.trim()) return null;
    grantBusy.value = true;
    invoiceStatus.value = '';
    try {
      const event = await api.videoOrderInvoice(invoiceOrderId.value.trim(), Math.floor(Date.now() / 1000));
      invoiceStatus.value = api.t('video_order_invoiced') + ': ' + (event.amount_kopecks ?? 0) / 100 + ' ₽';
      invoiceOrderId.value = '';
      return event;
    } catch (e) {
      invoiceStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function orderFromOffer() {
    if (busy.value || !offerOrderLink.value.trim()) return null;
    busy.value = true;
    offerOrderStatus.value = '';
    try {
      const event = await api.videoOrderFromOffer(offerOrderLink.value.trim(), Math.floor(Date.now() / 1000));
      offerOrderStatus.value = api.t('video_offer_order_created') + ': ' + (event.order_id ?? '');
      offerOrderLink.value = '';
      return event;
    } catch (e) {
      offerOrderStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      busy.value = false;
    }
  }

  async function autoGrantOrders() {
    if (grantBusy.value) return null;
    grantBusy.value = true;
    autoGrantStatus.value = '';
    try {
      const report = await api.videoGrantPaidOrders(Math.floor(Date.now() / 1000));
      autoGrantStatus.value =
        api.t('video_orders_granted') + `: ${report.invoiced ?? 0} / ${report.granted} / ${report.revoked ?? 0} / ${report.already} / ${report.failed}`;
      await loadAll();
      return report;
    } catch (e) {
      autoGrantStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function grantForOrder() {
    if (grantBusy.value || !grantOrderId.value.trim()) return null;
    grantBusy.value = true;
    grantStatus.value = '';
    try {
      const result = await api.videoGrantForOrder(grantOrderId.value.trim(), Math.floor(Date.now() / 1000));
      grantStatus.value = api.t('video_order_granted');
      grantOrderId.value = '';
      await Promise.all([loadGrants(accessVideoId.value), loadVideos()]);
      return result;
    } catch (e) {
      grantStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function issueEntitlement() {
    if (grantBusy.value || !accessVideoId.value) return null;
    grantBusy.value = true;
    grantStatus.value = '';
    try {
      let token;
      try { token = JSON.parse(entitlementJson.value); }
      catch (_) { throw new Error(api.t('video_entitlement_bad_json')); }
      const result = await api.videoIssueEntitlement(
        accessVideoId.value,
        entitlementRecipient.value.trim(),
        entitlementId.value.trim(),
        token,
        Math.floor(Date.now() / 1000),
      );
      grantStatus.value = api.t('video_entitlement_issued');
      entitlementJson.value = '';
      await Promise.all([loadGrants(accessVideoId.value), loadVideos()]);
      return result;
    } catch (e) {
      grantStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function revokeGrant(grantId) {
    if (grantBusy.value || !accessVideoId.value) return null;
    grantBusy.value = true;
    grantStatus.value = '';
    try {
      const result = await api.videoRevokeGrant(accessVideoId.value, grantId);
      grantStatus.value = api.t('video_grant_revoked');
      await Promise.all([loadGrants(accessVideoId.value), loadVideos()]);
      return result;
    } catch (e) {
      grantStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function reportVideo(videoId) {
    if (busy.value || !videoId) return null;
    busy.value = true;
    reportStatus.value = '';
    try {
      const report = await api.videoReport({
        video_id: videoId,
        reason: reportReason.value || 'spam',
        detail: reportDetail.value.trim(),
        now: Math.floor(Date.now() / 1000),
      });
      reportStatus.value = api.t('video_report_created');
      lastReportJson.value = JSON.stringify(report);
      return report;
    } catch (e) {
      reportStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      busy.value = false;
    }
  }

  async function moderateReport(sig, action) {
    if (busy.value || !sig) return null;
    busy.value = true;
    moderationStatus.value = '';
    try {
      const result = await api.videoReportModerate(sig, action);
      reports.value = result.reports ?? [];
      moderationStatus.value = api.t('video_moderated');
      if (result.deleted) await loadVideos();
      return result;
    } catch (e) {
      moderationStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      busy.value = false;
    }
  }

  async function importReport() {
    if (busy.value || !reportImportJson.value.trim()) return null;
    busy.value = true;
    reportImportStatus.value = '';
    try {
      reports.value = await api.videoReportImport(reportImportJson.value.trim());
      reportImportStatus.value = api.t('video_report_imported');
      reportImportJson.value = '';
      return reports.value;
    } catch (e) {
      reportImportStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      busy.value = false;
    }
  }

  async function exportBackup() {
    if (busy.value) return null;
    busy.value = true;
    backupStatus.value = '';
    try {
      backupJson.value = await api.videoBackupExport(Math.floor(Date.now() / 1000));
      backupStatus.value = api.t('video_backup_exported');
      return backupJson.value;
    } catch (e) {
      backupStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      busy.value = false;
    }
  }

  async function importBackup() {
    if (busy.value || !backupJson.value.trim()) return null;
    busy.value = true;
    backupStatus.value = '';
    try {
      const report = await api.videoBackupImport(backupJson.value.trim());
      backupStatus.value = `${api.t('video_backup_imported')}: ${report.skus}/${report.replicas}/${report.blocked_authors}/${report.blocked_videos}`;
      await loadAll();
      return report;
    } catch (e) {
      backupStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      busy.value = false;
    }
  }

  async function blockVideo(videoId) {
    if (busy.value || !videoId) return null;
    busy.value = true;
    try {
      blockedVideos.value = await api.videoBlockVideo(videoId);
      await loadInbox();
      return true;
    } catch (e) {
      status.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return false;
    } finally {
      busy.value = false;
    }
  }

  async function unblockVideo(videoId) {
    if (busy.value || !videoId) return null;
    busy.value = true;
    try {
      blockedVideos.value = await api.videoUnblockVideo(videoId);
      await loadInbox();
      return true;
    } catch (e) {
      status.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return false;
    } finally {
      busy.value = false;
    }
  }

  async function unblockAuthor(fp) {
    if (busy.value || !fp) return null;
    busy.value = true;
    blockStatus.value = '';
    try {
      blockedAuthors.value = await api.videoUnblockAuthor(fp);
      blockStatus.value = api.t('video_author_unblocked');
      await loadInbox();
      return true;
    } catch (e) {
      blockStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return false;
    } finally {
      busy.value = false;
    }
  }

  async function blockAuthor(fp) {
    if (busy.value || !fp) return null;
    busy.value = true;
    blockStatus.value = '';
    try {
      blockedAuthors.value = await api.videoBlockAuthor(fp);
      blockStatus.value = api.t('video_author_blocked');
      await loadInbox();
      return true;
    } catch (e) {
      blockStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return false;
    } finally {
      busy.value = false;
    }
  }

  async function deleteVideo(videoId) {
    if (grantBusy.value) return null;
    grantBusy.value = true;
    status.value = '';
    try {
      const result = await api.videoDelete(videoId);
      if (accessVideoId.value === videoId) closeAccess();
      if (playing.value?.video_id === videoId) playing.value = null;
      status.value = api.t('video_deleted');
      await Promise.all([loadVideos(), loadInbox()]);
      return result;
    } catch (e) {
      status.value = api.t('video_delete_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function updateVisibility(videoId, visibility, passwordRequired, validForSeconds) {
    if (grantBusy.value) return null;
    const secs = typeof validForSeconds === 'string' && validForSeconds !== ''
      ? Number(validForSeconds)
      : validForSeconds;
    grantBusy.value = true;
    status.value = '';
    try {
      const result = await api.videoUpdateVisibility(videoId, visibility, passwordRequired, secs);
      if (accessVideoId.value === videoId) closeAccess();
      if (playing.value?.video_id === videoId) playing.value = null;
      status.value = api.t('video_policy_updated');
      await Promise.all([loadVideos(), loadInbox()]);
      return result;
    } catch (e) {
      status.value = api.t('video_policy_update_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function uploadBlobs(videoId) {
    if (grantBusy.value) return null;
    grantBusy.value = true;
    status.value = '';
    try {
      const result = await api.videoUpload(videoId);
      status.value = api.t('video_uploaded_store', { uploaded: result.uploaded, total: result.total ?? result.uploaded });
      await loadVideos();
      return result;
    } catch (e) {
      status.value = api.t('video_upload_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  async function importPackage() {
    if (busy.value) return null;
    busy.value = true;
    status.value = '';
    try {
      if (!packageJson.value.trim()) throw new Error(api.t('video_package_need_json'));
      const result = await api.videoImportPackage(
        packageJson.value.trim(), inboxPassword.value, inboxLink.value,
      );
      packageJson.value = '';
      status.value = api.t('video_package_imported') + ': ' + result.title;
      await loadInbox();
      return result;
    } catch (e) {
      status.value = api.t('video_package_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      busy.value = false;
    }
  }

  async function issueAudience() {
    if (grantBusy.value || !accessVideoId.value) return null;
    grantBusy.value = true;
    grantStatus.value = '';
    try {
      const result = await api.videoIssueAudience(accessVideoId.value);
      grantStatus.value = api.t('video_grant_audience_issued', {
        issued: result.issued?.length ?? 0,
        skipped: result.skipped?.length ?? 0,
      });
      await Promise.all([loadGrants(accessVideoId.value), loadVideos()]);
      return result;
    } catch (e) {
      grantStatus.value = api.t('video_grant_fail') + ': ' + (e?.message ?? e);
      return null;
    } finally {
      grantBusy.value = false;
    }
  }

  return {
    videos, inbox, playing, status, busy, selectedBlobId, title, visibility, passwordRequired,
    selectedSpheres, selectedFps, channelId, publishing, accessVideoId, grants, password,
    grantStatus, linkUrl, grantBusy, inboxPassword, inboxLink, packageJson, exportedPackage, entitlementRecipient, entitlementId, entitlementJson, issueEntitlement, grantOrderId, grantForOrder, autoGrantStatus, autoGrantOrders, offers, offerOrderLink, offerOrderStatus, orderFromOffer, invoiceOrderId, invoiceStatus, invoiceVideoOrder, receiptOrderId, receiptJson, receiptProvider, receiptStatus, attachReceipt, revokeOrderId, revokeStatus, revokeOrder, replicaFps, replicaStatus, saveReplica, refreshReplica, replicaFetchId, replicaFetchStatus, fetchReplica, replicaOffers, blockStatus, blockAuthor, reports, reportStatus, reportVideo, reportImportJson, reportImportStatus, importReport, lastReportJson, reportReason, reportDetail, moderationStatus, moderateReport, blockedAuthors, unblockAuthor, videoOrders, summary, blockedVideos, blockVideo, unblockVideo, backupJson, backupStatus, exportBackup, importBackup, skuPriceRub, skuPeriodDays, skuStatus, saveSku, clearSku, storageSettings, storageBusy, storagePreset, storageUrl, storageLogin, storageSecret, storageBucket, storageRegion, stats, loadStats, storagePresetInfo, saveStorage, catalogSource, catalogVisibility, catalogSort,
    libraryVideos, spheres, contacts, paidChannels, loadVideos, loadInbox, loadAll, play, closePlayer, publishFromLibrary,
    visibilityKey, seconds, bytes, loadGrants, openAccess, closeAccess,
    issuePublic, issueLink, issuePassword, issueAudience, playInbox, importPackage, uploadBlobs, revokeGrant, sendGrant, exportPackage, deleteVideo, updateVisibility,  catalogQuery, catalogItems, catalogBusy, searchCatalog,
  };
}
