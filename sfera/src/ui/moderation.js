// Жалобы на контент и блокировка авторов Sfera (RuStore §3.5).
// Текст письма/форма для оператора — в Rust; здесь сбор полей DTO и вызов.
export function createModerationApi({ state, bridge }) {
  return {
    async blockAuthor(fp) {
      return bridge.blockAuthor(fp);
    },
    async unblockAuthor(fp) {
      return bridge.unblockAuthor(fp);
    },
    async reportContent(entry, reason = null) {
      state.error = null;
      const post = entry?.post?.post ?? {};
      const author = post.author ?? {};
      try {
        await bridge.reportContent({
          postId: post.id ?? entry?.id ?? null,
          authorFp: author.fp ?? null,
          postTs: post.ts ?? null,
          body: post.body ?? null,
          reason: reason ?? null,
          reporterFp: state.identity?.fp ?? null,
        });
        return true;
      } catch (e) {
        state.error = String(e?.message ?? e);
        return false;
      }
    },
  };
}
