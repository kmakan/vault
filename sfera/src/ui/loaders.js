// Загрузчики состояния экранов Sfera: тонкие обёртки над bridge (Rust).
// Правила/форматы/ключи остаются в Rust; здесь только вызовы и раскладка DTO.

export function createLoaders({ state, bridge, clock }) {
  async function load(key, fn) {
    try {
      state[key] = await fn();
      return state[key];
    } catch (e) {
      state.error = String(e?.message ?? e);
      return null;
    }
  }

  // Миниатюры не критичны: ошибка одного превью не должна ронять экран.
  async function loadThumbs() {
    const ids = new Set();
    for (const item of state.library ?? []) {
      if (item.thumb_blob_id) ids.add(item.blob_id);
    }
    for (const entry of state.feed ?? []) {
      for (const m of entry.post?.post?.media ?? []) {
        if (m.thumb_blob_id) ids.add(m.blob_id);
      }
    }
    for (const id of ids) {
      if (state.thumbs[id]) continue;
      try {
        const content = await bridge.libraryThumb(id);
        if (content) {
          state.thumbs[id] = `data:${content.mime};base64,${content.data_base64}`;
        }
      } catch {
        // Превью не обязательно: файл всё равно откроется по клику.
      }
    }
  }

  // Плашка синхронизации не критична: при отказе команды лента остаётся
  // рабочей, а время обновления показывают локальные часы.
  async function loadSync() {
    try {
      state.sync = await bridge.syncStatus(clock());
    } catch {
      state.sync = null;
    }
    state.lastSyncAt = clock();
  }

  // Чтение файла и base64 — граница UI: байты дальше шифрует Rust.
  function readBase64(file) {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result).split(',')[1] ?? '');
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(file);
    });
  }

  // Принятый профиль — именно по fingerprint из подписанного конверта,
  // не по адресу письма. AvatarRef сам не содержит profile_id, поэтому его
  // вычисляет Rust в DTO (UI не повторяет хеш).
  async function loadContactProfile(fp) {
    try {
      const profile = await bridge.profile(fp);
      state.contactProfiles[fp] = profile;
      if (profile?.profile?.avatar) {
        const content = await bridge.openReceivedAvatar(profile.profile.avatar.profile_id);
        state.contactAvatars[fp] = `data:${content.mime};base64,${content.data_base64}`;
      } else {
        delete state.contactAvatars[fp];
      }
      return profile;
    } catch (e) {
      state.error = String(e?.message ?? e);
      return null;
    }
  }

  async function loadDiscussion(postId) {
    if (!postId) return null;
    try {
      const dto = await bridge.discussion(postId);
      state.discussions[postId] = dto;
      return dto;
    } catch (e) {
      state.error = String(e?.message ?? e);
      return null;
    }
  }

  async function loadAllDiscussions() {
    await Promise.all((state.feed ?? []).map((entry) => loadDiscussion(entry.id)));
  }

  // Состав сферы: отпечатки и эпоха приходят из Rust, ключи не покидают ядро.
  async function fetchAudienceMembers(id) {
    try {
      const dto = await bridge.audienceMembers(id);
      state.audienceMembers[id] = dto;
      return dto;
    } catch (e) {
      state.error = String(e?.message ?? e);
      return null;
    }
  }

  return {
    load,
    loadThumbs,
    loadSync,
    readBase64,
    loadContactProfile,
    loadDiscussion,
    loadAllDiscussions,
    fetchAudienceMembers,
  };
}
