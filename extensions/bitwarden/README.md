# Bitwarden for Headlamp

Search your Bitwarden vault from Headlamp, and copy or paste passwords, usernames,
TOTP codes and URLs. Uses the official [Bitwarden CLI](https://bitwarden.com/help/cli/) (`bw`).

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
| Search Vault | Live list of items (favorites first). Unlock form when locked. |
| Lock Vault | `bw lock` and forget the session key. |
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

## Preferences (Configure Bitwarden)

- **Bitwarden CLI path**: default `bw` (looked up on your login-shell PATH).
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
- Secret copies are marked `org.nspasteboard.ConcealedType`, so clipboard managers skip them.

## Tests

The tests run against a fake `bw` (`test/mock-bw/bw`) and never touch a real vault:

```bash
headlamp ext test extensions/bitwarden                                          # main flow
headlamp ext test extensions/bitwarden --script extensions/bitwarden/test/remember-session.json
headlamp ext test extensions/bitwarden --script extensions/bitwarden/test/not-installed.json
headlamp ext test extensions/bitwarden --script extensions/bitwarden/test/not-logged-in.json
```

The mock's master password is `correct horse battery staple`.
