# Bitwarden for Headlamp

Search your Bitwarden vault from Headlamp, and copy or paste passwords, usernames,
TOTP codes and URLs, and keep a live authenticator of your one-time codes. Uses the official [Bitwarden CLI](https://bitwarden.com/help/cli/) (`bw`).

## Setup

1. Install and log in to the CLI once, in Terminal:
   ```bash
   brew install bitwarden-cli
   bw login
   ```
2. Load the extension: add this folder to `extension_dev_paths` in
   `~/Library/Application Support/dev.headlamp.launcher/config.json`, or install it:
   ```bash
   headlamp ext install extensions/bitwarden
   ```
   The extension needs Node 22.18+ on your login-shell PATH.
3. Open Headlamp, type **Search Vault**, enter your master password.

## Commands and keys

| Command | |
| --- | --- |
| Search Vault | Live list of items (favorites first). Unlock form when locked (or, with your own session, how to get a new key). |
| Lock Vault | `bw lock` and forget the session key. With your own session it only forgets its copy and never runs `bw lock`. |
| Authenticator | Every login with an authenticator key, with its current code and seconds left, updated live. |
| Sync Vault | `bw sync` and refresh the list. |

| Key (in the list) | Action |
| --- | --- |
| Enter | Copy password (concealed, cleared after 30 s) |
| ⌘↵ | Paste password into the frontmost app (needs Accessibility permission) |
| ⌘⇧C | Copy username |
| ⌘T | Copy TOTP code (concealed, cleared) |
| ⌘O / ⌘L | Open / copy URL |
| ⌘⇧N | Copy secure note (concealed, cleared) |
| ⌘R / ⌘⇧L | Sync / lock vault |
| ⌘K | All actions |

| Key (in Authenticator) | Action |
| --- | --- |
| Enter | Copy the current code (concealed, cleared after 30 s) |
| ⌘↵ | Paste the code into the frontmost app |
| ⌘N | Copy the next code (when the current one is about to expire) |
| ⌘⇧C | Copy username |
| ⌘R / ⌘⇧L | Sync / lock vault |

The Authenticator understands every key format Bitwarden stores: a plain base32 key,
`otpauth://totp/…` URIs (SHA-1/256/512, any digits and period) and `steam://` keys
(Steam Guard codes). Keys it can't read are listed as *Unsupported*. All shortcuts can be
changed in Settings → Shortcuts.

## Preferences (Settings → Extensions → Bitwarden)

- **Bitwarden CLI path**: default `bw` (looked up on your login-shell PATH).
- **Vault session**: who owns the `BW_SESSION` key.
  - *Headlamp unlocks with my master password* (default): the unlock form, plus
    "Remember unlock in Keychain" below.
  - *Use the session key I enter below*: paste a key from `bw unlock --raw | pbcopy` into
    **Session key**. Headlamp never asks for your master password and never locks the
    vault; when the key stops working, Search Vault explains how to get a new one.
  - *Use BW_SESSION from my login shell*: reads `BW_SESSION` from Headlamp's environment,
    else from `$SHELL -l -i` (so it must be exported by your shell startup files or
    `launchctl setenv BW_SESSION …`). Same rules as above.
- **Session key (BW_SESSION)**: stored in the macOS Keychain; the Settings window only
  shows whether one is saved.
- **Clear copied secrets after (seconds)**: default 30; 0 keeps them. Clearing only
  happens if the clipboard still holds the copied secret.
- **Remember unlock in Keychain**: off by default. Off means the session key lives
  only in the extension's memory, which Headlamp stops after 15 minutes idle (so
  the vault effectively locks). On stores the key in the macOS Keychain.

## Security notes

- The master password goes to `bw unlock --passwordenv` through an environment
  variable, never as a command-line argument (the mock CLI used in tests fails if it
  ever sees the password in argv).
- Only item metadata (name, username, URLs, which fields exist) is kept in memory for
  search. Passwords, TOTP codes and notes are fetched with `bw get` when you ask, and
  never cached or logged.
- The Authenticator computes codes locally (RFC 6238) so they can update every second.
  It loads the authenticator keys when it opens and drops them as soon as its view
  closes (panel hidden, Esc, another command) or the vault locks. Keys and codes are
  never logged or written to disk.
- Secret copies are marked `org.nspasteboard.ConcealedType`, so clipboard managers skip them.

## Tests

The tests run against a fake `bw` (`test/mock-bw/bw`) and never touch a real vault:

```bash
headlamp ext test extensions/bitwarden                                          # main flow
headlamp ext test extensions/bitwarden --script extensions/bitwarden/test/authenticator.json
node --test extensions/bitwarden/test/totp.test.ts                              # RFC 6238 vectors
headlamp ext test extensions/bitwarden --script extensions/bitwarden/test/remember-session.json
headlamp ext test extensions/bitwarden --script extensions/bitwarden/test/own-session.json
headlamp ext test extensions/bitwarden --script extensions/bitwarden/test/own-session-invalid.json
headlamp ext test extensions/bitwarden --script extensions/bitwarden/test/not-installed.json
headlamp ext test extensions/bitwarden --script extensions/bitwarden/test/not-logged-in.json
```

The mock's master password is `correct horse battery staple`.
