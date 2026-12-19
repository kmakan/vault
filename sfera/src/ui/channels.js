// Публичные и платные каналы, комментарии и приём входящих Sfera.
// Тонкие вызовы Rust-команд; правила/ключи/права остаются в Rust.
export function createChannelsApi({ state, bridge, clock, load, loadThumbs, loadSync, loadContactProfile, loadAllDiscussions, loadDiscussion }) {
  return {
    async loadPublicChannel(id) {
      const view = await bridge.publicChannel(id);
      state.publicChannelViews[id] = view;
      return view;
    },

    async createPublicChannel(id, title, description = '') {
      if (!id || !title) throw new Error('channel id and title required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const created = await bridge.createPublicChannel({
        v: state.apiVersion, id, title, description, now: clock(),
      });
      await load('publicChannels', () => bridge.publicChannels());
      return created;
    },

    async updatePublicChannel(id, title, description = '') {
      if (!id || !title) throw new Error('channel id and title required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const updated = await bridge.updatePublicChannel({ v: state.apiVersion, id, title, description });
      state.publicChannels = state.publicChannels.map((channel) => channel.id === id ? updated : channel);
      if (state.publicChannelViews[id]) state.publicChannelViews[id].channel = updated;
      return updated;
    },

    async setCreatorCatalog(channelId, plans) {
      if (!channelId || !plans?.length || state.apiVersion == null) {
        throw new Error('channel and plans required');
      }
      const catalog = await bridge.setCreatorCatalog({
        v: state.apiVersion, channel_id: channelId, plans,
      });
      if (state.publicChannelViews[channelId]) state.publicChannelViews[channelId].catalog = catalog;
      return catalog;
    },

    async clearCreatorCatalog(channelId) {
      if (!channelId || state.apiVersion == null) throw new Error('bridge not initialized');
      const updated = await bridge.clearCreatorCatalog({ v: state.apiVersion, channel_id: channelId });
      state.publicChannels = state.publicChannels.map((channel) => channel.id === channelId ? updated : channel);
      if (state.publicChannelViews[channelId]) {
        state.publicChannelViews[channelId].catalog = null;
        state.publicChannelViews[channelId].channel = updated;
      }
      return updated;
    },

    async loadPaidChannel(id) {
      const view = await bridge.paidChannel(id);
      state.paidChannelViews[id] = view;
      return view;
    },

    async createPaidChannel(id, title) {
      if (!id || !title) throw new Error('paid channel id and title required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const created = await bridge.createPaidChannel({ v: state.apiVersion, id, title });
      await load('paidChannels', () => bridge.paidChannels());
      state.paidChannelViews[id] = await bridge.paidChannel(id);
      return created;
    },

    async addPaidSubscriber(channelId, fp) {
      if (!channelId || !fp) throw new Error('channel and fingerprint required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const view = await bridge.addPaidSubscriber({
        v: state.apiVersion, channel_id: channelId, fp, ts: clock(),
      });
      state.paidChannelViews[channelId] = view;
      await load('paidChannels', () => bridge.paidChannels());
      return view;
    },

    async removePaidSubscriber(channelId, fp) {
      if (!channelId || !fp) throw new Error('channel and fingerprint required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const view = await bridge.removePaidSubscriber({
        v: state.apiVersion, channel_id: channelId, fp, ts: clock(),
      });
      state.paidChannelViews[channelId] = view;
      await load('paidChannels', () => bridge.paidChannels());
      return view;
    },

    async loadPaidOwnPosts(channelId) {
      if (!channelId) throw new Error('channel required');
      const posts = await bridge.paidOwnPosts(channelId);
      state.paidOwnPosts[channelId] = posts;
      return posts;
    },

    async publishPaidPost(channelId, body) {
      if (!channelId || !body) throw new Error('channel and body required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const ts = clock();
      const post = await bridge.publishPaidPost({
        v: state.apiVersion, channel_id: channelId, body, ts, now: ts,
      });
      state.paidOwnPosts[channelId] = await bridge.paidOwnPosts(channelId);
      await load('paidChannels', () => bridge.paidChannels());
      return post;
    },

    async grantPaidAccess(channelId, subject, plan, months) {
      if (!channelId || !subject || !plan || !months) {
        throw new Error('channel, subscriber, plan and months required');
      }
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const granted = await bridge.grantPaidAccess({
        v: state.apiVersion,
        channel_id: channelId,
        subject,
        plan,
        months: Number(months),
        now: clock(),
      });
      state.paidBundles[channelId] = granted.bundle;
      // Срок права виден в списке подписчиков — обновляем вид канала.
      state.paidChannelViews[channelId] = await bridge.paidChannel(channelId);
      return granted;
    },

    async importPaidBundle(bundle) {
      if (!bundle || state.apiVersion == null) {
        throw new Error('bundle and initialized bridge required');
      }
      const summary = await bridge.importPaidBundle({
        v: state.apiVersion, bundle, now: clock(),
      });
      await load('paidInbox', () => bridge.paidInbox(clock()));
      return summary;
    },

    async openPaidInboxPost(channelId, postId) {
      if (!channelId || !postId) throw new Error('channel and post required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const post = await bridge.openPaidInboxPost({
        v: state.apiVersion, channel_id: channelId, post_id: postId, now: clock(),
      });
      state.paidInboxPosts[`${channelId}/${postId}`] = post;
      return post;
    },

    async publishPublicPost(channelId, body, media = []) {
      if (!channelId || !body) throw new Error('channel and body required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const ts = clock();
      const post = await bridge.publishPublicPost({
        v: state.apiVersion, channel_id: channelId, ts, body, media, now: ts,
      });
      await load('publicChannels', () => bridge.publicChannels());
      await load('feed', () => bridge.feed());
      state.publicChannelViews[channelId] = await bridge.publicChannel(channelId);
      return post;
    },

    async uploadPublicMedia(blobId, baseUrl, uploadToken) {
      if (!blobId || state.apiVersion == null) throw new Error('library blob and bridge required');
      return bridge.uploadPublicMedia({
        v: state.apiVersion, blob_id: blobId, base_url: baseUrl, upload_token: uploadToken,
      });
    },

    async submitPublicComment(channelId, post, body, baseUrl, parentId = null) {
      if (!channelId || !post || !body.trim() || state.apiVersion == null) throw new Error('comment target and text required');
      const comment = await bridge.submitPublicComment({
        v: state.apiVersion, channel_id: channelId, post: post.signed, parent_id: parentId, ts: clock(), body, base_url: baseUrl,
      });
      const key = `${channelId}/${comment.comment.target.post_id.to_hex()}`;
      state.publicComments[key] = await bridge.publicComments(channelId, comment.comment.target.post_id.to_hex(), baseUrl);
      return comment;
    },

    async loadPublicComments(channelId, postId, baseUrl) {
      const comments = await bridge.publicComments(channelId, postId, baseUrl);
      state.publicComments[`${channelId}/${postId}`] = comments;
      return comments;
    },

    async syncPublicChannel(channelId, baseUrl, uploadToken) {
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const report = await bridge.syncPublicChannel({
        v: state.apiVersion, channel_id: channelId, base_url: baseUrl, upload_token: uploadToken,
      });
      state.publicSyncReports[channelId] = report;
      return report;
    },

    async commentOnPost(postId, body, parentId = null) {
      const now = clock();
      // ID и версию события назначает Rust: UI не вычисляет протокол.
      const signed = await bridge.commentOnPost({
        v: state.apiVersion, post_id: postId,
        parent_id: parentId, ts: now, body, media: [], now,
      });
      await loadDiscussion(postId);
      return signed;
    },

    async reactToPost(postId, emoji, removed = false) {
      const now = clock();
      const signed = await bridge.reactToPost({
        v: state.apiVersion, post_id: postId, emoji, removed, now,
      });
      await loadDiscussion(postId);
      return signed;
    },

    // Явный запрос пользователя, не фоновый цикл. Отчёт и профили читаются
    // только из Rust; внешняя доставка по-прежнему подтверждается отдельно.
    async receiveInbox() {
      const report = await bridge.receiveInbox();
      state.receiveReport = report;
      await Promise.all((state.contacts ?? []).map((c) => loadContactProfile(c.fp)));
      await load('feed', () => bridge.feed());
      await loadThumbs();
      await loadSync();
      await load('paidInbox', () => bridge.paidInbox(clock()));
      await loadAllDiscussions();
      // Каталоги продавцов приходят теми же письмами: после приёма inbox
      // форма заявки обязана увидеть свежий каталог без перезапуска.
      await load('peerCards', () => bridge.peerBusinessCards());
      return report;
    },

  };
}
