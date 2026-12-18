// Root-адаптер для панели апплетов: компонент не импортирует features/* напрямую.
export {
  listApplets,
  installAppletFromFile,
  installAppletFromBase64,
  openApplet,
  uninstallApplet,
} from './features/applets.js';
export {
  permissionLabelWith,
  permissionStatus,
  grantPermissions,
  revokePermissions,
  isAppletPaid,
  permissionLabel,
} from './features/applet-permissions.js';
export {
  trustList,
  trustForget,
  trustAdd,
  catalogDownload,
  catalogParse,
  packageDownload,
} from './features/miniapp.js';
