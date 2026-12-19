// Медиа/библиотека/превью Sfera: тонкие вызовы Rust-команд и state.
// Шифрование, ключи и формат блобов остаются в Rust.
export function createMediaApi({ state, bridge, clock, load, readBase64, loadThumbs, loadSync }) {
  return {
    // Чтение файла и base64 — граница UI. Ключ шифрования возвращается Rust
    // и должен уйти в E2E-конверт, а не сохраняться в состоянии экрана.
    async uploadFile(file) {
      if (!file) throw new Error('file required');
      const dataBase64 = await readBase64(file);
      const result = await bridge.uploadMedia(file.type || 'application/octet-stream', dataBase64);
      state.uploads.push(result);
      state.library = await bridge.libraryItems();
      await loadThumbs();
      return result;
    },

    // Аватар — такой же шифрованный блоб, но в очередь вложений поста не
    // попадает. Ключ остаётся в каталоге Rust, поэтому превью работает и
    // после перезапуска, без повторной загрузки.
    async uploadAvatar(file) {
      if (!file) throw new Error('file required');
      if (!String(file.type || '').startsWith('image/')) {
        throw new Error('avatar must be an image');
      }
      const dataBase64 = await readBase64(file);
      const result = await bridge.uploadAvatar(file.type, dataBase64);
      state.avatarDraft = result.avatar;
      state.library = await bridge.libraryItems();
      await loadThumbs();
      return result;
    },

    clearAvatar() {
      state.avatarDraft = null;
    },

    clearUploads() {
      state.uploads = [];
    },

    loadLibrary: async () => {
      const library = await load('library', () => bridge.libraryItems());
      await loadThumbs();
      return library;
    },

    // Просмотр своего файла: расшифровка и ключ — в Rust, здесь только
    // показ уже готовых байтов. Аудио/видео не читаем целиком: WebView сам
    // запросит Range у адреса, который отдал Rust.
    async openFile(blobId) {
      const item = state.library.find((i) => i.blob_id === blobId);
      if (item && (item.kind === 'Audio' || item.kind === 'Video')) {
        const stream = await bridge.libraryStream(blobId);
        if (!stream) throw new Error('file not found');
        state.preview = {
          blob_id: stream.blob_id,
          mime: stream.mime,
          size: stream.size,
          kind: item.kind,
        };
        state.previewUrl = stream.url;
        return state.preview;
      }
      const content = await bridge.libraryOpen(blobId);
      if (!content) throw new Error('file not found');
      state.preview = content;
      // Картинка, звук и видео играются прямо в окне; для документов
      // честно говорим, что встроенного просмотра нет.
      const inline = content.kind === 'Image' || content.kind === 'Audio' || content.kind === 'Video';
      state.previewUrl = inline
        ? `data:${content.mime};base64,${content.data_base64}`
        : null;
      return content;
    },

    closePreview() {
      state.preview = null;
      state.previewUrl = null;
    },

    async forgetFile(blobId) {
      await bridge.libraryForget(blobId);
      if (state.preview?.blob_id === blobId) {
        state.preview = null;
        state.previewUrl = null;
      }
      delete state.thumbs[blobId];
      // Забытый блоб нельзя расшифровать: висячая ссылка на аватар не нужна.
      if (state.avatarDraft?.blob_id === blobId) state.avatarDraft = null;
      state.library = await bridge.libraryItems();
    },

    // Публикация с медиа: Rust сам строит MediaRef и E2E-манифест.
    async publishWithMedia({ body, audience }) {
      if (!body || !body.trim()) throw new Error('empty post');
      if (!audience) throw new Error('audience required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const req = {
        v: state.apiVersion,
        ts: clock(),
        body,
        audience,
        media: [],
        now: clock(),
      };
      const post = await bridge.publishWithMedia(req, state.uploads);
      state.uploads = [];
      state.feed = await bridge.feed();
      await loadThumbs();
      await loadSync();
      return post;
    },
  };
}
