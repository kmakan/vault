// Стикеры, избранное, голосовые комнаты и presence Sfera.
// Подписи/цены/планы входа и TTL — в Rust; здесь только вызовы и state.
export function createSocialApi({ state, bridge }) {
  return {
    // Стикер-паки: подпись/цена/каталог — в Rust.
    async publishStickerPack(title, priceKopecks = 0, stickers = []) {
      const now = Date.now();
      const packId = [...crypto.getRandomValues(new Uint8Array(8))].map((b) => b.toString(16).padStart(2, '0')).join('');
      return bridge.publishStickerPack(now, packId, String(title ?? ''), Number(priceKopecks) || 0, stickers.map(String));
    },
    async stickerPacks() {
      return bridge.stickerPacks();
    },
    // Права на платные паки: проверка/приём/выдача — в Rust (подпись продавца).
    async issueStickerEntitlement(packId, buyerPubHex, priceKopecks) {
      return bridge.issueStickerEntitlement(String(packId ?? ''), String(buyerPubHex ?? ''), Date.now(), Number(priceKopecks) || 0);
    },
    async receiveStickerEntitlement(signedJson, packId) {
      return bridge.receiveStickerEntitlement(String(signedJson ?? ''), String(packId ?? ''));
    },
    async hasStickerEntitlement(packId, sellerFp) {
      return bridge.hasStickerEntitlement(String(packId ?? ''), String(sellerFp ?? ''));
    },
    // Избранное: локальные закладки, хранение на диске в Rust.
    async savePost(postId) {
      return bridge.savePost(String(postId ?? ''));
    },
    async unsavePost(postId) {
      return bridge.unsavePost(String(postId ?? ''));
    },
    async savedPosts() {
      return bridge.savedPosts();
    },
    // Начать покупку платного пака: заказ-конвейер Sfera (SKU/продавец — в Rust).
    async stickerOrderCreate(pack) {
      return bridge.stickerOrderCreate(JSON.stringify(pack), Date.now(), null);
    },
    // Голосовые комнаты: анонс (mesh≤4 бесплатно, sfu платно) и список открытых.
    async publishRoom(title, mode = 'mesh', maxPeers = 4) {
      const now = Date.now();
      const roomId = [...crypto.getRandomValues(new Uint8Array(8))].map((b) => b.toString(16).padStart(2, '0')).join('');
      return bridge.publishRoom(now, roomId, String(title ?? ''), mode, maxPeers, Math.floor(now / 1000));
    },
    async openRooms() {
      return bridge.rooms(Date.now());
    },
    // Управляющий кадр комнаты (из /relay/room-ws): null — это медиа-данные.
    async roomSignal(text) {
      return bridge.roomSignal(String(text ?? ''));
    },
    // План входа: { ok, mode, max_peers } или { ok: false, reason }.
    // Ключ комнаты (32 байта hex) — подпись хоста, TTL 6 ч; шифр кадров в Rust.
    async issueRoomKey(roomId, keyHex) {
      return bridge.issueRoomKey(String(roomId ?? ''), String(keyHex ?? ''), Date.now());
    },
    async roomAudioSeal(keyHex, roomId, seq, dataBase64) {
      return bridge.roomAudioSeal(String(keyHex ?? ''), String(roomId ?? ''), Number(seq) || 0, String(dataBase64 ?? ''));
    },
    async roomAudioOpen(keyHex, roomId, frameBase64) {
      return bridge.roomAudioOpen(String(keyHex ?? ''), String(roomId ?? ''), String(frameBase64 ?? ''));
    },
    // Видеокадры комнаты (L7): контейнер SFVIDEO1 и AEAD — в Rust (`room-video`).
    async roomVideoSeal(keyHex, roomId, sender, seq, tsMs, keyframe, payloadBase64) {
      return bridge.roomVideoSeal({
        v: Number(state.apiVersion ?? 1),
        key_hex: String(keyHex ?? ''),
        room_id: String(roomId ?? ''),
        sender: String(sender ?? ''),
        seq: Number(seq) || 0,
        ts_ms: Number(tsMs) || 0,
        keyframe: !!keyframe,
        payload_base64: String(payloadBase64 ?? ''),
      });
    },
    async roomVideoOpen(keyHex, roomId, frameBase64) {
      return bridge.roomVideoOpen({
        v: Number(state.apiVersion ?? 1),
        key_hex: String(keyHex ?? ''),
        room_id: String(roomId ?? ''),
        frame_base64: String(frameBase64 ?? ''),
      });
    },
    // Лимиты комнаты по тарифу: бесплатно mesh ≤ 4, Pro SFU ≤ 32 (решение — Rust).
    async roomVideoPlan(paid, participants) {
      return bridge.roomVideoPlan({
        v: Number(state.apiVersion ?? 1),
        paid: !!paid,
        participants: Number(participants) || 0,
      });
    },
    // Билет на вход для участника (подписывает хост комнаты, TTL 5 мин).
    async issueRoomTicket(roomId, peerPubHex) {
      return bridge.issueRoomTicket(String(roomId ?? ''), String(peerPubHex ?? ''), Date.now());
    },
    async roomPlanJoin(room, ticket, peerFp) {
      return bridge.roomPlanJoin(JSON.stringify(room), JSON.stringify(ticket), String(peerFp ?? ''), Date.now());
    },

    async publishPresence(ttlMs = 180000) {
      if (state.apiVersion == null || !state.identity?.fp) return null;
      try {
        // presence живёт в миллисекундах Unix (clock() — секунды).
        const now = Date.now();
        const signed = await bridge.publishPresence(now, ttlMs);
        // Плюс рассылка контактам: у кого есть ключи — получат heartbeat.
        try {
          await bridge.publishPresenceContacts(now, ttlMs, Math.floor(now / 1000));
        } catch {
          // Рассылка необязательна: локальный статус уже подписан.
        }
        return signed;
      } catch {
        return null;
      }
    },

    async receivePresence(json) {
      if (state.apiVersion == null) return false;
      return bridge.receivePresence(String(json));
    },

    async presenceOf(fp, nowMs) {
      if (state.apiVersion == null || !fp) return { online: false, presence: null };
      return bridge.presence(fp, nowMs ?? Date.now());
    },
  };
}
