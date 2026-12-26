# Sfera — user guide

**Status:** published on the English site after acceptance of build 0.1.1.
**Product version:** 0.1.1 (desktop, Android).
**Date:** 11.12.2026.

## 1. What Sfera is

Sfera is a distributed social network that has no server holding your feed. Your key,
your posts and your files live on your device; they travel to other people over ordinary
email. There is no user database on our side — not because we refuse to keep one, but
because the architecture has nowhere to put it.

Sfera is the second half of the Vault project: the same key, the same contacts, the same
developer. It does not replace Vault chats — it is the public and semi-public layer:
posts, circles, channels.

## 2. Installing and first launch

1. Install the app — Android builds are published in RuStore, Linux builds are on the
   project site.
2. On first launch Sfera generates a device key. It happens locally; nothing is uploaded.
3. Write down the **fingerprint** — a short line of hex groups. It is how other people
   check that they talk to you and not to an impostor.
4. Export and keep a **backup of the key**. There is no “restore by email”: the key exists
   only on your device.

## 3. Where Sfera keeps data

Everything is stored in the app data directory on the device: the key, contacts, posts,
files, settings. Nothing is synchronised to a server. Installing the app on a second
device gives you a second identity unless you import the key backup.

If the device is lost and there is no key backup, the identity in Sfera is lost as well.
Public posts that others already received stay with them — that is how any network works.

## 4. Mail setup

Sfera uses a mailbox as transport: it sends and receives letters with encrypted bodies.

1. Open **Profile → Mail** and enter the IMAP and SMTP settings of your provider.
2. Use an **app password** if the provider supports them — a dedicated one for Sfera.
3. A separate mailbox is recommended: it keeps the social feed apart from your main mail.
4. Save and wait for the check: Sfera verifies that it can connect and read the inbox.

The provider sees the fact of a letter, the addresses and the time. It does not see the
body of private posts: those are encrypted on your device for the chosen audience.

## 5. Interface

Seven tabs: **Feed**, **Contacts**, **Channels**, **Orders**, **Create**, **Storage**,
**Profile**. The tabs switch with a click or with Ctrl+1…7 on desktop.

- **Feed** — posts from your contacts and yourself, with comments and reactions.
- **Contacts** — accepted contacts, invitations, spheres.
- **Channels** — public pages you created or subscribed to.
- **Orders** — orders and receipts for paid channels.
- **Create** — compose a post or a channel update.
- **Storage** — files attached to posts, with previews.
- **Profile** — name, bio, links, avatar, mail settings.

## 6. Contacts and spheres

A contact is a person whose key you have verified. Sfera shows a fingerprint, never a
“nickname” that anyone can claim.

### Accepting an invitation

1. Get an invitation code from the person — as text or as a QR code.
2. Open **Contacts → Invitation**, paste the code and press **Accept invitation**.
3. Sfera checks the signature and adds the contact.

### Inviting someone

1. Open **Contacts → Invitation** and press **Create invite code**.
2. Sfera shows a 64-character code and your fingerprint.
3. Pass the code on by any channel: messenger, mail, voice.

The code is not a password and not “access to you”: it only says that contact requests
under this code are welcome. Requests are signed by the sender and bound to the issued
code, so nobody can claim another person’s name or reuse a stranger’s invitation. A code
can be revoked; already accepted contacts stay.

### Spheres

A sphere is a circle of recipients: family, work, a project. Private posts are encrypted
for the chosen sphere, so only its members can read them. A post without a sphere cannot
be published — the audience is a required choice, not an afterthought.

## 7. Posts, feed and discussions

1. Open **Create**, write the text.
2. Attach a file if needed — it is encrypted before it touches the disk.
3. Choose a sphere.
4. Press **Publish**.

A draft survives tab switches and restarts; it is cleared after publishing.

The feed shows your posts and your contacts’ posts. Each post supports comments and
reactions. Every post header has two actions:

- **Report** — sends a complaint to the operator together with the post text. This is the
  only case when content leaves your device without encryption.
- **Block** — hides all posts of the author from your feed and ignores their contact
  requests. The block is stored on the device and **survives a restart**. You can lift it
  in **Contacts**, where a blocked person shows the state “blocked”.

## 8. Profile and storage

The profile carries a display name, a short bio, links and an avatar. The avatar is
stored locally and published with your posts; it is not uploaded to a server.

**Storage** lists the files attached to your posts. Files are stored encrypted; previews
are decrypted on the device. **Choose file** opens the system picker — the interface text
is localised, no English system strings leak into a Russian UI.

## 9. Public channels

