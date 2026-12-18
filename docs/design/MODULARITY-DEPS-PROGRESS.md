# Modularity progress: App.vue deps-контракты (Vault)

Актуально на 17.12.2026. Цель — App.vue перестаёт быть «сборочным цехом»
зависимостей: фичи читают владельцев состояния сами, а гейты не дают
потерять ключ контракта молча.

## Снятые `*Deps`-фабрики (App.vue)

| Фабрика | Владелец / примитив |
|---|---|
| `draftsDeps` | `drafts`-хранилище + владельцы |
| `starsDeps` | `uiStore/sessionStore/chatStore` |
| `foldersDeps`, `foldersToggleDeps` | `uiStore`, `foldersStore` |
| `transportDeps` | `uiStore.transportPreference` |
| `presenceDeps`, `presenceToggleDeps` | `identityStore`/`chatStore` |
| `localStoreDeps` | `local-store` |
| `chatUiRulesDeps` | `features/chat-ui-rules.js` |
| `groupAvatarsDeps` | `src/groups-runtime.js` (`groups-store`), `identityStore` |
| `geoMessageDeps` | `chatComposer`, `uiStore`, DOM-фокус |
| `proPlanDeps` | `relay-client`, `relay-idle`, `sessionStore` |
| `unreadDeps` | `chatComposer` (`unreadCounts`, `processedUnreadIds`), `sessionStore` |
| `bodyCacheDeps` | `mailboxState`, `sessionStore`; порядок ключей/таймер — в `history.js` |
| `notesDeps` | `src/notes-runtime.js` (singleton `notesStore`), `chat-store.loadSeq`, `src/chat-scroll.js`, `uiStore` |
| `ignoredUsersDeps` | `src/ignore-rules.js` (root-примитив), `contactsStore`, `identityStore`, `sessionStore`, `api.db`, `identity.accountNamespace` |
| `membersDeps` | `src/fingerprint-rule.js` (root-примитив), `identityStore`; перечитывание групп/каналов — в `App.inviteSelectedMembers` |
| `groupMetaDeps` | `src/avatar-heal.js` (root-примитив), `groupsStore`, `identityStore` |
| `windowDeps` (метод) | умолчания `invoke/db` внутри `settings-ui.windowDeps` |
| `callsDeps` | `defaultCallsDeps()` + `setCallsBindings` (состояние/переключатели звонка и эффекты — привязки App через proxy); все calls-функции без deps |
| `recoveryLoginDeps` | `defaultRecoveryLoginDeps()` (uiStore/sessionStore напрямую; сервисы api/crypto/invoke/db/relay/initNotifications и post-login эффекты — `setRecoveryLoginBindings`); recovery-session-smoke 181/181 (делегат проверяет `loginWithRecovery(null)`) |
| `authFlowDeps` | `defaultAuthFlowDeps()` (sessionStore email/password/login, uiStore формы смены почты/модалки) + `setAuthFlowBindings` (post-login эффекты/миграции); поля смены почты перенесены в uiStore-прокси; login/openChangeEmail/changeEmail без deps |
| `chatNavigationDeps` | `defaultChatNavigationDeps()` (владельцы + api; UI-модалки через uiStore) + `setChatNavigationBindings` (навигационные хуки App); selectChat/openChatByKey/selectGroup без deps |
| `accountLoadDeps` | `defaultAccountLoadDeps()` (session/chat/groups/identity/contacts/profiles владельцы, contactsStore/groupsStore) + `setAccountLoadBindings` (aliasesOf/группы/кэши/миграция) |
| `logoutDeps` | `defaultLogoutDeps()` (все сбросы через владельцев: session/chat/groups/contacts/identity/mailbox/messages/profiles/invites/ui; `invitesStore` — root `src/invites-runtime.js`) + `setLogoutBindings` (stopPolling/stopHeartbeats/resetIdentity userId) |
| `emailsDeps` | `defaultEmailsDeps()` + `setEmailsBindings` (loadCursors/saveCursors/processIncoming/processInvites/syncGroupAvatarsFromMeta/sendDeliveredReceipts); `loadEmails(null, silent)` |
| `groupManagementDeps` | `defaultGroupManagementDeps()` (chatStore/uiStore/groupsStore/identityStore/api/db/avatar-image, setGroupAvatar/setNewGroupAvatar) + `setGroupManagementBindings` (refreshGroupAccess/loadGroupMessages/scrollToBottom/broadcastGroupMeta); вызовы без deps |
| `channelsDeps` | `defaultChannelsDeps()` (свои channelById/noteChannel*; uiStore/chatStore/identityStore) + `setChannelsBindings` (saveDraft/cancelReply/nextTick/clipboard/confirm/prompt/closeChatMenu); канальные вызовы без deps |
| `groupDeps` | root `src/group-flow.js`: `defaultGroupDeps()` (session/chat/ui/groups/identity, applyCreated/resetDialog через владельцев) + `setGroupFlowBindings` (refreshGroupAccess); create/clone/rename без deps |
| `forwardDeps` | `defaultForwardDeps()` + `setForwardBindings` (forwardTo/nameOf/ephemeralTtlOf/buildEnvelope/setSending/markPending); состояние — владельцы; `startForward(deps|null,msg)`, `doForward(null,key)` |
| `editsDeps` | `defaultEditsDeps()` + `setEditsBindings` (tombstones/история/фокус); состояние — sessionStore/chatStore/groupsStore/identityStore/notesStore/uiStore/chatComposer; вызовы `edits` без deps |
| `chatUiDeps` | `defaultChatUiDeps()`: uiStore (меню/модалки), chatStore (активный чат), `setChatUiBindings` от App (refs/DOM/nextTick/copyText/isMobile); вызовы `chat-ui` без deps |
| `autocleanDeps` | `defaultAutocleanDeps()`: sessionStore/mailboxState/api.db; bodyCacheOrder/applyMirrors/persistBodyCache — явные хуки в App.runAutoclean |
| `appletStateDeps` | `defaultAppletStateSource()` в `features/miniapp.js`: владельцы (session/chat/groups/identity/profilesState), crypto/api/message-format; `onAppletBridgeMessage(null, ...)` |
| `pollDeps` | `defaultPollDeps()`: sessionStore/chatStore/groupsStore/identityStore/profilesState/chatComposer/uiStore/message-format; saveCurrentHistory/setSending — явные хуки в вызовах App |
| `receiptsDeps` | `defaultReceiptsDeps()`: identityStore (cryptoReady/peerKeys/peerPqKeys), chatStore (activeChat/type/group), groupsStore (groupKeys), crypto/api напрямую; loadSentReads/saveSentReads — явные хуки в `sendReadReceiptsFlow` |
| `ephemeralDeps` | `defaultEphemeralDeps()`: chatStore (activeChat/type/group), `messagesStore` (TTL/таймеры), `EPHEMERAL_OPTIONS` (root, один источник и для UI); addTombstone/addMidTombstone/saveCurrentHistory — явные хуки в вызовах App |
| `reportContentDeps` | `defaultReportDeps()` в `features/report-content.js`: uiStore (tr/toast), chatStore (activeChat/type), root sender-email, api.sendEmail, external-links; `reportMessageContent(msg)` — без deps |
| `reactionsDeps` | email/activeChat/picker из `sessionStore/chatStore/uiStore`, контекст сигнала реакции — `chatStore/groupsStore/identityStore`; legacy deps-формы сохранены для reactions-smoke |
| `callVideoDeps` | expVideo из `uiStore`, nextTick из `vue`, canvas — DOM-селектор `.call-overlay canvas.call-video-remote`; legacy deps-хуки сохранены для call-video-smoke |
| `profileDeps` | `profilesState` (displayName/userAvatarUrl/profiles), `sessionStore` (email/bio), `uiStore` (showAvatarUpload — поле из data() -> computed-прокси); `userAvatarUrl` в data() -> computed-прокси; legacy deps-хуки сохранены для profiles-smoke |
| `contactsDeleteDeps` | дефолты в `features/contacts-delete.js` (`identityStore.removePeerKey`, `chatStore` activeChat/type, `uiStore.tr`, глобальные `confirm/alert`); хук `loadContacts` передаётся явно в вызове App |
| `groupMembersDeps` | `src/group-admin.js` (isGroupAdmin/currentGroup), `api`, `uiStore` (поля/модалки/tr); эффекты refreshGroupMembers/refreshGroupAccess/createGroup — хуками в вызовах App; legacy-формы deps сохранены для смоуков |
| `keysDeps` | state owners (`identityStore` publicKey/cryptoReady/fingerprint/peerKeys, `chatStore` activeChat, `contactsStore` contacts, `uiStore` mobileChatOpen/showQRCode, `sessionStore` email); эффекты `openChatByKey/loadContacts` — хуками в вызовах App; legacy-совместимость deps-сеттеров сохранена для recovery-session-smoke |
| `envelopeBuildDeps` | `sessionStore`/`chatStore`/`profilesState` (displayName переехал в `profiles-runtime`), root `image-tools.js` (shrinkAvatar/compressImage вынесены из profiles), `message-format.newMessageId`, `envelope-rule.buildEnvelope` |
| `recoveryUiDeps` | `sessionStore` (email/loginError), `uiStore` (поля/модалка/тосты/tr), `api`; `restore-failure` и `recovery-escrow` вынесены в root-модули (`src/restore-failure.js`, `src/recovery-escrow.js`), фичи реэкспортируют |
| `recoveryEscrowDeps` | дефолты прямо в `features/recovery-escrow.js` (`DEFAULT_ESCROW_DEPS`: api/invoke/crypto/uiStore/sessionStore); `locateEscrowFlow` принимает либо `(wrappedJson, attempt)`, либо тестовый объект deps |
| `blockUserDeps` | root `src/ignore-list.js` (хранение/применение ignore-листа, `ignored-users.js` реэкспорт), `src/sender-email.js`, `chatStore` (активный чат/группа), `uiStore` (меню, тосты, tr); хук `loadMessages(chat)` передаётся явно в вызовах App |
| `migrateDeps` | хук `migrateOwnProfile` передаётся явно в вызове `MigrateFeature.migrateLocalStores` (эффект App-уровня, как у `members`) |
| `profilesDeps` | новый владелец `src/profiles-runtime.js` (`profilesState`: profiles/localProfiles), App data -> computed-прокси; UI-flow карточки/правки читает владельца сам |
| `clipboardExportDeps` | `src/clipboard.js`, `message-format.js`, `chatExport.js`, `chatStore` (messages/activeChat), `uiStore` (tr, modal `showExportMenu`; поле из `data()` -> computed-прокси) |
| `settingsUiDeps` | `uiStore` (`mailProvider/imap*/smtp*/appIconId/expCalls/expVideo`), `api`/глобальные `localStorage`/`document`; App `appIconId/expCalls/expVideo` из `data()` -> computed-прокси |
| `duressDeps` | `src/duress-runtime.js` (singleton `duressStateOwner`), состояние замка в `data()` заменено computed-прокси; эффекты (`logout/displayName/nextTick`) — необязательные hooks в вызовах App |
| `pinsDeps` | `src/message-pin.js` (root-модуль), `uiStore` (`pinnedMsgId/pinnedPreview`), `message-store.readPinned`, `groupsStore.groupKeys`, `groupAccessStore`; в `App.au` data-поля удалены -> computed-прокси; `groups-mut` перенесён в `message-pin-mut` |

