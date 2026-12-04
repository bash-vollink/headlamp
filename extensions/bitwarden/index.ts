// Bitwarden extension for Headlamp. Docs: README.md next to this file.
import { BwLockedError, BwMissingError, bwOut, readShellSession, runBw, toMetadata, type BwStatus, type VaultItem } from './bw.ts'
import { run, type Context, type SdkAction, type SdkListItem } from './lib/headlamp.ts'
import { formatCode, parseTotp, secondsLeft, totpCode, type TotpSpec } from './totp.ts'

const SESSION_KEY = 'session'

// In-memory state. The process is stopped after 15 minutes idle, which drops
// the session key (unless "Remember unlock in Keychain" is on).
let session: string | null = null
let items: VaultItem[] | null = null
/** Which command is open, so unlock and "Check Again" return to it. */
let mode: 'vault' | 'authenticator' = 'vault'
// Authenticator keys (TOTP seeds), loaded when the Authenticator opens and
// dropped as soon as its view closes or the vault locks. Never logged.
let otp: Map<string, TotpSpec | null> | null = null
let ticker: ReturnType<typeof setTimeout> | null = null
/** The Authenticator's view is on screen (cleared by view/closed). */
let authOpen = false

const bwPath = (ctx: Context) => String(ctx.preferences.bwPath || 'bw')
const clearMs = (ctx: Context) => Math.max(0, Number(ctx.preferences.clearClipboardSeconds ?? 30)) * 1000
const remember = (ctx: Context) => ctx.preferences.rememberSession === true

/** "managed": we unlock and lock. "provided"/"environment": the user owns the session. */
type SessionSource = 'managed' | 'provided' | 'environment'
const source = (ctx: Context): SessionSource => {
  const s = ctx.preferences.sessionSource
  return s === 'provided' || s === 'environment' ? s : 'managed'
}
const userManaged = (ctx: Context) => source(ctx) !== 'managed'

async function loadSession(ctx: Context): Promise<string | null> {
  if (session) return session
  switch (source(ctx)) {
    case 'provided':
      session = String(ctx.preferences.sessionKey ?? '').trim() || null
      break
    case 'environment':
      session = await readShellSession()
      break
    default:
      if (remember(ctx)) session = await ctx.secrets.get(SESSION_KEY)
  }
  return session
}

async function forgetSession(ctx: Context) {
  session = null
  items = null
  closeAuthenticator()
  if (!userManaged(ctx)) await ctx.secrets.delete(SESSION_KEY).catch(() => {})
}

async function status(ctx: Context): Promise<BwStatus> {
  const out = await bwOut(bwPath(ctx), ['status'], { session: await loadSession(ctx) })
  return JSON.parse(out) as BwStatus
}

// ---------------------------------------------------------------- views

function missingView(ctx: Context, detail: string) {
  ctx.render({
    type: 'detail',
    title: 'Bitwarden CLI not found',
    markdown: [
      '# Bitwarden CLI not found',
      '',
      `Headlamp couldn't run \`${bwPath(ctx)}\` (${detail}).`,
      '',
      'Install the official CLI with Homebrew, then log in once in Terminal:',
      '',
      '```',
      'brew install bitwarden-cli',
      'bw login',
      '```',
      '',
      'If `bw` lives somewhere unusual, set its path in **Configure Bitwarden**.',
    ].join('\n'),
    actions: [
      { id: 'retry', title: 'Check Again', onAction: () => start(ctx) },
      { id: 'docs', title: 'Open Bitwarden CLI Docs', shortcut: { key: 'o', modifiers: ['cmd'] }, onAction: () => ctx.open('https://bitwarden.com/help/cli/') },
    ],
  })
}

function loginView(ctx: Context) {
  ctx.render({
    type: 'detail',
    title: 'Log in to Bitwarden',
    markdown: [
      '# Log in to Bitwarden first',
      '',
      'The Bitwarden CLI is installed but not logged in. Log in once in Terminal',
      '(Headlamp never sees your email, password or two-step code):',
      '',
      '```',
      'bw login',
      '```',
      '',
      'Then come back and press Enter.',
    ].join('\n'),
    actions: [{ id: 'retry', title: 'Check Again', onAction: () => start(ctx) }],
  })
}

