// Root-адаптер экрана настроек: компонент не импортирует api/features напрямую.
import api, { db, duressApi } from './api.js';
import { accountNamespace } from './identity.js';
import { EXP_CALLS_FLAG, EXP_VIDEO_FLAG } from './features/settings-ui.js';
import * as ProPlan from './features/pro-plan.js';
import * as PdnNotice from './features/pdn-notice.js';
import { uiStore } from './features/session-store.js';

export {
  api,
  db,
  duressApi,
  accountNamespace,
  EXP_CALLS_FLAG,
  EXP_VIDEO_FLAG,
  ProPlan,
  PdnNotice,
  uiStore,
};
