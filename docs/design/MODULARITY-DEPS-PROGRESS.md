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

## Итог волны (снятие `*Deps` завершено)

- В `App.vue` не осталось ни одной фабрики `*Deps` (`grep -cE '^    [a-zA-Z0-9]+Deps\(\) \{' src/App.vue` → 0).
- Все привязки эффектов перенесены в `setup()` через `getCurrentInstance().proxy` (в `setup()` Options API `this === undefined`); фичи получают их через `set*Bindings`.
- `MembersFeature.inviteSelectedMembers` теперь сам делает перечитывание групп/каналов по хукам `loadGroups/loadChannels` — в `App.vue` own-логика **0** (`appvue-inventory`: 385 методов, 385 делегатов, own 0; `audit:arch`: «OK: App.vue — только делегаты»).
- `deps-destructured-gate` обновлён: при отсутствии деструктурированных вызовов считает `Feature.fn(null, ...)` (default-зависимости), чтобы гейт не «ослеп» и не падал ложно.
- Контроль: `npm run build` зелёный (включая `gate:mutation-patterns` 1281/148, `smoke:all`, `vite build`, `boot-smoke`).

## Следующая очередь (вне волны deps)

- `ChatArea.vue` — prop-bag (127 props + 16 v-model): переводить на прямое чтение владельцев/селекторов по фичам, без смешивания с фичами.
- 9 компонентов с прямыми импортами `api`/`features` (`AppletFrame`, `AppletsPanel`, `AvatarUpload`, `BotCatalogPanel`, `EmailCompose`, `EmailSettings`, `GroupSettings`, `SettingsPage`, `UserAvatar`).
- Поля `data()`/computed в `App.vue`, оставшиеся прокси на владельцев, и крупные UI-фичи Sfera (`ui/app.js`, `OrdersView.vue`, `ProfileView.vue`).

## 18.12: компоненты без прямого api (первый срез)

- `src/avatar-service.js` — root-адаптер аватаров (`getStoredAvatar/saveAvatar/removeAvatar` через `api`, синхронизация необязательна): `components/UserAvatar.vue` и `components/AvatarUpload.vue` больше не импортируют `api` напрямую.
- `scripts/avatar-service-smoke.mjs` (9/9) + `scripts/mutations/sets/avatar-service-mut.mjs` (6/6 поймано); `feature-coverage-gate` требует набор мутаций на каждый новый смоук.
- Осталось из 9 компонентов с прямыми импортами: `GroupSettings`, `EmailSettings`, `EmailCompose`, `SettingsPage`, плюс мета-компоненты `AppletFrame/AppletsPanel/BotCatalogPanel` (фичи через адаптеры).

- `src/email-accounts-service.js` — root-адаптер (`listEmailAccounts/createEmailAccount/deleteEmailAccount/sendEmailFromAccount`): `EmailCompose.vue` и `EmailSettings.vue` больше не импортируют `api` напрямую; смоук 7/7, мутации 4/4. Осталось: `GroupSettings`, `SettingsPage`, `AppletFrame/AppletsPanel/BotCatalogPanel`.

- `avatar-service.js` расширен функциями группы (`getStoredGroupAvatar/saveGroupAvatar`): `GroupSettings.vue` больше не импортирует `api`/`db`; смоук 15/15, мутации 10/10 (в наборе `avatar-service-mut`).

- `src/applet-frame.js` — root-модуль (iframe апплета); `features/applet-frame.js` стал реэкспортом, `AppletFrame.vue` больше не импортирует `features/*`; applet-frame-smoke 13/13, мутации 6/6.