/** Your own session key is missing or no longer valid (we never unlock in that mode). */
function sessionView(ctx: Context) {
  const env = source(ctx) === 'environment'
  ctx.render({
    type: 'detail',
    id: 'session-needed',
    title: 'Bitwarden session needed',
    markdown: [
      '# Your Bitwarden session key isn\'t working',
      '',
      env
        ? 'Headlamp is set to use `BW_SESSION` from your login shell, but it is missing or no longer valid.'
        : 'Headlamp is set to use the session key you entered, but it is missing or no longer valid.',
      '',
      'Get a fresh one in Terminal:',
      '',
      '```',
      env ? 'export BW_SESSION="$(bw unlock --raw)"   # in your shell profile or launchd env' : 'bw unlock --raw | pbcopy',
      '```',
      '',
      env
        ? 'Then try again.'
        : 'Then paste it into **Headlamp Settings → Extensions → Bitwarden → Session key**, or switch **Vault session** to let Headlamp unlock with your master password.',
    ].join('\n'),
    actions: [{ id: 'retry', title: 'Check Again', onAction: () => start(ctx) }],
  })
}

function lockedView(ctx: Context, email?: string | null, error?: string) {
  if (userManaged(ctx)) return sessionView(ctx)
  return unlockView(ctx, email, error)
}

function unlockView(ctx: Context, email?: string | null, error?: string) {
  ctx.render({
    type: 'form',
    id: 'unlock',
    title: 'Unlock Vault',
    description: email ? `Enter the master password for ${email}.` : 'Enter your master password.',
    error,
    fields: [{ id: 'password', type: 'password', title: 'Master password', required: true }],
    actions: [{ id: 'unlock', title: 'Unlock', onAction: (ev) => unlock(ctx, String(ev.formValues?.password ?? ''), email) }],
  })
}

const TYPE_SECTION: Record<number, string> = { 1: 'Logins', 2: 'Secure Notes', 3: 'Cards', 4: 'Identities', 5: 'SSH Keys' }
const TYPE_ICON: Record<number, string> = { 1: '🔑', 2: '📝', 3: '💳', 4: '🪪', 5: '🗝️' }

function host(uri: string): string {
  try {
    return new URL(/^[a-z][a-z0-9+.-]*:/i.test(uri) ? uri : `https://${uri}`).host
  } catch {
    return uri
  }
}

function listView(ctx: Context, loading = false) {
  const all = [...(items ?? [])].sort((a, b) => Number(b.favorite) - Number(a.favorite) || a.name.localeCompare(b.name))
  const rows: SdkListItem[] = all.map((it) => ({
    id: it.id,
    title: it.name,
    subtitle: it.username,
    icon: TYPE_ICON[it.type] ?? '🔑',
    section: it.favorite ? 'Favorites' : (TYPE_SECTION[it.type] ?? 'Other'),
    keywords: [it.username ?? '', ...it.uris.map(host)].filter(Boolean),
    accessories: [
      ...(it.hasTotp ? [{ tag: 'TOTP' }] : []),
      ...(it.uris[0] ? [{ text: host(it.uris[0]) }] : []),
    ],
    actions: itemActions(ctx, it),
  }))
  ctx.render({
    type: 'list',
    id: 'vault',
    title: 'Vault',
    isLoading: loading,
    searchBarPlaceholder: 'Search vault…',
    items: rows,
    emptyView: { title: loading ? 'Loading vault…' : 'No items', description: loading ? undefined : 'Your vault is empty, or try Sync Vault (⌘R).' },
    actions: [
      { id: 'sync', title: 'Sync Vault', shortcut: { key: 'r', modifiers: ['cmd'] }, onAction: () => sync(ctx, true) },
      { id: 'lock', title: 'Lock Vault', style: 'destructive', shortcut: { key: 'l', modifiers: ['cmd', 'shift'] }, onAction: () => lock(ctx, true) },
    ],
  })
}