A public channel is a page anyone can read, without installing the app. It is signed by
its author, so a reader can verify that the page was not altered on the way.

1. Open **Channels** and create a channel.
2. Publish posts into it — they are signed and published as a static page.
3. Share the link: the site renders the channel at `/sfera/channels/<id>`.

A public post is public: it is not end-to-end encrypted and anyone with the link can read
it. Do not publish private content there.

## 9.1. Video: publishing, access rights and paid access

In the **Video** section of the profile, videos are encrypted on your device and stay
yours: the owner decides who may watch. The server (relay or cloud storage) sees only
encrypted segments in the VAULTBLOB1 format and their size.

What you can do:

- upload a video (MP4) and publish it to the chosen audience;
- access rights: public, link, password, contacts, spheres, selected people, channel
  subscribers or owner only;
- expiry and revocation: an expired or revoked grant stops working;
- paid access: the owner sets a price and a period (SKU). The buyer opens the offer
  link and places an order; after a confirmed payment access is granted automatically
  (a repeated pass over the same payment does not grant twice), a refund revokes access;
- storage: device, your own API storage (S3/WebDAV) or Sfera Storage — a cloud copy
  available even when your device is off (part of Pro);
- replicas: allow another device or contact to keep encrypted blocks only;
- owner analytics: views and completions without personal data.

Playback: built-in player (HLS or progressive MP4) with seeking.

## 10. Paid channels and monetisation (plans)

Paid channels and subscriptions are on the roadmap, not in the current build. When they
arrive, payments will go through the project site, not through app stores: the store
version of the app stays free, and purchases are made on the site with a receipt.

Nothing in this section is a promise of a date. The card in the store and this guide
describe only what the current build can do.

## 11. Privacy and security

- Private posts are encrypted on the device for the chosen audience; neither the mail
  provider nor the project can read them.
- Public posts are signed but not encrypted — by design.
- The mail provider sees metadata: addresses, time, size.
- The device key never leaves the device; a backup of it is your responsibility.
- Blocking and reporting work without any server: the block is local, the report is a
  letter to the operator.


## 11.1. New features (December 2026)

- **24-hour stories** — short caption (up to 300 chars) with media, signed by the author's key, expires after 24 hours (expired stories are never shown or served). Post from the profile; the feed shows live stories.
- **Voice rooms** — announced by a signed room record; up to 4 peers in free P2P mode, larger rooms use the paid SFU relay (the server forwards encrypted frames and never decodes them). Host issues the room key (32 bytes, signed, 6 h TTL) and a join ticket (5 min). Profile has the "Voice room" block and "Join a room" form.
- **Sticker packs** — signed sticker sets with a price in kopecks (0 = free); paid access is granted by a signed entitlement after payment; the catalog shows "✓ owned".
- **Favourites** — local post bookmarks (☆/★ in the feed), stored on the device, survive restarts, no server.
- **Invite links** — `https://vault-msg.tech/i/<code>` opens the "You are invited to Vault" page with an app-open button.
- **Offline translation** (foundation) — script-based language detection and local glossary translation on the device; text never leaves it.

## 12. Current limitations

- No global search for people: contacts come only by invitation.
- No recovery of a lost key.
- Delivery depends on your mailbox: if mail does not flow, the feed does not either.
- Independent devices are independent identities unless you move the key.
- The Android build is published in RuStore; other stores are planned.

## 13. Troubleshooting

**Mail check fails.** Verify the host, port and encryption: IMAP 993 with TLS, SMTP 465
with TLS or 587 with STARTTLS. If the provider requires an app password, a normal account
password will not work.

**Posts do not arrive.** Check that the mailbox receives letters at all (send one to
yourself from another account). Sfera does not invent a delivery channel: it uses the
mailbox you configured.

**A contact cannot be added.** The invitation may be revoked, expired or issued by
another person. The error message names the reason; Sfera never adds a contact “just in
case”.

**The author is not visible in the feed.** That author may be blocked — check
**Contacts**, the state is shown next to the name.

**The app asks for a key after a reinstall.** A reinstall wipes the app data. Import the
key backup; without it a new identity is created.

## 14. Glossary

- **Fingerprint** — a short line of hex groups derived from a public key; it identifies a
  person.
- **Device key** — the private key generated on your device; it is your identity in Sfera.
- **Sphere** — a circle of recipients a post is addressed to.
- **Invitation** — a code issued by you that allows contact requests; it can be revoked.
- **Public channel** — a signed page readable by anyone with the link.
- **Relay** — the optional paid service that speeds up delivery of large media; it does
  not read content.
