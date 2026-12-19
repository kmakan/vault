// Профиль, контакты, приглашения, сферы и истории Sfera.
// Подписи/валидация/правила — в Rust; здесь только вызовы и обновление state.
export function createProfileApi({ state, bridge, clock, load, fetchAudienceMembers }) {
  return {
    async setContactRole(fp, role) {
      if (!fp || !role) throw new Error('fp and role required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      await bridge.setContactRole({ v: state.apiVersion, fp, role });
      state.contacts = await bridge.contacts();
      return state.contacts;
    },

    // Тип медиа решает Rust: UI только показывает готовую подпись.
    mediaKind(mime) {
      return bridge.mediaKind(mime);
    },

    loadProfile: async () => {
      if (!state.identity?.fp) return null;
      const profile = await load('myProfile', () => bridge.profile(state.identity.fp));
      state.avatarDraft = profile?.profile?.avatar ?? null;
      return profile;
    },

    // Имя, био и ссылки приходят из формы; подпись и валидация — в Rust.
    async saveProfile({ displayName, bio = '', links = [], extra = {} }) {
      if (!displayName || !displayName.trim()) throw new Error('display name required');
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const now = clock();
      const result = await bridge.setMyProfile({
        v: state.apiVersion,
        ts: now,
        display_name: displayName.trim(),
        bio,
        // Ссылка на аватар, а не его ключ: ключ остаётся в каталоге Rust.
        avatar: state.avatarDraft ?? null,
        links,
        now,
        // Широкий профиль v2 (все поля необязательные): Rust собирает v2,
        // если заполнено хоть одно; иначе идёт прежний путь v1.
        ...extra,
      });
      if (state.identity?.fp) {
        state.myProfile = await bridge.profile(state.identity.fp);
        state.avatarDraft = state.myProfile?.profile?.avatar ?? null;
      }
      return result;
    },

    // Войти в аккаунт Vault по seed (64 hex). Rust запишет identity.json и
    // перезапустит приложение — дальше Sfera работает под тем же отпечатком.
    async importAccountSeed(seedHex) {
      return bridge.importAccountSeed(String(seedHex ?? '').trim());
    },

    // Вид аккаунта: person | organization. Правило «Organization ⇒ public +
    // бизнес-карточка» проверяет Rust при сохранении профиля v2.
    async setAccountKind(kind) {
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      state.accountKind = await bridge.setAccountKind(kind);
      return state.accountKind;
    },

    // Presence: подписать «я в сети» (Rust: домен sfera-presence:v1, TTL
    // ограничен). Ошибки не роняют UI — heartbeat фоновый.
    // Опубликовать историю 24ч (текст). Время в мс (как presence), now — сек.
    async publishStory(text) {
      const now = Date.now();
      return bridge.publishStory(now, String(text ?? ''), Math.floor(now / 1000));
    },
    async myStories() {
      const fp = state.identity?.fp;
      if (!fp) return [];
      return bridge.stories(fp, Date.now());
    },
    // Лента историй: все живые (свои и контактов) на текущий момент.
    async storiesFeed() {
      return bridge.storiesAll(Date.now());
    },
    // Заявка приходит готовой (QR/файл): ts и nonce уже в ней. UI не
    // изобретает идентичность и не обходит дедуп в social-contacts.
    // Принимаем только подписанный конверт (ADR-008): подпись закрывает подмену
    // отправителя, а привязка к приглашению — приём заявки «по чужому коду».
    async acceptInvite(signed) {
      if (!signed) throw new Error('invite required');
      const result = await bridge.acceptInvite({
        v: state.apiVersion,
        signed,
        json: '',
      });
      state.contacts = await bridge.contacts();
      return Boolean(result?.accepted);
    },
    // Заявка по чужому приглашению: seed и подпись — в Rust, наружу уходит
    // готовый конверт, который человек передаёт владельцу приглашения.
    async buildContactRequest({ invite, toFp, message = '', address = '' }) {
      if (!invite || !toFp) throw new Error('invite and to_fp required');
      const seed = new Uint8Array(16);
      crypto.getRandomValues(seed);
      const nonce = [...seed].map((b) => b.toString(16).padStart(2, '0')).join('');
      return bridge.buildRequest({
        v: state.apiVersion,
        invite,
        to_fp: toFp,
        nonce,
        message,
        address,
      });
    },
    // Приглашение в контакты: entropy генерирует платформа (ядро случайность
    // само не создаёт), срок и код считает Rust.
    async createInvite({ expiresAt = 0 } = {}) {
      const seed = new Uint8Array(32);
      crypto.getRandomValues(seed);
      const seedHex = [...seed].map((b) => b.toString(16).padStart(2, '0')).join('');
      return bridge.createInvite({
        v: state.apiVersion,
        seed_hex: seedHex,
        expires_at: expiresAt,
      });
    },
    loadAudiences: () => load('audiences', () => bridge.audiences()),

    // Сфера создаётся на устройстве: id и состав контактов приходят из формы,
    // версию протокола и правилоepoch решает Rust.
    async createAudience({ id, members = [] }) {
      if (!id || !id.trim()) throw new Error('audience id required');
      await bridge.createAudience({
        v: state.apiVersion,
        id: id.trim(),
        members,
      });
      state.audiences = await bridge.audiences();
      await fetchAudienceMembers(id.trim());
      return state.audiences;
    },

    // Состав меняется целиком: ротацию эпохи и ключа решает social-audience.
    async setAudienceMembers({ id, members = [] }) {
      if (!id) throw new Error('audience id required');
      const result = await bridge.setAudienceMembers({
        v: state.apiVersion,
        id,
        members,
      });
      state.audiences = await bridge.audiences();
      await fetchAudienceMembers(id);
      return result;
    },
  };
}