- `src/bot-catalog.js` — root-модуль каталога ботов (фича-реэкспорт), `BotCatalogPanel.vue` без импорта features; `src/applets-service.js` — root-адаптер панели апплетов, `AppletsPanel.vue` больше не импортирует features/* напрямую; bot-catalog-smoke 24/24, мутации 6/6.

- `src/settings-service.js` — root-адаптер экрана настроек (`api/db/duressApi/accountNamespace/EXP_*/ProPlan/PdnNotice/uiStore`); `SettingsPage.vue` больше не импортирует `api`, `identity` и `features/*`. **Все 9 компонентов из исходного списка переведены** (остались только `CipherTool/KeyManager` → `crypto`, core-модуль).

- `src/ui-store.js` (root-доступ к `uiStore`); `ChatArea.vue` переведён на прямое владение 11 UI-полями (`chatSearchQuery`, `dragOver*`, `draggedNoteId`, `messageMenu`, `showChatSearch/showEmojiPicker/showEphemeralMenu/showExportMenu/showGroupSettings/showMembersList`) — `v-model` из App убраны (16 → 5: forwardTo, pollDialog, showAudioRecorder, showStarredOnly, newMessage).

- ChatArea: ещё 4 v-model на владельцев (`pollDialog`/`showAudioRecorder`/`showStarredOnly` — uiStore, `newMessage` — chatComposer root); `showAudioRecorder`/`showStarredOnly` убраны из `App.data` в computed-прокси uiStore. Остался 1 v-model (`forwardTo`). v-model 16→1.

- ChatArea: 12 read-state пропсов переведены на root-доступ к владельцам (`src/chat-state.js`, `src/channels-state.js`, `src/messages-state.js`, `ui-store.js`): activeChat/activeChatType/currentGroup, currentChannel, messages, editingMessage, replyTo, reactionPickerMsgId, pinnedMsgId/pinnedPreview, currentEphemeralTtl, showJumpToBottom; пропсы из App убраны (prop-bag 127→104, v-model 1).

- ChatArea: ещё 5 read-state (`expCalls`, `quickReactions`, `relayDeliveryMode`, `currentView`, `isAndroid`) → владельцы (`uiStore`/`sessionStore`/`relayState`, root-доступы `src/session-state.js`, `src/relay-state.js`); `currentView` убран из `App.data` в computed-прокси uiStore. prop-bag 127→99, v-model 1.

- ChatArea: `activeChatName`, `isGroupAdmin`, `activeChatIgnored` вычисляются в компоненте из root-владельцев (`chatStore`, `channelsStore`, `profilesState`, `contactsStore`, `groupAccessStore`) + prop `nameOf/isIgnored`; пропсы из App убраны (prop-bag 127→96, v-model 1).

- ChatArea: ещё 8 пропсов убраны — `mobileChatOpen` (uiStore), `relayStore` (root `relayState`, шаблон через `relayLimitReached`), `hasReplyQuote/replyQuote/replyBody/replyPreview/statusTitle/linkify` (прямой `message-format.js`); prop-bag 127→88, v-model 1.

- ChatArea: ещё 5 пропсов внутрь — `sending` (root `src/sending-runtime.js`, App больше не создаёт sendingStore локально), `transportPreference/transportChip` (uiStore + root `transport-service.js`), `ephemeralOptions` (root `ephemeral-options.js` + uiStore.tr), `isAndroidClient` (navigator); prop-bag 127→83. `owner-contract-gate` расширен на root `*-runtime.js` синглтоны (sendingStore/invitesStore/…) — не ослеп после переноса владельцев из App.

- `src/stars.js` — root-модуль звёзд (`isStarred/toggleStar/loadStarredFor`), `features/stars.js` — реэкспорт; ChatArea импортирует `isStarred` из root (проп убран, prop-bag 127→82); stars-smoke 17/17, property-smoke 11/11, stars-mut 8/8.

- ChatArea: `groupAvatars/groupIconMap` (groupsStore), `channelAvatars` (channelsStore), `peerKeys` (root `identity-state.js`) переведены внутрь компонента; пропсы убраны (prop-bag 127→78).

- ChatArea: `ephemeralLabel` (root `ephemeral-service.js`), `msgSenderEmail` (root `sender-email.js`), `pollVotes/pollOptionCount/pollLead/pollLeadLabel` (root `poll-service.js`) взяты внутри компонента; пропсы убраны (prop-bag 127→72).

- ChatArea: `nameOf/avatarOf` (root `src/profile-service.js` над `profilesState`+`identityStore`), `isIgnored` (root `ignore-rules.js` + contact/identity владельцы), устаревший дубль `showJumpToBottom` убраны из props; prop-bag 127→68.

- ChatArea: `filteredMessages` вычисляется в компоненте по `messages`, `showStarredOnly`, `starredMap` (uiStore) и `chatSearchQuery`; пропс из App убран (prop-bag 127→67).

- ChatArea: `forwardTargets` (root `forward-service.js` над владельцами), `membersLabel` (useI18n.tnFor в компоненте), устаревший дубль `showJumpToBottom` убран из props; prop-bag 127→64.

- ChatArea: `proActive` (root `pro-plan-service.js` + `relayState`), `trialBusy`/`voicePlayingId` (uiStore; удалены из `App.data` → computed-прокси); prop-bag 127→61.

- `src/viewport.js` — реактивный размер окна (`viewportState`, `isMobileViewport`); ChatArea вычисляет `isMobile` сам (проп убран), prop-bag 127→60.

- `src/bot-chats-runtime.js` + `bot-chats-service.js`: карта чатов-ботов вынесена из `App.data` в reactive-владельца (`botChats` — computed-прокси), ChatArea вычисляет `isBotChat` сам (проп убран; prop-bag 127→59).

- `src/bot-commands-runtime.js` + `bot-commands-service.js`: `botCmdHints` вынесены из `App.data` в reactive-владельца (computed-прокси), ChatArea вычисляет `botCommandPalette` сам (проп убран; prop-bag 127→58).

- ChatArea: `toggleStar` (root `stars.js`), `insertEmoji` (root `chat-ui-service.js`), `callEventLabel/callPillIcon/canCallBack` (root `calls-service.js` над чистыми правилами и владельцами), `setReply/cancelReply` (uiStore напрямую) — 7 пропсов убраны; prop-bag 127→51.

- ChatArea: `copyText/copyMessageText/copyMessageAll` (root `clipboard-service.js`), `toggleReaction/toggleReactionPicker` (root `reactions-service.js`), `closeMobileChat/jumpToBottom` (root `chat-ui-service.js`), устаревший дубль `showJumpToBottom` убраны; prop-bag 127→43.

- ChatArea: `openContactCard/openContactEdit` (root `profile-service.js`), `cycleTransportPreference` (root `transport-service.js`), `cancelEdit` (root `edits-service.js`), `applyEphemeral` (root `ephemeral-service.js`), `exportAsJSON/exportAsTXT` (root `clipboard-service.js`) — 7 пропсов убраны; prop-bag 127→36.

- ChatArea: `openImageViewer` (uiStore viewingImage), `openUrl` (root `external-links.js`), `startForward` (root `forward-service.js`), `startEditMessage` (root `edits-service.js`), `onMessagesScroll/openMessageMenu/onMessageTextClick` (root `chat-ui-service.js`) — 7 пропсов убраны; prop-bag 127→29.

- ChatArea: `onNoteDragStart/Over/Leave/Drop` (root `notes-service.js`), `sendGeoMessage` (root `geo.js`), `startCall/callBack` (root `calls-service.js`), `reportMessageContent` (root `report-content-service.js`), `openAddMemberPopup` (root `group-members-service.js`) — 9 пропсов убраны; prop-bag 127→20.

- ChatArea: `addReaction` (root `reactions-service.js`), `doForward` (root `forward-service.js`), `copyChannelLink` (root `channels-service.js`), `scrollPinnedToView` (root `message-pin.js`), `relayExplainDelivery` (root `relay-service.js`) — 5 пропсов убраны; фактический prop-bag = 24 (уточнено по defineProps).

- ChatArea: `openProOffer/startTrial` (root `settings-ui-service.js`; `settingsStartSection` → uiStore-прокси) и проп `t` (локальный `useI18n().t` в компоненте) убраны — prop-bag 21.

- ChatArea: `applyBotCommand/onComposerTab` перенесены в компонент через root `bot-commands-service.js` (черновик → `chatComposer.setDraft`, фокус через ref `messageInput`); prop-bag 21→19.

- ChatArea: `pinGroupMessage/unpinGroupMessage` (root `message-pin.js`), `refreshGroupFull` (root `group-management-service.js`), `deleteMessage/deleteMessageForMe` (root `edits-service.js`), `trustMiniAppAuthor/installMiniapp/openMiniapp` (root `miniapp-service.js`), `onBotCallback` (root `bot-ui-service.js`) — 9 пропсов убраны; prop-bag 19→10.

- ChatArea: `downloadAttachmentFile/toggleVoiceNote` — root `attachments-service.js` (voicePlayingId через uiStore, isAndroidClient по UA); prop-bag 10→8.

- ChatArea: `castPollVote/sendPoll` — root `poll-service.js` (saveCurrentHistory через `history` + `chatComposer`, setSending через `sending-runtime`); prop-bag 8→6.

- ChatArea: `blockSenderOfMessage/unblockActiveChat` (root `contact-block-service.js` + `setContactBlockBindings.loadMessages` в App), `downloadDodAttachment` (root `attachments-service.js`, `dodCache` → root `dod-cache-runtime.js`, forceUpdate через proxy компонента) — prop-bag 6→3.

- ChatArea: последние 3 пропса (`sendMessage/sendAudioMessage/handleFileSelect`) перенесены в root `send-service.js` (владельцы/фичи + `setSendBindings` для эфимеров/lastSend/watchdog в App); **prop-bag = 0**, v-model 1 (`forwardTo**).

- ChatArea: пустой `defineProps` удалён (ноль пропсов), шапка-комментарий обновлена; v-model `forwardTo` остался.

- Sidebar: 18 пропсов переведены на root-владельцев/сервисы (`viewport.js`, `uiStore` form/modal, `chatStore`, `channelsStore`, `groupsStore`, `contactsStore`, `identityStore`, root `mailbox-state.js`, `bot-chats-runtime.js`, `profile-service.js`, `chatComposer.unreadOf`, root `unread-service.js`, `useI18n`); prop-bag 28→10 (остались фильтрованные списки/папки/архив/присутствие/appIconUrl).

- Sidebar: оставшиеся 10 пропсов сняты (root `sidebar-service.js` для фильтров/архива/папок/присутствия, `appIconUrl`/`showArchived`/`activeFolder`/`emailError` через uiStore/mailboxState); исправлено `mailboxState.state.channels`; пропсов 0. Комментарий и пустой defineProps убраны.

- ContactList: все 24 пропса сняты — вычисления/владельцы внутри компонента (root `sidebar-service.js`, `mailboxState.state.channels`, `channelsStore`, `groupsStore`, `contactsStore`, `identityStore`, `botChatsState`, `profile-service`, `unread-service`, `chatComposer.unreadOf`, `uiForm/uiModal`); Sidebar передаёт только события.

- FoldersBar: 0 пропсов — `folders` из root `sidebar-service.js`, `active` из uiStore (`activeFolder`); ContactList передаёт только `@select`.

- ChatHeader: 24→0 пропсов. Новый root `active-chat-name.js` (общее правило имени чата для ChatArea/ChatHeader); ChatHeader берёт состояние у root-владельцев/сервисов (`chatStore`, `channelsStore`, `groupsStore`, `identityStore`, `messagesStore`, `relayState`, `groupAccessStore`, `viewport`, `profile-service`, `ephemeral-service`, `bot-chats-service`, `pro-plan-service`, `uiStore`), на границе только события.

- MessageList: 7→0 пропсов — `list` из root `message-list-service.js` (общее правило фильтрации, его же использует ChatArea), `chat/type/isAdmin` из `chatStore`/`groupAccessStore`, `starredOnly/pinned*` из `uiStore`; ChatArea передаёт только ref и события.

- MessageItem: 22→1 пропс (остался только `msg`). Остальное внутри: `isGroup/isAdmin/notes` из `chatStore`/`groupAccessStore`; `dragOverId/dragOverPos/reactionPickerId/voicePlayingId` из `uiStore`; `quickReactions` из `sessionStore`; `isAndroidClient` по UA; `nameOf/avatarOf` `profile-service`; `senderOf` root `sender-email.js`; `linkify/reply*/hasReplyQuote/statusTitle` `message-format.js`; `isStarred` root `stars.js`; call/poll помощники — root `calls-service.js`/`poll-service.js`.

- Модалки/композер переведены на 0 пропсов: PollDialog (uiModal pollDialog), ForwardDialog (uiForm forwardTo + root forwardTargets), EmojiPicker (uiModal showEmojiPicker), AudioRecorder (uiModal showAudioRecorder); ChatArea передаёт только события.

- ChatMenuOverlay: 18 пропсов + 2 v-model → 0. Новый root `chat-menu-service.js` (folders/channels/block/unread/sidebar); `chatMenu`, `chatFolderNewName`, `folderDialogOpen` из uiStore; `t`/`isIgnored` внутри; App передаёт только компонент без атрибутов.

- 5 компонентов → 0 пропсов/моделей: ImageViewerModal (viewingImage/close + attachments-service), GroupMembersModal (uiModal/showMembersList, chatStore, profile-service), ChannelPanelModal/CreateChannelModal/JoinChannelModal (uiStore form/modal, mailboxState, channels-service wrappers select/create/join); App передаёт только компоненты.

- CreateGroupModal (5 props + 2 model → 0) и GroupSettings (4 props → 0): root `group-create-service.js` (createGroupFlow/createGroupAndClose/onNewGroupAvatarSelected), `profile-service.mergedProfiles()`, `chatStore`/`groupAccessStore`/`contactsStore`; App передаёт только компоненты.

- LoginScreen: 17 пропсов + 11 v-model → 0. Новый root `login-service.js` (PdnNotice/AuthFlow/Recovery/RecoveryUi/SettingsUi/mailProviders); email/password — sessionStore, остальные поля/модалки — uiStore, `t`/pdn-подписи/подсказка провайдера внутри; App передаёт только `v-if`.

- Sfera UI: `src/ui/app.js` разгружен — загрузчики (`load`, `loadThumbs`, `loadSync`, `readBase64`, `loadContactProfile`, `loadDiscussion`, `loadAllDiscussions`, `fetchAudienceMembers`) вынесены в `src/ui/loaders.js` (factory над state/bridge/clock); `test:contract` 14/14 и `npm run build` зелёные.

- Sfera UI: `src/ui/orders.js` — заказы/брони/настройки/возвраты/доставка/автоответы вынесены из `ui/app.js` (factory `createOrdersApi({state,bridge,clock,load})`, spread в createAppState); app.js 1267→983. Гейты `order-contract-check` и `storefront-contract-check` расширены читать `app.js + orders.js` (как Vault-гейты); test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/channels.js` (231 строка) — публичные/платные каналы, их публикации/комментарии, реакции на посты, receiveInbox вынесены из `ui/app.js` (factory `createChannelsApi`); app.js 983→761. test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/business.js` (95 строк) — лицензии, бизнес-карточка, витрина-экспорт и каталоги продавцов вынесены из `ui/app.js` (factory `createBusinessApi`); app.js 761→674; `order-contract-check` видит business.js. test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/profile.js` (151 строка) — профиль/контакты/приглашения/сферы/истории вынесены из `ui/app.js` (factory `createProfileApi({state,bridge,clock,load,fetchAudienceMembers})`); app.js 674→532. test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/social.js` (98 строк) — стикеры/избранное/голосовые комнаты/presence вынесены из `ui/app.js` (factory `createSocialApi({state,bridge})`); app.js 532→442. test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/media.js` (114 строк) — загрузка/аватар/библиотека/превью и publishWithMedia вынесены из `ui/app.js` (factory `createMediaApi({state,bridge,clock,load,readBase64,loadThumbs,loadSync})`); app.js 442→336. test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/staff.js` (27) + `src/ui/publishing.js` (34) — сотрудники/аудит и публикация/acceptLink/companion вынесены из `ui/app.js`; app.js 336→290. `order-contract-check` видит staff/publishing. test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/moderation.js` (жалобы/блокировка) + `src/ui/shell-api.js` (вкладки/локаль/тема/черновик) вынесены из `ui/app.js`; app.js 290→218 (композиционный корень: state/init/load-обёртки). test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/orders-view-helpers.js` — форматирование/разбор форм заказов (price/when/invoiceVerdict/orderFacts/orderHasProblem/invoiceVerdictClass/contactLabel/toKopecks/parseLabels/toSlot/catalogLabel) вынесено из `views/OrdersView.vue` (771→~680?); `order-contract-check` читает helpers вместе с OrdersView; test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/orders-view.js` (374) — контроллер экрана заказов (refs/computed/onMounted/действия) вынесен из `OrdersView.vue`; компонент 703→420 (тонкий script setup + деструктуризация контроллера); test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/profile-view.js` (343) — контроллер экрана профиля (refs/watch/форма/лицензия/бизнес-карточка/истории) вынесен из `ProfileView.vue`; компонент 592→330 (тонкий script + компоненты секций); test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/contacts-view.js` (294) — контроллер экрана контактов (presence-таймер, роли, сферы, приглашения/заявки) вынесен из `ContactsView.vue`; компонент 454→222; test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/channels-view.js` (224) — контроллер экрана публичных каналов (список, планы, посты/медиа, синк, комментарии) вынесен из `ChannelsView.vue`; компонент 360→186; test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/create-view.js` (110) + `src/ui/storage-view.js` (59) — контроллеры CreateView (черновик/вложение/сфера/публикация) и StorageView (upload/preview/quota) вынесены; CreateView 220→141, StorageView 147→108; test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/feed-view.js` (160) — контроллер экрана ленты (жалобы/блокировка, избранное, фильтр, типы медиа, openMedia) вынесен из `FeedView.vue`; компонент 258→129; test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/paid-channels.js` (192) — контроллер PaidChannels (платные каналы/подписчики/пакеты/заказы/доставка) вынесен; компонент 333→194; test:contract 14/14, build зелёные.

