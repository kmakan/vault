// Набор мутаций: bot-catalog-mut
// Цель: убедиться, что смоук bot-catalog-smoke.mjs ЛОВИТ эти поломки.
// Объект: показ каталога ботов (src/features/bot-catalog.js), ADR-012.
//
// Почему набор строгий: каталог — точка входа доверия и одновременно витрина,
// где продаётся платное размещение. Ошибка двусторонняя: можно пустить
// http-каталог (подмена по дороге) или скрыть плашку «реклама» и превратить
// витрину в скрытую рекламу. Обе поломки тихие — их видно только проверкой.

export default {
  id: 'bot-catalog-mut',
  file: 'src/features/bot-catalog.js',
  smoke: 'bot-catalog-smoke.mjs',
  mutations: [
    {
      name: 'http-каталог принимается (подмена по дороге)',
      pattern: "    return u.protocol === 'https:' && !!u.host;",
      replacement: '    return true;',
    },
    {
      name: 'проверка схемы снята при загрузке',
      pattern: "  if (!botCatalogUrlOk(url)) throw fail('bot.catalog_https_only');",
      replacement: '  // проверка схемы снята',
    },
    {
      name: 'плашка «реклама» скрыта у платного размещения',
      pattern: "      badge: promoted ? 'promoted' : '',",
      replacement: "      badge: '',",
    },
    {
      name: 'признак «поднято» всегда ложный (плашка не появится никогда)',
      pattern: '    const promoted = !!(e && e.promoted);',
      replacement: '    const promoted = false;',
    },
    {
      name: 'пустое имя остаётся пустым (человек не видит адресата)',
      pattern: '      name: name || address,',
      replacement: '      name,',
    },
    {
      name: 'незнакомый издатель выдаётся за доверенный',
      pattern: "  return trust === 'trusted' ? 'trusted' : 'unknown_publisher';",
      replacement: "  return 'trusted';",
    },
  ],
};