Также в `groups-store.state.groups` перенесён список групп (был `App.data.groups`),
в `chat-store` — `loadSeq`, `processedUnreadIds`.

## Гейты (встроены в `npm run build`)

- `gate:mutation-patterns` (`mutation-gate --check-patterns`) — правка мутируемого
  региона не может молча ослепить набор мутаций (1281 мутация / 148 наборов).
- `gate:deps-contract` — прямые `deps.X` в теле функции есть ключами фабрики.
- `gate:deps-destructured` — деструктурированные контракты
  `function fn({ a, b })` сверяются с ключами `xxxDeps()` (0 рассмотренных
  вызовов = падение, от ослепления).
- `ctx-undef-gate` — голый `ctx` запрещён в `src/*.js` и `src/features/*.js`.
- `options-dup-gate` — дубли методов/computed/data в `.vue`.

## Осталось (крупные/связанные)

- **`groupMembersDeps`**, `channelsDeps`, `authFlowDeps`, `emailsDeps` и др. —
  фабрики, где ещё смешаны состояние компонента и эффекты соседних доменов;
  снимать по одной с обновлением смоука/мутаций и зелёным `npm run build`.

## Ближайшая очередь (разведка)

- **`keysDeps`** (22 ключа): state уже у владельцев (`identityStore` — publicKey/cryptoReady/fingerprint/peerKeys, `chatStore` — activeChat, `contactsStore` — contacts, `uiStore` — mobileChatOpen/showQRCode, `sessionStore` — email); остаются эффекты `openChatByKey`, `loadContacts` (хуки в вызовах App) и DOM-глобалы `alert/prompt`. Смоук `keys-smoke` (296 строк) держит `state.*` как подмену владельцев — при переносе `state` поля становятся getter/setter к `identityStore`/`chatStore`/`contactsStore`/`uiStore`/`sessionStore` (как сделано в `groups-smoke`/`duress-smoke`).
- **`groupMembersDeps`** (18): `group/isGroupAdmin/api/getFormField/setFormField/setModal/alert/toast/tr` переводимы на `chatStore`/`groupAccessStore`/`api`/`uiStore`; остаются эффекты `refreshGroupMembers`, `refreshGroupAccess`, `openAddMemberPopup`, `createGroup`, `closeCreateGroup` — передавать явными хуками в вызовах App.
- **`channelsDeps`** (19) и **`authFlowDeps`** (56): крупные; в `channels.js` состояние уже у `channelsStore/mailboxStore/uiStore/chatStore`, но много UI-эффектов (confirm/prompt/clipboard/скролл) — идти после `keys`.
- **`groupDeps`** (50): создание/клонирование/переименование групп; состояние у `groupsStore/chatStore/uiStore`, эффекты создания чата и мета-рассылки передавать хуками.
