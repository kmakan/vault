pub mod contacts;
pub mod telegram_export;
pub mod translate;
pub mod body_absence;
pub mod backoff;
pub mod edit;
pub mod call_record;
pub mod call_state;
pub mod call_media;
pub mod channels;
pub mod duress;
pub mod envelope;
pub mod semver;
pub mod signals;
pub mod timings;
pub mod applet_catalog;
pub mod applet_permissions;
pub mod applet_receipts;
pub mod ephemeral;
pub mod miniapp;
pub mod bot_ui;
pub mod bot_commands;
pub mod bot_catalog;
pub mod bot_files;
pub mod filter;
pub mod folders;
pub mod groups;
pub mod group_rules;
// Форма адреса и предикаты владения живут в `vault-core`: тот же вопрос
// задаёт хранилище ключей, а `vault-core` не может зависеть от этого крейта
// (был бы цикл). Реэкспорт оставляет путь `vault::identity` прежним.
pub use vault_core::identity;
pub mod invite;
pub mod imap_dialect;
pub mod login_failure;
pub mod key_escrow;
pub mod kitty;
pub mod attachments;
pub mod audio_wav;
pub mod incoming;
pub mod mail_codec;
pub mod mail_headers;
pub mod mailbox_names;
pub mod media;
pub mod protocol;
pub mod presence;
pub mod messages;
pub mod reactions;
pub mod read_receipts;
/// M2.3: Call signal model (parity JS features/calls.js parseCallSignal).
pub mod call;
pub mod relay;
pub mod search;
pub mod status;
pub mod thread;

pub use contacts::ContactBook;
pub use edit::EditManager;
pub use filter::VaultFilter;
pub use folders::FolderStore;
pub use groups::GroupManager;
pub use invite::InviteManager;
pub use media::{MediaInfo, ThumbnailManager, ThumbnailSize};
pub use reactions::{Reaction, ReactionStore};
// Re-exports — публичный API vault-client (потребитель: vault-desktop).
// Бинарник `vault` компилирует этот модуль заново (main.rs: `mod vault;`) и
// часть ре-экспортов не использует → точечно глушим unused_imports, не трогая API.
#[allow(unused_imports)]
pub use attachments::{AttachmentMeta, AttachmentStore, EncryptedEnvelope, EncryptedEnvelopeData, download_file};
#[allow(unused_imports)]
pub use messages::{VaultMessage, MessageStore};
#[allow(unused_imports)]
pub use incoming::{ClassifyKind, ClassifyResult, classify};
/// M2.3: Call signal core (parity JS parseCallSignal + CallSignal).
#[allow(unused_imports)]
pub use call::{build_call_signal, CallSignal, parse_call_signal};
pub use read_receipts::ReadReceiptStore;
pub use search::{IndexEntry, MessageIndex};
