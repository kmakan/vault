// Набор мутаций: avatar-service-mut
// Цель: убедиться, что смоук avatar-service-smoke.mjs ЛОВИТ эти поломки.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).

export default {
  id: 'avatar-service-mut',
  file: 'src/avatar-service.js',
  smoke: 'avatar-service-smoke.mjs',
  mutations: [
    { name: "локальный кэш аватара не читается",
      pattern: "  return api.getAvatar(email);",
      replacement: "  return null;" },
    { name: "аватар не сохраняется в kv_store",
      pattern: "  await api.setAvatar(email, dataUrl);",
      replacement: "  void 0;" },
    { name: "аватар не синхронизируется на сервер",
      pattern: "    await api.uploadAvatar(email, dataUrl);",
      replacement: "    void 0;" },
    { name: "ошибка синхронизации роняет сохранение",
      pattern: "  } catch (err) {\n    console.warn('Avatar sync to server failed:', err);\n  }",
      replacement: "  } catch (err) {\n    throw err;\n  }" },
    { name: "аватар не удаляется локально",
      pattern: "  await api.removeAvatar(email);",
      replacement: "  void 0;" },
    { name: "ошибка удаления на сервере роняет removeAvatar",
      pattern: "  } catch (err) {\n    console.warn('Avatar delete on server failed:', err);\n  }",
      replacement: "  } catch (err) {\n    throw err;\n  }" },
  ],
};
