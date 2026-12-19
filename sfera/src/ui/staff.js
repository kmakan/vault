// Сотрудники и аудит журнала Sfera: тонкие вызовы Rust-команд.
export function createStaffApi({ state, bridge, load }) {
  return {
    // ── Сотрудники и аудит ───────────────────────────────────────────────
    async grantStaff(staffFp, role, label, ts) {
      const member = await bridge.staffGrant(staffFp, role, label, ts);
      await load('staff', () => bridge.staffList());
      return member;
    },

    async revokeStaff(staffFp, ts) {
      await bridge.staffRevoke(staffFp, ts);
      await load('staff', () => bridge.staffList());
    },

    async loadStaff() {
      state.staff = await bridge.staffList();
      state.staffRole = await bridge.staffRole();
      return state.staff;
    },

    async loadAuditLog() {
      state.auditLog = await bridge.auditLog();
      return state.auditLog;
    },
  };
}
