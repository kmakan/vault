// Лицензии, бизнес-карточка и каталоги продавцов Sfera.
// Тонкие вызовы Rust-команд: подписи, проверки и формат каталога — в Rust.
export function createBusinessApi({ state, bridge, clock, load }) {
  return {
    async requestLicense(deviceSeed, deviceFp, ts, nonce, deviceCert) {
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      return bridge.licenseRequest({
        v: state.apiVersion,
        device_seed: deviceSeed,
        device_fp: deviceFp,
        ts,
        nonce,
        device_cert: deviceCert,
      });
    },

    async grantLicense(status, body) {
      const grant = await bridge.licenseGrant(status, body);
      state.license = grant;
      state.licenseActive = await bridge.licenseActive(clock());
      return grant;
    },

    async fetchLicense(baseUrl, ts, nonce) {
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const grant = await bridge.fetchLicense({
        v: state.apiVersion,
        base_url: baseUrl,
        ts,
        nonce,
      });
      state.license = grant;
      state.licenseActive = await bridge.licenseActive(clock());
      return grant;
    },

    async setBusinessCard(category, hours, contacts, catalog, links, domain, ts) {
      if (state.apiVersion == null) throw new Error('bridge not initialized');
      const card = await bridge.setBusinessCard({
        v: state.apiVersion,
        category,
        hours,
        contacts,
        catalog,
        links,
        domain,
        ts,
      });
      state.businessCard = card;
      return card;
    },

    async loadBusinessCard() {
      state.businessCard = await bridge.businessCard();
      return state.businessCard;
    },

    async businessExpectedTxt() {
      return bridge.businessExpectedTxt();
    },

    async verifyBusinessDomain(response) {
      const verified = await bridge.businessVerifyDomain(response);
      state.businessDomainVerified = verified;
      return verified;
    },

    async exportStorefront(exportedAt) {
      return bridge.businessStorefront(exportedAt);
    },

    // Отправить свою подписанную карточку контакту: каталог доедет тому, кто
    // будет оформлять заявку. Отчёт о доставке — знание отправителя из Rust.
    // Рассылка каталога всей книге контактов: продавец меняет цены — и должен
    // видеть, кому материал не ушёл, а не догадываться.
    async deliverBusinessCardToContacts(ts) {
      const report = await bridge.deliverBusinessCardToContacts(ts);
      await load('deliveryReports', () => bridge.deliveryReports());
      return report;
    },

    async deliverBusinessCard(peer, ts) {
      const report = await bridge.deliverBusinessCard(peer, ts);
      return report;
    },

    // Каталоги продавцов после приёма почты. Индексацию по автору и выбор
    // «какую карточку показать» делает экран по данным из Rust, без правил
    // о цене и наличии: это просто список подписанных карточек.
    async loadPeerBusinessCards() {
      state.peerCards = await bridge.peerBusinessCards();
      return state.peerCards;
    },
  };
}