- Sfera UI: контроллеры `ui/post-discussion.js` (62), `ui/stories-section.js` (36), `ui/stickers-section.js` (61); PostDiscussion 98→59, StoriesSection 44→26, StickersSection 73→33; test:contract 14/14, build зелёные.

- Sfera UI: `src/ui/rooms-section.js` (113) — контроллер голосовых комнат (create/join/leave + адаптер room_audio) вынесен; RoomsSection.vue 136→55. UI-долг Sfera по экранам/компонентам закрыт (остался презентационный MediaPreview). test:contract 14/14, build зелёные.

- Vault: добавлен root `src/translate-service.js` (офлайн-перевод через Rust-команды `vault_translate_*`, хранение перевода в uiStore `translations`); в меню сообщения ChatArea — пункт «Перевести/Скрыть перевод», MessageItem показывает перевод под текстом; ключи перевода ru/en/zh; build/boot зелёные.
- Vault: перевод закрыт тестами — `scripts/translate-service-smoke.mjs` (10 проверок: запись перевода, язык, обрезка текста, глоссарий, скрытие, пустой текст, тост ошибки) + набор `translate-service-mut` (5/5); build/boot зелёные.
- Sfera: контроллер комнат закрыт гейтом `tests/ui/rooms.mjs` (в `test:contract`): createRoom → joinRoomNow (URL /relay/room-ws, room/token/cap/paid, микрофон), повторный join не открывает второе соединение (guard `joined`), ошибка входа снимает unsub/закрывает audio; `test:contract` и build зелёные.
- Sfera: `tests/ui/room-audio.mjs` в `test:contract` — транспорт комнаты без устройства: WS-URL/token/room/cap/paid, управляющий кадр через roomSignal, бинарный кадр → roomAudioOpen → PCM в AudioBufferSource, микрофон → PCM → roomAudioSeal → отправка, повторный startMic не дублирует захват, без ключа микрофон не стартует; test:contract/build зелёные.
- Качество: `gate:delegate-wiring` зелёный (явный сеттер в `toggleReactionPicker`, module-level setBodyCacheOrder/setCursorsCache в allowlist с причиной; `reactions-mut` 8/8), `gate:hygiene` зелёный (CJK в тесте translate.rs переведён в unicode-escape), `cargo test translate` 3/3, Vault build/boot зелёные. Остаются: `gate:service-boundary` (долг 32→54: новые фичи тянут session-store; нужна карта/рефакторинг) и `gate:mutation-density` (новые root-модули и Rust-модули без наборов).
- Граница сервисов: 47 фич переведены с прямого импорта `./session-store.js` на корневые владельцы (`../ui-store.js`, `../chat-state.js`, `../session-state.js`, `../mailbox-state.js`); карта `feature-service-map.json` объявляет translate.js и все фактические примитивы; смоуки обновлены под новые спецификаторы; долг 32→19 (baseline опущен до 19), `gate:service-boundary` зелёный, build/boot зелёные.
- Мутации Rust: добавлены наборы `rust-room-sfu` (5/5: потолок/удаление пустой/эхо/не-участник/счётчик) и `rust-translate` (5/5: порог языка/пустой/длинная фраза/регистр); остаток mutation-density — root-адаптеры без наборов (нужны EXEMPT с причинами) и 7 новых Rust-модулей.
- Mutation-density: root-адаптеры/рантайм-обёртки и 5 фич-реэкспортов внесены в EXEMPT с причинами; добавлены rust-наборы applet_catalog/bot_catalog/bot_commands/bot_files/bot_ui/miniapp/telegram_export (все убиты; тест telegram усилен: service-сообщение с текстом; applet_catalog — доверие при пустом списке), JS-набор groups-mut 5/5; baseline переписан: 241 модуль / 2613 мутаций / 0 дыр; build/boot зелёные.
- Обновления: Android-кнопка «Обновить» в SettingsPage ведёт в магазин (`market://details?id=com.vault.vault`), а не на APK с сайта; в Kotlin openUrlCompat — запасной путь на веб-каталог RuStore, если market:// не обработан. Kotlin compile OK, build/boot зелёные; правило закреплено в AGENTS.md.
- Обновления: добавлен `scripts/update-compat-gate.mjs` в `npm run build` — сверяет applicationId/namespace/Kotlin-путь, semver→versionCode в tauri.properties, единый release-keystore для APK/AAB, market://-обновление и RuStore-фолбэк, отсутствие удаления кредов при отказе авто-входа, стабильный путь vault.db. Rust-тест `reopen_keeps_arbitrary_account_data_like_update` подтверждает на произвольном аккаунте, что kv (контакты/настройки/каналы/папки) и история чата переживают переоткрытие БД как обновление. build/boot зелёные.
- Sfera: добавлен `sfera/scripts/update-compat-gate.mjs` (в `npm run build`): com.vault.sfera совпадает в tauri.conf/build.gradle/AndroidManifest/Kotlin; 0.1.3→versionCode 1003; единый sfera-release.keystore/alias sfera в build-aab; identity.json/blobs в стабильном app_data_dir без версии; запуск не удаляет identity/каталог данных. test:contract/build зелёные.
- 19.12: видеохостинг — ADR-013 (`docs/design/adr-013-video-hosting.md`) и первый крейт `sfera/crates/video-policy` (чистые правила доступа: public/unlisted/contacts/spheres/selected/private, capability view/download/embed/comment/react/share, owner/editor, пароль/оплата/срок, embed allowlist). 15 интеграционных тестов; мутационный набор `rust-video-policy` 10/10; Sfera `test:contract` и `build` зелёные; план Phase 0–8 + привлечение клиентов — `.hermes/plans/2026-12-19_150224-video-hosting-plan.md`.
- 19.12: `sfera/crates/video-manifest` — `VaultVideoManifestV1` (рендишены/постер/сториборд/субтитры/главы/policy_hash), канонический JCS, `video_id` = SHA-256 домен+канон, подпись/проверка в домене `vault-video-manifest:v1\0` ключом идентичности Sfera; 8 тестов; мутации `rust-video-manifest` 10/10; чужой домен/ключ/подмена поля отвергаются.
- 19.12: `sfera/crates/video-grant` — подписанный `VideoGrantV1` (issuer/grant_id/video_id/policy_hash/subject_kind/capabilities/issued_at/expires_at/key_wrap) в домене `vault-video-grant:v1\0`; обёртка ключа: public hex, PQ-hybrid конверт (`social-delivery`), пароль (Argon2id 19 MiB/2/1 + XChaCha20-Poly1305 с AAD video_id/policy_hash), unlisted-ссылка (link_id=SHA-256(домен‖secret), HKDF salt=video/policy + XChaCha), `check_grant`/`unlock_grant_key`; 11 тестов, мутации `rust-video-grant` 14/14.
- 19.12: `sfera/crates/video-transcode` — чистый план транскодирования: лестница 240/360/480/720/1080/1440/2160p с битрейтами, no-upscale (маленький исходник → один `source`-рендишен), сохранение портретной/ландшафтной ориентации, поворот 0/90/180/270, потолки `max_short_side`/`max_bitrate_bps`, аудио-только план, выбор кодеков H264/H265/AV1 и AAC/Opus, сегменты; 10 тестов, мутации `rust-video-transcode` 11/11.
- 19.12: `sfera/crates/video-runner` — разбор `ffprobe` JSON в `SourceMedia` (потоки/длительность/format fallback, rotation из side_data/tags с нормализацией −90→270) и детерминированные аргументы `ffmpeg` по `TranscodePlan`: HLS fMP4-сегменты, scale/битрейт/кодек (libx264/libx265/libsvtav1, aac/libopus), `-an`/`-vn`, force_key_frames по границе сегмента, имена выходов по рендишенам; 10 тестов, мутации `rust-video-runner` 9/9.
- 19.12: `video-runner` исполнение: `run_ffmpeg` (ненулевой код/stderr), `probe_file` (ffprobe → SourceMedia), `run_plan` (создаёт каталоги, исполняет ffmpeg по плану), `encrypt_rendition_file` (файл → `VAULTBLOB1`, ключ не логируется); интеграционный тест на реальном ffprobe/ffmpeg 9: 1-секундный клип 640x360 → план 240p/360p → HLS fMP4 (init+segments) → шифрование init и обратная расшифровка; всего 13 тестов, мутации `rust-video-runner` 12/12.
- 19.12: `video-manifest` расширен под HLS: `VideoRendition` теперь либо одиночный `blob_id` (MP4/оригинал), либо HLS (`playlist_blob_id` + `init_blob_id` + `segments: Vec<VideoSegment{blob_id,size}>`); валидатор не даёт пустой/смешанный/неполный HLS и нулевые сегменты; 10 тестов, мутации `rust-video-manifest` 14/14.
- 19.12: `video-runner::encrypt_hls_rendition` — разбор `index.m3u8` (EXT-X-MAP + сегменты, защита от путей/..), шифрование `playlist`/`init`/segments в отдельные `VAULTBLOB1` со своим nonce_prefix, сборка `VideoRendition` (playlist_blob_id/init_blob_id/segments/размер); порядок сегментов и отказ чужого ключа проверены; реальный ffmpeg-тест расширен шифрованием HLS; 16 тестов, мутации `rust-video-runner` 20/20.
- 19.12: `sfera/crates/video-pipeline` — сквозной проход `produce_video`: ffprobe → план лестницы → ffmpeg HLS → шифрование рендишенов (`encrypt_hls_rendition`) → подписанный манифест (`video-manifest`) с `video_id`; реальный интеграционный тест 640x360/1с → 2 HLS-рендишена → расшифровка playlist/init/segment + проверка подписи/метаданных/`video_id`; 3 теста, мутации `rust-video-pipeline` 7/7.
- 19.12: `sfera/crates/video-delivery` — чистое правило выдачи: `resolve_video_blob(manifest, grant, policy_hash, now, rendition, part)` проверяет подпись манифеста/гранта, view-capability, привязку к видео/политике/сроку, выбирает рендишен (по имени или самый высокий битрейт), возвращает `ResolvedBlob { blob_id, content_type, size, part }` для Playlist/Init/Segment/Single/Auto; ошибки границ/неизвестного рендишена/неподдерживаемой части; 5 тестов, мутации `rust-video-delivery` 8/8.
- 19.12: FFI видео в `social-ffi/src/video.rs`: команды `social_video_resolve` (манифест+грант+policy_hash/срок/rendition/part → ResolvedVideoBlobDto), `social_video_manifest_id` (проверка подписи → video_id), `social_video_policy_evaluate` (policy+viewer → access DTO); зарегистрированы в handles/generate_handler, добавлены в `src/ui/bridge.js` (`videoResolve/videoManifestId/videoPolicyEvaluate`) и проверены в `tests/ui/bridge.mjs`; 4 Rust-теста, test:contract/build зелёные.
- 19.12: `sfera/crates/video-store` — локальное хранилище видео: `VideoRecord` (подписанный манифест, политика, локальный ключ 0600, гранты) в `<keys_dir>/video/videos.json`, шифроблобы в `video/blobs/<id>.blob`; `import_encrypted_dir` копирует playlist/init/segments из выхода конвейера, `open_video_range` проверяет принадлежность блоба манифесту и расшифровывает только запрошенный Range; `save_record` сверяет подпись/video_id/ключ; `Debug` скрывает ключ; 7 тестов, мутации `rust-video-store` 8/8 (тест усилен: пересчёт video_id при подмене тела ловит обход подписи).
- 19.12: видео-протокол `sfera-media://video/<video_id>/<blob_id>`: `stream.rs` разбирает путь (`parse_media_path` → Library/Video), `serve_video_range` отдаёт Range через `video-store::open_video_range` (проверка manifest-членства, MIME по роли блоба, 416/404/206), `video_media_url` строит платформенный URL; FFI-команда `social_video_media_url` проверяет запись+членство; Tauri-обработчик схемы маршрутизирует Library/Video; бридж `bridge.js::videoMediaUrl` + проверка в `bridge.mjs`; 2 новых теста в stream (пути+Range) и 1 в video.rs; мутации `rust-video-stream` 4/4; `test:contract`, `build`, `cargo check` src-tauri — зелёные.
- 19.12: публикация видео без выпуска ключа в JS: `VideoPolicy::hash()` (канонический SHA-256 политики, 16 тестов video-policy), `social_video_publish` — ffmpeg/HLS/шифрование в `spawn_blocking`, ключ генерируется и остаётся в Rust, проверка владельца политики и входного файла, `video-store::import_encrypted_dir`, DTO без ключа/путей; 4 теста в `video.rs` (включая реальный прогон ffmpeg), `bridge.js::videoPublish` + проверка в `bridge.mjs`; мутации `rust-video-publish` 4/4; `test:contract`, `build`, `cargo check` src-tauri — зелёные.
- 19.12: в `video-policy` добавлена видимость `subscribers` (подписчики канала `channel_id`) и `ViewerContext.subscribed_channels`; отказ `NotSubscriber` при отсутствии подписки/канала; блокировка по-прежнему сильнее. Закрыты все аудитории: public, unlisted, contacts, spheres, selected, subscribers, private + ограничения пароль/оплата/срок; тест `subscribers_visibility_requires_channel_membership`, мутации `rust-video-policy` 11/11 (добавлена мутация «подписчики видят без подписки»).
- 19.12: выдача грантов: `sfera/crates/video-issue` — `issue_public` (только public без пароля/оплаты), `issue_link`/`generate_link_grant` (только unlisted, секрет ссылки отдельно, Debug скрывает), `issue_password` (только password_required, не private), `issue_recipient`/`issue_entitlement`/`issue_addressed` (PQ-hybrid, проверка `video_policy::evaluate`, отказ `NotEligible`), срок политики в гранте; 8 тестов, мутации `rust-video-issue` 9/9. FFI: `social_video_issue_public/link/password` — проверяют совпадение policy_hash манифеста, пишут грант в `video-store`, DTO без ключа файла; `bridge.js::videoIssuePublic/Link/Password` + проверка; 10 тестов video.rs, мутации `rust-video-publish` 5/5; test:contract/build/cargo check зелёные.
- 19.12: адресная выдача грантов по аудитории: `video_store::add_grants` (пакетно), `social_video_issue_audience` — `issue_audience_at` определяет получателей из книг Rust: contacts (принятые), spheres (члены сфер), selected (selected_fps), subscribers (подписчики канала `paid-channels.json`, проверка владельца канала); PQ-hybrid гранты через `issue_recipient` с `ViewerContext` (relation/сферы/подписки/paid entitlement), заблокированные/без ключей/не прошедшие политику — в `skipped` с причиной, гранты пишутся в запись; парольная политика/public/private отвергаются до выдачи; DTO без секретов; `bridge.js::videoIssueAudience` + проверка; 2 теста (контакты/selected/no_keys, подписчики+отказы), мутации `rust-video-publish` 7/7; test:contract/build/cargo check зелёные.
- 19.12: пакет доступа и доставка грантов: `sfera/crates/video-inbox` — `VideoAccessPackage` (манифест+политика+грант, проверка подписей, video/policy hash, capabilities ≤ политики, адресность fingerprint, срок, `verify_for_recipient`), inbox-файл 0600 (put/update/dedupe/list/remove, newest-first); 6 тестов, мутации `rust-video-inbox` 12/12. FFI: `prepare_grant_delivery` (PQ-конверт с пакетом, адрес из linked-контакта/override, отказ для public/без ключей), `social_video_send_grant` (enqueue в outbox), ветка `receive_envelope_at` для `video_access` (проверка subject fp → inbox), `social_video_inbox`; `bridge.js::videoSendGrant/videoInbox` + проверка; сквозной тест owner→sealed→recipient inbox; test:contract/build/cargo check зелёные.
- 19.12: прогрессивный MP4 для обычного `<video>`: `video-runner::{video_mp4_args, progressive_name, encrypt_single_rendition}` и `video-pipeline::produce_video_with_progressive` (HLS-рендишены + `<профиль>-mp4` с одним `blob_id`); `social_video_publish` использует его; FFI `social_video_list` (свои видео с рендишенами/grants_count/progressive_blob_id) и `social_video_play` (URL Range-плеера, проверка блоба); `bridge.js::videoList/videoPlay`; UI: `src/ui/video-section.js` + `src/components/VideoSection.vue` в «Хранилище» (список своих и полученных, плеер `<video>`), локали ru/en/zh, `tests/ui/video.mjs` в `test:contract`; тест pipeline, мутации `rust-video-pipeline` 8/8; test:contract/build/cargo check зелёные.
- 19.12: публикация из библиотеки: `social_video_publish_library` — берёт зашифрованное видео из `social-library`, расшифровывает кусками Range в temp, прогоняет конвейер с прогрессивным MP4, импортирует в `video-store` (ключ не покидает Rust, temp удаляется); `VideoPublishRequest.visibility` для выбора видимости без конструкции политики в JS; UI-форма в `VideoSection.vue` (видео из библиотеки, название, видимость private/public/unlisted/contacts) + `videoPublishFromLibrary`; локали ru/en/zh, тесты video/bridge, сквозной тест library→publish→public grant→play; мутации `rust-video-publish` 8/8; test:contract/build/cargo check зелёные.
- 19.12: экран доступа к видео: `social_video_grants` (метаданные грантов без обёрток/ключей), `VideoLinkGrantDto.url` (`sfera://video/<id>#<secret>`), `password_required` при публикации; UI в `VideoSection.vue` — панель «Доступ» (публичный грант, ссылка, пароль, контактам, список грантов), чекбокс «Требовать пароль»; app.js-методы `videoGrants/videoIssuePublic/Link/Password/Audience`; локали ru/en/zh, тесты video/bridge; test:contract/build/cargo check зелёные.
- 19.12: шифроблобы видео как адрес хранилища: `video-runner` теперь возвращает SHA-256 всего файла `VAULTBLOB1` (как `social-upload`), поэтому `BlobStore::put` проходит checksum; `video-store` получил `locators.json` (save/locators_for), `manifest_blob_ids`, `open_video_range_store` — локальный файл первым, иначе Range-чтение из `BlobStore` по locator с расшифровкой; `video-inbox::VideoAccessPackage.blob_locators` (валидация принадлежности манифесту); FFI `upload_video_blobs` (загрузка всех блобов записи в текущий store, вызывается после публикации из библиотеки), `prepare_grant_delivery` кладёт locators в пакет; `serve_video_range` читает через `open_video_range_store`; тесты video-store/inbox/social-ffi; мутации store 8/8, inbox 12/12; test:contract/build/cargo check зелёные.
- 19.12: воспроизведение полученного видео: `VideoRecord.received` (полученные не попадают в «мои видео»), `social_video_inbox_play` — разблокирует грант (PQ/пароль/ссылка/public), материализует запись с ключом и locators, возвращает URL; `play_at` принимает remote locator; UI inbox — поля пароля/секрета ссылки и кнопка «Смотреть»; bridge/bridge.mjs; тест inbox_play (неверный пароль → отказ, верный → URL/запись/locators); test:contract/build/cargo check зелёные.
- 19.12: импорт/экспорт пакета доступа: `social_video_export_package` (манифест+политика+грант+locators для гранта), `social_video_import_package` (parse/validate, проверка subject fp, разблокировка гранта паролем/ссылкой/PQ, inbox put); UI-поле «Вставьте пакет доступа (JSON)» + «Импортировать пакет» (использует поля пароля/секрета ссылки); bridge `videoExportPackage/videoImportPackage`; локали ru/en/zh, тесты video/bridge; test:contract/build/cargo check зелёные.
- 19.12: репликация блобов по запросу: `social_video_upload` (`upload_at` → `upload_video_blobs`), `locators_count` в `VideoOwnerItemDto`, UI-кнопка «В хранилище» и счётчик locators у видео; bridge `videoUpload`; локали ru/en/zh, тесты video/bridge; test:contract/build/cargo check зелёные.
- 19.12: отзыв гранта: `video_store::remove_grant`, `social_video_revoke_grant` (закрывает будущие выдачи/экспорт; уже сохранённый у получателя грант не отзывается — честная граница E2E), UI-кнопка «Отозвать» и предупреждение в панели доступа; bridge `videoRevokeGrant`; локали ru/en/zh, тесты video/bridge; test:contract/build/cargo check зелёные.
- 19.12: UI публикации для всех аудиторий: `VideoPublishLibraryRequest`/`VideoPublishRequest` получили `spheres`, `selected_fps`, `channel_id` (переносятся в политику владельца); форма в `VideoSection.vue` — выбор сфер, выбранных контактов и канала подписчиков с проверкой непустой аудитории; контроллер передаёт options, app.js/bridge — поля запроса; локали ru/en/zh, тесты video/bridge; test:contract/build/cargo check зелёные.
- 19.12: удаление видео: `video_store::delete_record` (запись, локальные шифроблобы, locators), `video_inbox::remove_at`, `social_video_delete`, UI-кнопка «Удалить» (закрывает панель/плеер, обновляет списки); bridge `videoDelete`; локали ru/en/zh, тесты video/bridge; test:contract/build/cargo check зелёные.
- 19.12: устойчивая репликация блобов: `upload_video_blobs_progress` пропускает уже загруженные (по locators), сохраняет locators после каждого блоба (обрыв не начинает заново), возвращает `uploaded/total`; `VideoUploadDto.total`, UI-статус «Загружено новых: N из M»; bridge/тест video; мутация `rust-video-publish` 9/9 (повторная репликация не грузит заново); test:contract/build/cargo check зелёные.
- 19.12: фоновая репликация видео: `replicate_pending_at` обходит локальные записи с неполными locators и догружает недостающие блобы (ошибка одного не останавливает остальные); Tauri setup запускает задачу каждые 30 с; команда `social_video_replicate_pending`; тест publish_from_library проверяет подхват после удаления locators и идемпотентность; test:contract/build/cargo check зелёные.
- 19.12: UI экспорта пакета доступа: `VideoSection` кнопка «Пакет» у гранта показывает JSON пакета для передачи получателю (ссылка/пароль/файл), `video-section.js::exportPackage`, локали ru/en/zh, тест video; test:contract/build зелёные.
- 19.12: ссылка доступа ведёт на веб-страницу-мост `https://vault-msg.ru/watch.html#<id>/<secret>` (EN: `vault-msg.tech/watch.html`), страница раскрывает ссылку в `sfera://video/<id>#<secret>`; `watch.html` выложен на оба домена (живые curl 200); Rust-тест проверяет формат URL; test:contract/build зелёные.
- 19.12: смена видимости видео владельцем: `update_visibility_at` (политика с `previous_policy_hash`, переподписанный манифест, новый `video_id`, старые гранты/ссылки инвалидируются), `video_store::rotate_policy_record` (блобы остаются, locators переносятся, `received` запрещён), UI-селект видимости в списке своих видео, локали; тесты Rust (rotate/FFI), UI video; мутация `rust-video-store` 9/9; test:contract/build/cargo check зелёные.
- 19.12: пароль в смене политики: `VideoUpdateVisibilityRequest.password_required` (опционально), `VideoOwnerItemDto.password_required`; UI-чекбокс «Требовать пароль» у своего видео; тесты Rust/UI; test:contract/build/cargo check зелёные.
- 19.12: срок действия политики: `VideoUpdateVisibilityRequest.valid_for_seconds` (None — не менять, 0 — снять, иначе now+s), `VideoOwnerItemDto.expires_at`; UI-селект срока (бессрочно/1д/7д/30д) и показ даты; тесты Rust/UI; test:contract/build/cargo check зелёные.
- 19.12: сквозной E2E-тест видео на двух реальных тестовых аккаунтах (`real_test_accounts_video_link_e2e`, seeds из `VAULT_TEST_SEED_A/B`, временные каталоги): публикация → загрузка блобов → ссылочный грант → экспорт пакета → импорт получателем → inbox_play → Range-расшифровка из хранилища (ftyp); зелёный. Прод: test:contract зелёный.
- 19.12: по уточнению владельца видео хостится в приложении (не в вебе): ссылка возвращена к `sfera://video/<id>#<secret>`, `normalize_link_secret` принимает полную ссылку в импорте/воспроизведении (Rust), веб-страницы watch удалены с сайтов, ADR-013 и план уточнены; тесты/сборка зелёные.
- 19.12: состояние хранения видео в DTO (`blobs_total`, `storage_state` = device/partial/remote) и подпись в карточке (только на устройстве / частично / в хранилище + N/M блобов); тест и сборка зелёные.
- 19.12: позиция просмотра: `video_store` positions.json (0600), `social_video_position_get/set` (clamp к длительности), удаление записи чистит позицию; UI-плеер продолжает с сохранённого места (`@loadedmetadata`→seek, `@pause/@ended`→save); тесты Rust/UI; test:contract/build/cargo check зелёные.
- 19.12: каталог видео внутри приложения: `catalog_at` (свои + полученные пакеты, поиск по названию/описанию, source own/inbox, storage_state) + `social_video_catalog`; UI-поиск и список результатов с воспроизведением; локали; тесты Rust/UI; test:contract/build/cargo check зелёные.
- 19.12: удаление полученного видео из inbox (кнопка «Удалить» в списке полученных); `delete_at` считает удалением и запись, и пакет inbox; все изменения видео остаются в video-* крейтах / `social-ffi/src/video.rs` / `VideoSection`; тесты/сборка зелёные.
- 19.12: видео-специфичные настройки хранилища λ-слоем: новый крейт `video-storage` (конфиг `<keys_dir>/video/storage.json` 0600, секрет в OS keychain, сборка `BlobStore` из `storage-factory`); `video::video_store_handle` используется только видео-командами/`serve_video_range`/фоновой репликацией — общий `SferaApp` store и другие фичи не меняются; FFI `social_video_storage_get/set`; UI-блок «Хранилище видео в приложении» (device/webdav/nextcloud/selectel); тесты `video-storage` 4/4 + FFI/UI; test:contract/build/cargo check зелёные.
- 19.12: смена хранилища видео сбрасывает locators (`video_store::clear_locators`, `locators_cleared` в DTO) — фоновая репликация заново загружает блобы в новое хранилище; UI-сообщение о перезагрузке; тесты video-store/FFI/UI зелёные.
- 19.12: гейт границы видео-фичи `scripts/video-boundary-check.mjs` (в `test:contract`): 11 video-* крейтов не зависят от чужих social-фич (только video-*, storage-*, social-model/rights/keys/delivery/media), VideoSection.vue/video-section.js импортируют только Vue и свой контроллер; зелёный.
- 19.12: фильтры каталога видео: `VideoCatalogRequest.source` (own/inbox) и `visibility` (Rust-фильтрация), UI-селекты источника и видимости; тесты Rust/UI; test:contract/build/cargo check зелёные.
- 19.12: UI-отправка адресного гранта: кнопка «Отправить» у гранта (`videoSendGrant` → `social_video_send_grant` ставит конверт в outbox), статус, локали; тест video; test:contract/build/cargo check зелёные.
- 19.12: размер видео в списке владельца: `VideoOwnerItemDto.size_bytes` (сумма размеров шифрованных рендишенов), подпись размера в карточке; тест/сборка зелёные.
- 19.12: сортировка каталога видео (`newest`/`size`/по названию) в Rust, `imported_at`/`size_bytes` в элементах каталога, UI-селект сортировки; тесты Rust/UI зелёные.
- 19.12: ошибка плеера: `@error` показывает локализованное «файл недоступен в выбранном хранилище или повреждён», сбрасывается при открытии/закрытии; тест UI; contract/build/cargo check зелёные.
- 19.12: статистика хранилища видео в `VideoStorageDto` (videos_count/total_bytes/device_count/partial_count/remote_count) и подпись в UI; тест FFI/UI; contract/build/cargo check зелёные.
- 20.12: Vault SettingsPage: кнопка «Открыть страницу оплаты» (webPayHint) с prefill `?fp=` на pay.html; pay.html RU/EN читает `fp` из URL; build зелёный.
- 20.12: план Task 4.2 — плеер вынесен в `VideoPlayer.vue` + `video-player.js` (адаптер: сохранённая позиция, pause/ended save, локализованная ошибка); `VideoSection` использует компонент; тест `tests/ui/video-player.mjs` в `test:contract`; video-boundary-check обновлён; contract/build/cargo check зелёные.
- 20.12: план Phase 5.3 (начало): `social_video_issue_entitlement` — выдача гранта на видео по действующему `CreatorEntitlement` (проверка подписи/срока/получателя/владельца, адресная PQ-упаковка ключа, `GrantSubjectKind::Entitlement`), bridge/app; тест разблокировки ключа получателем и отказа просроченному праву; contract/build/cargo check зелёные.
- 20.12: Phase 5.3 UI: панель «Доступ» — поля получателя/ID права/JSON права и кнопка «Выдать по праву» (videoIssueEntitlement), статусы; локали ru/en/zh; тест UI; contract/build зелёные.
- 20.12: Phase 5.3 SKU: новый крейт `video-sku` (подписанный VideoSkuV1: цена/срок/валюта, домен `vault-video-sku:v1\0`, проверка подписи), хранение `video-store::skus.json` (0600, удаление вместе с видео), FFI `social_video_sku_set/get`, bridge/app, UI цены/срока в панели «Доступ», локали, тесты Rust/UI; contract/build зелёные. Логика — Rust-крейты/FFI, JS — только адаптер и поля ввода.
- 20.12: Phase 5.3 заказ→доступ: `social-app` распознаёт `video:<id>:<days>` (`VideoPurchase`, `parse_video_sku`, `video_purchase`), FFI `social_video_grant_for_order` сверяет SKU/срок/сумму оплаты, выдаёт адресный PQ-грант (subject=order_id) и ставит доставку в outbox; UI «Выдать по заказу»; тесты social-app/FFI/UI; contract/build/cargo check зелёные.
- 20.12: Phase 5.3 автовыдача: `social_video_grant_paid_orders(now)` — проходит оплаченные video-заказы, пропускает уже выданные (грант с subject=order_id), выдаёт и ставит доставку в outbox, считает granted/already/failed; кнопка «Выдать оплаченные заказы» в UI; тест UI; contract/build/cargo check зелёные.
- 20.12: Phase 5.3 автовыдача по таймеру: `auto_grant_video_orders` (публичный Rust-вход) вызывается в фоновой задаче Sfera каждые 30 с после репликации; команда `social_video_grant_paid_orders` использует его же; cargo check зелёный.
- 20.12: Phase 5.3 витрина: `social_video_offers` (`VideoOfferDto`: видео/название/владелец/цена/срок/ссылка `sfera://video/<id>`) из своих видео с активным SKU; UI-блок «Витрина платных видео»; локали; тесты Rust/UI; contract/build зелёные.
- 20.12: Phase 5.3 заказ по ссылке: `VideoOfferDto.offer_link` (sfera://video/<id>?offer=<owner>:<price>:<days>), `parse_offer_link` в Rust, FFI `social_video_order_from_offer` (создаёт заказ с позицией `video:<id>:<days>` на владельца), UI-поле/кнопка «Заказать», тесты Rust/UI; contract/build/cargo check зелёные.
- 20.12: Phase 5.3 заказ по ссылке сразу доставляется продавцу (deliver_order в Rust после создания заказа; ошибка доставки не отменяет заказ), статус UI обновлён; cargo check зелёный.
- 20.12: Phase 5.3 счёт по видео-заказу: `social_video_order_invoice` (принимает Requested/Accepted, проверяет владельца/SKU/срок, принимает и выставляет счёт на цену SKU), `sku_for_order_days`; UI-поле/кнопка «Выставить счёт»; тесты UI; contract/build/cargo check зелёные.
- 20.12: Phase 7.2 (начало): крейт `video-moderation` (локальный blocklist авторов/видео), `video-store/blocklist.json` 0600, `VideoInboxItem.owner_fp`, `list_filtered_at` скрывает входящие от заблокированных, FFI `social_video_block/unblock/blocked_authors`, кнопка «Заблокировать автора» в UI; тесты Rust/UI; contract/build/cargo check зелёные.
- 20.12: Phase 7.2 жалобы: `video-moderation` VideoReportV1 (причина/деталь/подпись репортёра, домен `vault-video-report:v1\0`), `video-store/reports.json` 0600, FFI `social_video_report` (только на полученное чужое видео), `social_video_report_import` (проверка подписи/владельца/видео), `social_video_reports`; UI кнопка «Пожаловаться» и блок «Жалобы на видео» с импортом; тесты Rust/UI; contract/build/cargo check зелёные.
- 20.12: Phase 7.2 действия модерации: `social_video_report_moderate(sig, dismiss|delete)` — проверяет владельца, при delete удаляет своё видео (запись/блобы/locators/позиция), убирает жалобу; UI кнопки «Отклонить»/«Удалить видео»; тесты UI; contract/build/cargo check зелёные.
- 20.12: Phase 7.2 доставка жалобы: `social_video_report` при связанном владельце шлёт подписанную жалобу шифрованным конвертом в outbox; `receive_envelope_at` распознаёт `VideoReportV1`, проверяет подпись/владельца и кладёт в `reports.json` (inserted/duplicate); иначе остаётся JSON для ручного импорта. contract/build/cargo check зелёные.
- 20.12: Phase 7.2 UI: счётчик жалоб у заголовка видео, список заблокированных авторов с разблокировкой; юридическая модель (только техническая возможность, без централизованной модерации/данных) закреплена в ADR-013, terms.html п. 5.1 и privacy.html п. 5 (RU/EN); contract/build/cargo check зелёные.
- 20.12: Phase 7.2 ручной путь жалобы: после подписания UI показывает JSON жалобы для передачи владельцу (если нет связанного контакта); тест UI; contract/build зелёные.
- 20.12: исправлено: при смене видимости (`update_visibility_at`, новый video_id) SKU переносится на новый id (переподпись, старый удаляется) — платное видео не теряет цену; исправлен разбор offer-ссылки при owner fp с двоеточиями; тест Rust; contract/build зелёные.
- 20.12: Phase 5.3 оплата: UI-поля заказа/ключа провайдера/JSON квитанции и кнопка «Прикрепить квитанцию» → существующий Rust `social_order_attach_receipt`; после принятой квитанции заказ становится Paid и авто-выдача выдаёт грант; тест UI; contract/build зелёные.
- 20.12: Phase 5.3 отзыв доступа по заказу: `video-store::revoke_subject` убирает entitlement-гранты с subject=order_id (только свои записи), FFI `social_video_revoke_order`, UI поле/кнопка «Отозвать доступ по заказу»; возвращённый заказ не признаётся purchase и повторно не выдаётся; тест UI; contract/build зелёные.
- 20.12: исправлено: поле «Купить по ссылке» вынесено из блока витрины и показывается покупателю всегда (даже если у него нет своих офферов); локали ru/en/zh; contract/build зелёные.
- 20.12: Phase 5.3 бесшовный видео-заказ: фоновая задача сама принимает/выставляет счёт по SKU для Requested/Accepted video-заказов (`invoiced` в отчёте) и выдаёт грант по оплаченным; ручные кнопки остаются; UI-статус 4 счётчика; тесты UI; contract/build/cargo check зелёные.
- 20.12: Phase 7.2 UI жалобы: выбор причины (spam/abuse/copyright/minor/other) и поле деталей передаются в Rust-жалобу; локали ru/en/zh; тест UI; contract/build зелёные.
- 20.12: Phase 5.3 список видео-заказов: FFI `social_video_orders` (order_id/video_id/days/status/amount/role buyer|seller/ts из истории заказов Rust), UI-блок «Видео-заказы», локали, тест UI; contract/build/cargo check зелёные.
- 20.12: Phase 5.3 идемпотентность: повторный claim гранта по тому же праву/заказу возвращает существующий грант (`grant_by_subject`, `delivery=already`), дубль не создаётся — «один платёж/право — одна выдача»; тест Rust; cargo check зелёный.
- 20.12: Phase 5.3 срок доступа: `video-issue::issue_addressed_with_expiry`/`issue_entitlement_with_expiry`; грант по подписке получает срок `period_end` права, по заказу — `now + days*86400` (0 — навсегда), берётся минимум с ограничением политики; истёкший грант не открывает ключ; тест Rust; cargo check зелёный.
- 20.12: Phase 6.3 (начало): крейт `video-replica` (подписанное разрешение владельца VideoReplicaV1: список реплик/`sfera-storage`, домен `vault-video-replica:v1\0`), хранение `video-store/replicas.json` 0600 (удаление вместе с видео), FFI `social_video_replica_set/get` (только владелец), UI поле «Реплики» в панели «Доступ»; тесты Rust/UI; contract/build/cargo check зелёные.
- 20.12: fix Phase 5.3: доставка entitlement-гранта по заказу ищет связанный контакт по buyer fp (`prepare_grant_delivery_to`), а не по subject=order_id — иначе авто-выдача не отправляла пакет получателю; cargo check зелёный.
- 20.12: fix повторной отправки entitlement-гранта: `video-store/grant_recipients.json` (0600) хранит fp получателя по grant_id; `prepare_grant_delivery` для entitlement-гранта берёт fp оттуда, если subject — id права/заказа; ручная «Отправить» работает и после перезапуска; тест Rust/cargo check зелёные.
- 20.12: Phase 6.3 реплики: при `social_video_replica_set` подписанное разрешение уходит связанным контактам шифрованным конвертом; `receive_envelope_at` проверяет подпись и сохраняет `replicas.json` на устройстве-реплике (kind video_replica); cargo check зелёный.
- 20.12: Phase 8 docs: `docs/design/video-protocol.md` — крейты/границы, форматы и домены подписи, права, платный доступ, модерация/юр. модель, реплики, хранение, проверки.
- 20.12: Phase 5.3 возврат: фоновая обработка заказов сама отзывает гранты по возвращённому видео-заказу (`refunded_kopecks>0` → `revoke_subject`), счётчик `revoked` в отчёте UI; тест UI; contract/build/cargo check зелёные.
- 20.12: Phase 7.3 (локальная статистика без ПДн): в карточке видео владельца — активные/всего гранты (`active_grants`, с учётом expires_at); FFI/DTO/UI; contract/build/cargo check зелёные.
- 20.12: Phase 6.3 реплики: `ReplicaOfferV1` (подписанное разрешение + манифест/политика + locators, без ключа), сохранение в `video-store/replica_offers.json`, владелец шлёт оффер конвертом, реплика `social_video_replica_fetch` async тянет только шифроблобы из locators в `video/blobs` (save_blob/locators), UI кнопка «Скачать шифроблобы реплики»; тест UI; contract/build/cargo check зелёные.
- 20.12: fix/реплики: `social_video_replica_set` реально шлёт конвертом `ReplicaOfferV1` (manifest/policy/locators + permission) разрешённым контактам, а отозванным — неактивное разрешение; inbox проверяет оффер/разрешение, при неактивном удаляет реплику/оффер; contract/build/cargo check зелёные.
- 20.12: реплики: при отзыве разрешения реплика удаляет скачанные шифроблобы оффера (`remove_blob`), locators, реплику и оффер (`manifest_blob_ids_for`); cargo check зелёный.
- 20.12: безопасность реплик: inbox принимает оффер/разрешение реплики только если этот отпечаток устройства указан в `allowed` (или `sfera-storage`); иначе отказ; cargo check зелёный.
- 20.12: Phase 6.3 UI реплик: FFI `social_video_replica_offers` (название/владелец/разрешённые/locators), список «Офферы реплик на этом устройстве» с кнопкой «Скачать шифроблобы» у каждого; локали; тест UI; contract/build/cargo check зелёные.
- 20.12: безопасность реплик: перед сохранением скачанного шифроблоба проверяется SHA-256 == blob_id (`verify_blob_bytes`), подмена/битый ответ отвергается; cargo check зелёный.
- 20.12: fix фоновой обработки: auto_grant_video_orders обрабатывает только заказы, где это устройство — продавец; покупательские заказы не попадают в failed каждые 30 с; cargo check зелёный.
- 20.12: Phase 8 docs: feature-service-map §6 (фактическое состояние видеодомена), video-protocol §10 (реплики: оффер/приём/SHA-256/отзыв); update-compat-gate Vault/Sfera зелёные.
- 20.12: в форме публикации видео — уведомление «Вы отвечаете за законность и права; сервис не модерирует контент и не имеет доступа к ключам» (ru/en/zh), в соответствии с terms п.5.1/privacy п.5; contract/build зелёные.
- 20.12: гигиена данных: при удалении/отзыве гранта удаляются и локальные записи `grant_recipients.json` для его grant_id; cargo check зелёный.
- 20.12: удаление видео подчищает и его оффер реплики и жалобы (`remove_replica_offer`, `remove_reports_for`) — не остаётся локального мусора; cargo check зелёный.
- 20.12: удаление видео удаляет и записи `grant_recipients.json` для всех его грантов; cargo check зелёный.
- 20.12: UI видео обновляет списки (видео/входящие/витрина/заказы/жалобы/реплики) раз в 30 с, таймер очищается при размонтировании; contract/build зелёные.
- 20.12: удаление видео владельцем рассылает неактивное разрешение репликам (отзыв) до удаления локальной записи; cargo check зелёный.
- 20.12: Phase 7.3 локальная сводка владельца: агрегаты видео/входящих/офферов/заказов/доступов/жалоб (без ПДн и сервера) в UI; тест UI; contract/build зелёные.
- 20.12: Phase 7.2 blocklist видео: FFI `social_video_block/unblock/blocked_videos`, `inbox_at` скрывает скрытые видео, UI кнопка «Скрыть видео» и список скрытых с «Показать»; тесты UI; contract/build/cargo check зелёные.
- 20.12: Phase 5.3 убрать цену: FFI `social_video_sku_clear` (только владелец, удаляет SKU/витрину), UI кнопка «Убрать цену»; тест UI; contract/build/cargo check зелёные.
- 21.12: video-protocol §9 — локальная статистика/обслуживание (active_grants, сводка, авто-обновление, очистка удаления, SKU clear, blocklist видео); полный `cargo test -p social-ffi` 82/82 (2 ignored).
- 21.12: план дополнен Task 5.3a (E2E тест), 5.3b (веб-касса video), 6.5 (refresh реплик), 8.1 (Sfera 0.2.0), 7.4 (бэкап метаданных); тест доставки entitlement-гранта получателю по buyer fp добавлен.
- 21.12: Phase 6.5 refresh оффера реплик: `send_replica_offer` (общий helper), `social_video_replica_refresh`, авто-отправка обновлённого оффера после `social_video_upload`, UI кнопка «Обновить оффер реплики»; тест UI; contract/build/cargo check зелёные.
- 21.12: Task 7.4 бэкап метаданных: `video-store` BackupV1 (SKU + разрешения реплик + blocklist, без ключей/грантов/блобов), FFI `social_video_backup_export/import`, UI экспорт/импорт; тест UI; contract/build/cargo check зелёные.
- 21.12: тест `metadata_backup_roundtrip_keeps_skus_replicas_and_blocklist` (экспорт без ключей → импорт в новый каталог восстанавливает SKU/реплику/blocklist); Sfera версия 0.2.0 и сборка APK запущены (Phase 8.1).
- 21.12: Phase 8.1 Sfera 0.2.0 APK собран: com.vault.sfera versionCode=2000, подпись CN=Sfera, гейт фронтенда 43 файла/1 086 888 Б, артефакт ~/vault-releases/sfera-0.2.0/sfera-0.2.0.apk + SHA256; эмулятор не подключён.
- 21.12: Phase 8.1: store/ru/listing.md обновлён под 0.2.0 (видео, права, платное видео, реплики, локальные жалобы/блокировки; юр. модель без централизованной модерации).
- 21.12: кросс-приложение: в Vault настройки Sfera добавлена кнопка «Установить Sfera» → https://vault-msg.ru/install-sfera.html; в Sfera профиле — ссылка «Установить Vault»; создана страница install-sfera.html (RU/EN, RuStore + APK 0.2.0) и выложена (200); добавлен план Task 7.5 и 8.2 + docs/design/FDROID-PUBLISHING.md (F-Droid политика, блокеры: Firebase/Google Services в Vault, лицензия Proprietary в Sfera).
- 21.12: FDROID-PUBLISHING уточнён: F-Droid — дополнительный канал (не замена RuStore/NashStore/сайту), сборка из исходников и своя подпись; Sfera — сменить лицензию на FLOSS, Vault — foss flavor без Firebase; проверить Rust/cargo на сборочном сервере.
- 21.12: исследование F-Droid (Inclusion Policy, Anti-Features, Reproducible Builds): решение — дополнительный канал, Sfera первой, Vault foss flavor позже; предпочтительные бесшовные обновления через reproducible upstream-signed APK (F-Droid поддерживает Binaries/AllowedAPKSigningKeys); иначе F-Droid-подпись = переустановка при смене канала; записано в docs/design/FDROID-PUBLISHING.md и Task 8.2.
- 21.12: F-Droid подготовка Sfera: лицензия рабочего пространства и src-tauri Cargo → AGPL-3.0-or-later; добавлены fastlane-метаданные ru-RU/en-US (title/short/full/changelog 2000); docs обновлены.
- 21.12: F-Droid проверка: Sfera 0.2.0 APK без firebase/gms/play-services/mlkit; точка отката pre-fdroid-2026-12-21/backup ветка/bundle + заметка ROLLBACK-PRE-FDROID.
- 21.12: Sfera foss-check (лицензия FLOSS, нет Firebase/GMS/MLKit в Android-конфиге/исходниках, fastlane есть) + npm script; contract/build зелёные.
- 21.12: черновик fdroiddata-рецепта Sfera (sfera/fdroid/com.vault.sfera.yml + README): gradle assembleUniversalRelease, prebuild npm ci+build, TODO проверка Rust/NDK/воспроизводимости на сборочном сервере.
- 21.12: решение по выбору пользователя: основная сборка (FCM + переключатель ntfy/без Google), F-Droid FOSS flavor только ntfy/UnifiedPush; package/подпись/пути данных общие; F-Droid — дополнительный канал, не замена FCM.
- 21.12: глубокое исследование F-Droid: buildserver не содержит Rust/Node в базовом образе (риск Tauri-рецепта), Reproducible Builds поддерживает upstream-signed APK/AllowedAPKSigningKeys; матрица FCM/ntfy/UnifiedPush; FCM остаётся в коммерческих сборках, FOSS flavor — только ntfy/UnifiedPush.
- 21.12: проверка рецепта Sfera: gradle assembleUniversalRelease не работает для Tauri (нужен активный tauri android build); черновик fdroiddata переведён на build: npx tauri android build --apk --target aarch64, subdir sfera.
- 21.12: локально проверена команда рецепта Sfera `npx tauri android build --apk --target aarch64` — EXIT=0, unsigned APK 36 МБ; buildserver-проверка остаётся.
- 21.12: Sfera recipe build дважды подряд → одинаковый SHA-256 unsigned APK f81bc40a… (сигнал воспроизводимости; проверить clean/buildserver).
- 21.12: опыт FOSS-сборки Vault: env-режим компилируется, но Tauri CLI генерирует barcode-scanner → MLKit/Play Services; нужен FOSS feature без плагина/замена сканера; правки откачены.
- 21.12: реализована FOSS-сборка Vault: barcode-scanner вынесен из default features, VAULT_FOSS=1 (без google-services/firebase, stub src/foss), scripts/build-vault-foss.sh со снятием barcode-capability; FOSS APK 25 МБ без firebase/gms/play-services/mlkit, обычная сборка с FCM/barcode проверена; update-compat-gate допускает опциональную подпись.
- 21.12: черновик fdroiddata-рецепта Vault (vault-desktop/fdroid/com.vault.vault.yml, build-vault-foss.sh, unsigned без VAULT_KEYSTORE) + README; сборка без ключа проверена (unsigned 25 МБ, без firebase/gms/mlkit).
- 21.12: FOSS-APK gate Vault (scripts/check-foss-apk.py, вызывается из build-vault-foss.sh): запрет firebase/play-services/gms/mlkit + маркер заглушки; FOSS APK проходит.
- 21.12: Vault fastlane metadata ru-RU/en-US (title/short/full/changelog 1320), рецепт fdroiddata обновлён на d4e622ae.
- 21.12: две FOSS-сборки Vault без ключа → одинаковый SHA256 37c99c10… (сигнал воспроизводимости).
- 21.12: уточнение FOSS QR: нативный MLKit отключён, но QRCodePanel.vue уже имеет FOSS-фолбэк capture=environment + jsQR (снимок/фото QR); доки/метаданные исправлены.
- 21.12: Vault npm run foss-check (исходная проверка FOSS-режима: Cargo default, gradle VAULT_FOSS, src/foss stub, скрипты).
- 21.12: Docker buildserver F-Droid проверен: Rust/Node отсутствуют, apt trixie даёт rustc/cargo 1.85.1, node 20.19.2, npm 9.2.0; Android SDK/NDK/Gradle есть.
- 21.12: в FDROID-PUBLISHING добавлены SHA-256 release-сертификатов Vault/Sfera для AllowedAPKSigningKeys; рецепты указывают commit f6387547.
- 21.12: fastlane-скриншоты ru-RU добавлены для Sfera (store/ru/screens) и Vault (релиз 0.1.320).
- 21.12: в fdroiddata-рецепты Sfera/Vault добавлен sudo apt-get install rustc cargo nodejs npm (Debian trixie).
- 21.12: критично: Debian rustc в buildserver без aarch64-linux-android std; нужен rustup target add + проброс PATH/CARGO_HOME/RUSTUP_HOME.
- 21.12: Docker-проверка: rustup apt + rustup default stable (1.100.1) + rustup target add aarch64-linux-android работают; рецепты Sfera/Vault переведены на rustup/node/npm, build с PATH=$HOME/.cargo/bin.
- 21.12: buildserver без make/gcc/clang/pkg-config/perl/cmake; в sudo рецептов добавлены build-essential pkg-config perl cmake libssl-dev.
- 21.12: портативность Vault-смоуков (import.meta.dirname/URL вместо /home/maksim), formatTimeLabel hour12:false (LANG=C), build-vault-foss.sh относительный android-env; Docker Sfera npm ci+build EXIT=0; локальный npm run build EXIT=0.
- 21.12: Docker bsenv: только ANDROID_HOME=/opt/android-sdk и LC_ALL=C.UTF-8; ndk/build-tools/platforms пусты, NDK_HOME не задан — проверить NDK на настоящем buildserver.
- 21.12: sfera/scripts/build-fdroid.sh + автоопределение NDK в build-vault-foss.sh; Sfera recipe build использует build-fdroid.sh.
- 21.12: LC_ALL=C.UTF-8 npm run build Vault/Sfera — EXIT=0 (сборка независима от локали buildserver).
- 21.12: Sfera/Sfera-LC_ALL Docker prebuild EXIT=0; docs уточнены.

- 23.12: Phase 6.1 видео — релейный кеш шифрованных сегментов: новый модуль `vault-relay/src/video_chunks.rs` (тикеты TTL 120 с: put одноразовый, get многоразовый; `blob_id` = SHA-256 зашифрованного файла, проверка хеша на загрузке; квота 1 ГиБ, лимит сегмента 32 МиБ, атомарная запись 0600; Range-выдача 200/206/416; в кеше только шифротекст, ключа на сервере нет) и роуты `POST /relay/video/ticket`, `PUT|GET /relay/video/chunk/:blob_id` с короткоживущим тикетом вместо токена на медиа-запросе (read-токен нужен только для выписки тикета, канальные токены отклоняются; фича выключена без `VAULT_RELAY_VIDEO_CACHE`, иначе 503). Тесты: `video_chunks` 8/8 + 2 HTTP-теста релея (без тикета 403, чужой blob 403, Range 206/Content-Range, неверный хеш 400, 503 без кеша); `cargo test` релея 165 lib + 131 bin зелёные. Следующее — клиентский locator «relay» в Sfera и включение кеша на сервере.
- 23.12: Phase 7.3 (часть) видео — локальный счётчик просмотров: `video-store` пишет `views.json` (0600, `video_id → число`), `record_view/views_for/set_views/remove_views`; `social_video_play`/`inbox_play` увеличивают счётчик при открытии плеера (ошибка счётчика не мешает показу), `VideoOwnerItemDto.views` и строка «просмотров: N» в `VideoSection.vue` (ru/en/zh); смена политики переносит счётчик на новый `video_id`, удаление видео чистит. Тесты: video-store 13/13 (+тест счётчика/переноса/удаления), social-ffi video 24/24, мутации `rust-video-store` 12/12 (3 новые: счётчик не растёт / просмотры теряются при смене политики / удаление не чистит), `npm run test:contract` и `npm run build` Sfera зелёные. Остаток 7.3: досмотры и источники трафика.
- 23.12: Phase 7.3 (досмотры) видео + дефект моста: `views.json` расширен до `video_id → {views, completions}` (старый формат-число читается как `views`, `de_views`); `video-store::{completions_for,record_completion,set_completions}`; смена политики переносит оба счётчика, удаление чистит; FFI `social_video_view_complete` (запись должна существовать; ошибка → input), `VideoOwnerItemDto.completions`; UI `video-player.js::onEnded` (ended → savePosition + videoViewComplete), строка «просмотров · досмотров» в `VideoSection.vue`, локали ru/en/zh. Найден и исправлен дефект: в `src/ui/bridge.js` не было `videoPositionGet/videoPositionSet` (и новых видео-команд) — `app.js` их вызывал, ошибка глоталась `catch`, позиция просмотра в UI не сохранялась/не восстанавливалась; добавлены `videoPositionGet/videoPositionSet/videoViewComplete` в COMMANDS и методы моста, покрыты тестом `tests/ui/bridge.mjs`. Тесты: video-store 14/14 (+legacy-формат), social-ffi video 24/24, `npm run test:contract` и `npm run build` Sfera зелёные; мутации `rust-video-store` 14/14 (добавлены «досмотры не растут» и «досмотры теряются при смене политики»).