function itemActions(ctx: Context, it: VaultItem): SdkAction[] {
  const acts: SdkAction[] = []
  if (it.hasPassword) {
    acts.push({ id: 'copy-password', title: 'Copy Password', onAction: () => copySecret(ctx, it, 'password', 'Password') })
    acts.push({ id: 'paste-password', title: 'Paste Password', shortcut: { key: 'enter', modifiers: ['cmd'] }, onAction: () => pasteSecret(ctx, it) })
  }
  if (it.username) {
    acts.push({
      id: 'copy-username',
      title: 'Copy Username',
      shortcut: { key: 'c', modifiers: ['cmd', 'shift'] },
      onAction: async () => {
        await ctx.copy(it.username!)
        ctx.toast('Username copied', { style: 'success' })
        ctx.closePanel()
      },
    })
  }
  if (it.hasTotp) {
    acts.push({ id: 'copy-totp', title: 'Copy TOTP Code', shortcut: { key: 't', modifiers: ['cmd'] }, onAction: () => copySecret(ctx, it, 'totp', 'TOTP code') })
  }
  if (it.uris[0]) {
    const uri = it.uris[0]
    const url = /^[a-z][a-z0-9+.-]*:/i.test(uri) ? uri : `https://${uri}`
    acts.push({
      id: 'open-url',
      title: 'Open URL',
      shortcut: { key: 'o', modifiers: ['cmd'] },
      onAction: async () => {
        await ctx.open(url)
        ctx.closePanel()
      },
    })
    acts.push({
      id: 'copy-url',
      title: 'Copy URL',
      shortcut: { key: 'l', modifiers: ['cmd'] },
      onAction: async () => {
        await ctx.copy(url)
        ctx.toast('URL copied', { style: 'success' })
        ctx.closePanel()
      },
    })
  }
  if (it.hasNotes) {
    acts.push({ id: 'copy-notes', title: 'Copy Notes', shortcut: { key: 'n', modifiers: ['cmd', 'shift'] }, onAction: () => copySecret(ctx, it, 'notes', 'Notes') })
  }
  return acts
}

// ---------------------------------------------------------------- behaviour

/** Re-run whichever command is open (after "Check Again"). */
function start(ctx: Context) {
  return mode === 'authenticator' ? authenticatorCommand(ctx) : searchCommand(ctx)
}

async function searchCommand(ctx: Context) {
  mode = 'vault'
  authOpen = false
  closeAuthenticator()
  // Show cached items at once; refresh state in the background.
  if (items && session) {
    listView(ctx)
    return
  }
  listView(ctx, true)
  void refresh(ctx)
}

async function refresh(ctx: Context) {
  try {
    const st = await status(ctx)
    if (st.status === 'unauthenticated') return loginView(ctx)
    if (st.status === 'locked') {
      session = null
      return lockedView(ctx, st.userEmail)
    }
    await loadItems(ctx)
    listView(ctx)
  } catch (e) {
    handleError(ctx, e)
  }
}

async function loadItems(ctx: Context) {
  const out = await bwOut(bwPath(ctx), ['list', 'items'], { session })
  // Parse, keep metadata only, and drop the raw JSON (it contains passwords).
  items = toMetadata(JSON.parse(out))
}

async function unlock(ctx: Context, password: string, email?: string | null) {
  if (!password) return unlockView(ctx, email, 'Enter your master password.')
  try {
    const r = await runBw(bwPath(ctx), ['unlock', '--passwordenv', 'HEADLAMP_BW_PASSWORD', '--raw'], {
      env: { HEADLAMP_BW_PASSWORD: password },
    })
    if (r.code !== 0 || !r.stdout.trim()) {
      const wrong = /invalid master password/i.test(r.stderr)
      return unlockView(ctx, email, wrong ? 'Wrong master password.' : r.stderr.trim().split('\n')[0] || 'Unlock failed.')
    }
    session = r.stdout.trim()
    if (remember(ctx)) await ctx.secrets.set(SESSION_KEY, session)
    if (mode === 'authenticator') return await loadAuthenticator(ctx)
    listView(ctx, true)
    await loadItems(ctx)
    listView(ctx)
  } catch (e) {
    handleError(ctx, e)
  }
}

function handleError(ctx: Context, e: unknown) {
  if (e instanceof BwMissingError) return missingView(ctx, e.message)
  if (e instanceof BwLockedError) {
    session = null
    items = null
    closeAuthenticator()
    return lockedView(ctx, undefined, 'The vault is locked.')
  }
  ctx.log('bitwarden error:', (e as Error).message)
  ctx.toast('Bitwarden error', { style: 'failure', message: (e as Error).message })
}

async function fetchSecret(ctx: Context, it: VaultItem, field: 'password' | 'totp' | 'notes'): Promise<string | null> {
  try {
    const out = await bwOut(bwPath(ctx), ['get', field, it.id], { session: await loadSession(ctx) })
    return out.replace(/\n$/, '')
  } catch (e) {
    handleError(ctx, e)
    return null
  }
}

