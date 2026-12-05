// Набор мутаций: applet-permissions-mut
// Цель: убедиться, что applet-permissions-smoke.mjs ЛОВИТ поломки обёртки прав.
//
// Мутации выбраны по принципу «тихо ломает доверие»: аргумент теряется (Rust
// получит пустое), права фильтруются в JS (две правды), пустой список уходит
// в Rust (там он превратится в «ничего не выдано» молча), подпись права
// подменяется машинным именем (человек не понимает, что разрешает).

export default {
  id: 'applet-permissions-mut',
  file: 'src/features/applet-permissions.js',
  smoke: 'applet-permissions-smoke.mjs',
  mutations: [
    {
      name: 'id не передаётся в статус прав',
      pattern: "  return invoke('applet_permissions_status', { id });",
      replacement: "  return invoke('applet_permissions_status', {});",
    },
    {
      name: 'выдача теряет список прав',
      pattern: "  return invoke('applet_permissions_grant', { id, perms });",
      replacement: "  return invoke('applet_permissions_grant', { id, perms: [] });",
    },
    {
      name: 'JS начинает решать за ядро: оставляет только chat.send',
      pattern: "  return invoke('applet_permissions_grant', { id, perms });",
      replacement: "  return invoke('applet_permissions_grant', { id, perms: ['chat.send'] });",
    },
    {
      name: 'пустой список прав уходит в Rust вместо отказа',
      pattern: "  if (!Array.isArray(perms) || !perms.length) throw new Error('нет прав для выдачи');",
      replacement: "  if (false) throw new Error('нет прав для выдачи');",
    },
    {
      name: 'отзыв вызывает не ту команду',
      pattern: "  return invoke('applet_permissions_revoke', { id });",
      replacement: "  return invoke('applet_permissions_status', { id });",
    },
    {
      name: 'без id вызов всё-таки уходит в Rust',
      pattern: "  if (!id) throw new Error('не указан апплет');\n  return invoke('applet_permissions_status', { id });",
      replacement: "  return invoke('applet_permissions_status', { id });",
    },
    {
      name: 'подпись права не переводится на человеческий язык',
      pattern: "    'chat.send': 'отправка сообщений в чат',",
      replacement: "",
    },
    {
      name: 'неизвестное право теряется (вместо показа как есть)',
      pattern: '  return map[key] || key;',
      replacement: "  return map[key] || 'неизвестное право';",
    },
  ],
};
