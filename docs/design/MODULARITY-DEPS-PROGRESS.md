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

- **`pinsDeps`** — состояние `pinnedMsgId/pinnedPreview` в `App.data`; для снятия:
  перенести в `uiStore`, вынести правила в root-модуль (`message-pin`:
  `readPinned` из `message-store`, `db`, `api`, `crypto`, `PinWire`,
  `chatStore.state.currentGroup`, `groupsStore.state.groupKeys`,
  `groupAccessStore.state.access`), `scrollPinnedToView` — через DOM
  `.messages` как в `chat-scroll.js`; обновить `groups-smoke` (сейчас моки
  `readPinned/setPinned/applyPinFromWire` в deps и `state.pinned`) и `groups-mut`.
  Из `App.loadGroupMessages` уйдут 3 inline-ключа.
- **`duressDeps`** — состояние замка разворачивается спредом `...duressState()`
  в `data()` (контракт `check-template.cjs` E1-spread): нужен singleton-owner
  `duress-runtime` + правка контракта гейта; `logout/displayName/nextTick`
  остаются эффектами App.
- **`settingsUiDeps`** — поля настроек (`mailProvider`, `imapServer/Port`,
  `smtpServer/Port`, `appIconId`, `expCalls`, `expVideo`) в `App.data`:
  перенести в владельца настроек (по образцу `groups-store`).
- **`groupMembersDeps`**, `channelsDeps`, `authFlowDeps`, `emailsDeps` и др. —
  фабрики, где ещё смешаны состояние компонента и эффекты соседних доменов;
  снимать по одной с обновлением смоука/мутаций и зелёным `npm run build`.