async function copySecret(ctx: Context, it: VaultItem, field: 'password' | 'totp' | 'notes', label: string) {
  const value = await fetchSecret(ctx, it, field)
  if (value == null) return
  const ms = clearMs(ctx)
  await ctx.copy(value, ms ? { concealed: true, clearAfterMs: ms } : { concealed: true })
  ctx.toast(`${label} copied`, { style: 'success', message: ms ? `Clears in ${ms / 1000} s` : undefined })
  ctx.closePanel()
}

async function pasteSecret(ctx: Context, it: VaultItem) {
  const value = await fetchSecret(ctx, it, 'password')
  if (value == null) return
  const ms = clearMs(ctx)
  await ctx.paste(value, ms ? { concealed: true, clearAfterMs: ms } : { concealed: true })
}

async function lock(ctx: Context, fromView = false) {
  if (userManaged(ctx)) {
    // `bw lock` would invalidate the user's own session key; just drop our copy.
    session = null
    items = null
    closeAuthenticator()
    ctx.toast('Not locked: you manage the Bitwarden session', {
      style: 'info',
      message: 'Run `bw lock` yourself, or switch Vault session in Settings',
    })
    return
  }
  await forgetSession(ctx)
  try {
    await runBw(bwPath(ctx), ['lock'])
  } catch (e) {
    if (e instanceof BwMissingError) return ctx.toast('Bitwarden CLI not found', { style: 'failure', message: 'brew install bitwarden-cli' })
  }
  ctx.toast('Vault locked', { style: 'success' })
  if (fromView) lockedView(ctx)
}

async function sync(ctx: Context, fromView = false) {
  if (!(await loadSession(ctx))) {
    ctx.toast('Vault is locked', {
      style: 'failure',
      message: userManaged(ctx) ? 'Set a valid session key first' : 'Unlock it with Search Vault first',
    })
    return
  }
  try {
    if (fromView) listView(ctx, true)
    await bwOut(bwPath(ctx), ['sync'], { session, timeoutMs: 60_000 })
    await loadItems(ctx)
    ctx.toast('Vault synced', { style: 'success', message: `${items?.length ?? 0} items` })
    if (fromView) listView(ctx)
  } catch (e) {
    handleError(ctx, e)
  }
}

// ---------------------------------------------------------------- authenticator

/** Live TOTP codes for every login with an authenticator key. */
async function authenticatorCommand(ctx: Context) {
  mode = 'authenticator'
  closeAuthenticator()
  authOpen = true
  authView(ctx, true)
  try {
    const st = await status(ctx)
    if (st.status === 'unauthenticated') return loginView(ctx)
    if (st.status === 'locked') {
      session = null
      return lockedView(ctx, st.userEmail)
    }
    await loadAuthenticator(ctx)
  } catch (e) {
    handleError(ctx, e)
  }
}

async function loadAuthenticator(ctx: Context) {
  const raw: any[] = JSON.parse(await bwOut(bwPath(ctx), ['list', 'items'], { session }))
  items = toMetadata(raw)
  // Closed while bw was running: keep no keys.
  if (!authOpen || mode !== 'authenticator') return
  const keys = new Map<string, TotpSpec | null>()
  for (const it of raw) {
    if (it.login?.totp) keys.set(String(it.id), parseTotp(String(it.login.totp)))
  }
  otp = keys
  authView(ctx)
  tick(ctx)
}

/** Re-render on every second boundary so codes and countdowns stay current. */
function tick(ctx: Context) {
  if (ticker) clearTimeout(ticker)
  ticker = setTimeout(() => {
    if (!otp || mode !== 'authenticator') return
    authView(ctx)
    tick(ctx)
  }, 1000 - (Date.now() % 1000) + 5)
}

/** Stop the countdown and forget the keys. */
function closeAuthenticator() {
  if (ticker) clearTimeout(ticker)
  ticker = null
  otp = null
}

