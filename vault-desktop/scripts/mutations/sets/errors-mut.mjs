// Набор мутаций: errors-mut
// Цель: убедиться, что смоук errors-smoke.mjs ЛОВИТ эти поломки.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).

export default {
  id: 'errors-mut',
  file: 'src/lib/errors.js',
  smoke: 'errors-smoke.mjs',
  mutations: [
    {
      name: 'точка и дефис не превращаются в подчёркивание (перевод не находится)',
      pattern: "return 'err_' + String(code).replace(/[.\\-]/g, '_');",
      replacement: "return 'err_' + String(code);",
    },
    {
      name: 'нет перевода → пустая строка (ошибка исчезает с экрана)',
      pattern: '    return raw;\n  }\n  return raw;',
      replacement: "    return '';\n  }\n  return raw;",
    },
    {
      name: 'данные подстановки не передаются (остаётся «{kb}»)',
      pattern: 'const text = t(key, (e && e.params) || undefined);',
      replacement: 'const text = t(key);',
    },
    {
      name: 'любая строка считается кодом (текст Rust ломается)',
      pattern: "return typeof value === 'string' && /^[a-z][a-z0-9]*(\\.[a-z0-9_]+)+$/i.test(value);",
      replacement: "return typeof value === 'string';",
    },
    {
      name: 'fail теряет данные подстановки',
      pattern: '  if (params) err.params = params;',
      replacement: '  void params;',
    },
  ],
};
