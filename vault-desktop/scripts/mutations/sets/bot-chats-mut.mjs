// Набор мутаций: bot-chats-mut
// Цель: убедиться, что смоук bot-chats-smoke.mjs ЛОВИТ эти поломки.

export default {
  id: 'bot-chats-mut',
  file: 'src/features/bot-chats.js',
  smoke: 'bot-chats-smoke.mjs',
  mutations: [
    { name: "регистр ключа чата не нормализуется",
      pattern: "  return String(chatKey || '').trim().toLowerCase();",
      replacement: "  return String(chatKey || '').trim();" },
    { name: "отпечаток показывается из не-hex строки",
      pattern: "  return isHexKey(key) ? String(key).slice(0, FINGERPRINT_CHARS).toLowerCase() : '';",
      replacement: "  return String(key || '').slice(0, FINGERPRINT_CHARS);" },
    { name: "битый kv роняет разбор",
      pattern: "  } catch (e) {\n    return {};\n  }",
      replacement: "  } catch (e) {\n    throw e;\n  }" },
    { name: "пометка не снимается",
      pattern: "  delete (state || {})[normalizeKey(chatKey)];",
      replacement: "  void chatKey;" },
  ],
};