function authView(ctx: Context, loading = false) {
  const now = Date.now()
  const rows: SdkListItem[] = (items ?? [])
    .filter((it) => otp?.has(it.id))
    .sort((a, b) => Number(b.favorite) - Number(a.favorite) || a.name.localeCompare(b.name))
    .map((it) => {
      const spec = otp!.get(it.id)
      const base = {
        id: it.id,
        title: it.name,
        icon: 'icons/authenticator.svg',
        keywords: [it.username ?? '', ...it.uris.map(host)].filter(Boolean),
      }
      if (!spec) {
        return { ...base, subtitle: "Can't read this authenticator key", accessories: [{ tag: 'Unsupported' }] }
      }
      const left = secondsLeft(spec, now)
      return {
        ...base,
        subtitle: it.username,
        accessories: [
          { text: formatCode(totpCode(spec, now), spec.steam) },
          { tag: `${left}s`, tooltip: 'Seconds until the code changes' },
        ],
        actions: codeActions(ctx, it),
      }
    })
  ctx.render({
    type: 'list',
    id: 'authenticator',
    title: 'Authenticator',
    isLoading: loading,
    searchBarPlaceholder: 'Search one-time codes…',
    items: rows,
    emptyView: loading
      ? { title: 'Loading codes…' }
      : { title: 'No authenticator keys', description: 'Add an authenticator key (TOTP) to a login in Bitwarden, then Sync Vault (⌘R).' },
    actions: [
      { id: 'sync', title: 'Sync Vault', shortcut: { key: 'r', modifiers: ['cmd'] }, onAction: () => syncAuthenticator(ctx) },
      { id: 'lock', title: 'Lock Vault', style: 'destructive', shortcut: { key: 'l', modifiers: ['cmd', 'shift'] }, onAction: () => lock(ctx, true) },
    ],
  })
}

function codeActions(ctx: Context, it: VaultItem): SdkAction[] {
  const acts: SdkAction[] = [
    { id: 'copy-code', title: 'Copy Code', onAction: () => copyCode(ctx, it, false) },
    { id: 'paste-code', title: 'Paste Code', shortcut: { key: 'enter', modifiers: ['cmd'] }, onAction: () => pasteCode(ctx, it) },
    { id: 'copy-next-code', title: 'Copy Next Code', shortcut: { key: 'n', modifiers: ['cmd'] }, onAction: () => copyCode(ctx, it, true) },
  ]
  if (it.username) {
    acts.push({
      id: 'copy-username',
      title: 'Copy Username',
      shortcut: { key: 'c', modifiers: ['cmd', 'shift'] },
      onAction: async () => {
        await ctx.copy(it.username!)
        ctx.toast('Username copied', { style: 'success' })
        ctx.closePanel()
      },
    })
  }
  return acts
}

/** The current (or next) code, computed when the action runs, not when it was shown. */
function codeFor(it: VaultItem, next: boolean): { code: string; left: number } | null {
  const spec = otp?.get(it.id)
  if (!spec) return null
  const now = Date.now() + (next ? spec.period * 1000 : 0)
  return { code: totpCode(spec, now), left: secondsLeft(spec) + (next ? spec.period : 0) }
}

async function copyCode(ctx: Context, it: VaultItem, next: boolean) {
  const c = codeFor(it, next)
  if (!c) return ctx.toast('No code for this item', { style: 'failure' })
  const ms = clearMs(ctx)
  await ctx.copy(c.code, ms ? { concealed: true, clearAfterMs: ms } : { concealed: true })
  ctx.toast(next ? 'Next code copied' : 'Code copied', { style: 'success', message: `Valid for ${c.left} s` })
  ctx.closePanel()
}

async function pasteCode(ctx: Context, it: VaultItem) {
  const c = codeFor(it, false)
  if (!c) return ctx.toast('No code for this item', { style: 'failure' })
  const ms = clearMs(ctx)
  await ctx.paste(c.code, ms ? { concealed: true, clearAfterMs: ms } : { concealed: true })
}

async function syncAuthenticator(ctx: Context) {
  try {
    authView(ctx, true)
    await bwOut(bwPath(ctx), ['sync'], { session: await loadSession(ctx), timeoutMs: 60_000 })
    await loadAuthenticator(ctx)
    ctx.toast('Vault synced', { style: 'success' })
  } catch (e) {
    handleError(ctx, e)
  }
}

run({
  // The panel was hidden or another command opened: stop re-rendering, drop the keys.
  onViewClosed: () => {
    authOpen = false
    closeAuthenticator()
  },
  commands: {
    search: (ctx) => searchCommand(ctx),
    authenticator: (ctx) => authenticatorCommand(ctx),
    // No-view commands answer at once and finish in the background (bw can be slow).
    lock: (ctx) => {
      void lock(ctx)
    },
    sync: (ctx) => {
      void sync(ctx)
    },
  },
})
