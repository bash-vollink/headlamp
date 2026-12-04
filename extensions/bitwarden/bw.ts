// Thin wrapper around the Bitwarden CLI. Secrets never go on the command line:
// the master password is passed via an environment variable (--passwordenv),
// the session key via BW_SESSION. Output is never logged.
import { spawn } from 'node:child_process'

export class BwMissingError extends Error {}
export class BwLockedError extends Error {}

export interface BwResult {
  code: number
  stdout: string
  stderr: string
}

export interface BwOptions {
  session?: string | null
  env?: Record<string, string>
  timeoutMs?: number
}

export function runBw(bwPath: string, args: string[], opts: BwOptions = {}): Promise<BwResult> {
  return new Promise((resolve, reject) => {
    const env: Record<string, string | undefined> = { ...process.env, BW_NOINTERACTION: 'true', ...opts.env }
    if (opts.session) env.BW_SESSION = opts.session
    else delete env.BW_SESSION
    const child = spawn(bwPath, args, { env, stdio: ['ignore', 'pipe', 'pipe'] })
    let stdout = ''
    let stderr = ''
    child.stdout.on('data', (d) => (stdout += d))
    child.stderr.on('data', (d) => (stderr += d))
    const timer = setTimeout(() => child.kill('SIGKILL'), opts.timeoutMs ?? 25_000)
    child.on('error', (e: NodeJS.ErrnoException) => {
      clearTimeout(timer)
      reject(e.code === 'ENOENT' ? new BwMissingError(`Bitwarden CLI not found (${bwPath})`) : e)
    })
    child.on('close', (code) => {
      clearTimeout(timer)
      // Log only which subcommand ran and how it ended; never output.
      console.error(`bw ${args[0]} exited ${code}`)
      resolve({ code: code ?? -1, stdout, stderr })
    })
  })
}

/** Run bw and return stdout, mapping "locked" errors to BwLockedError. */
export async function bwOut(bwPath: string, args: string[], opts: BwOptions = {}): Promise<string> {
  const r = await runBw(bwPath, args, opts)
  if (r.code !== 0) {
    const msg = r.stderr.trim() || r.stdout.trim() || `bw ${args[0]} failed`
    if (/locked|not logged in|session key is invalid|BW_SESSION/i.test(msg)) throw new BwLockedError(msg)
    throw new Error(msg.split('\n')[0])
  }
  return r.stdout
}

export interface BwStatus {
  status: 'unauthenticated' | 'locked' | 'unlocked'
  userEmail?: string | null
  serverUrl?: string | null
  lastSync?: string | null
}

/** Item metadata kept in memory for search: never passwords, TOTP seeds or notes. */
export interface VaultItem {
  id: string
  name: string
  type: number
  username?: string
  uris: string[]
  hasPassword: boolean
  hasTotp: boolean
  hasNotes: boolean
  favorite: boolean
}

export function toMetadata(raw: any[]): VaultItem[] {
  return raw.map((it) => ({
    id: String(it.id),
    name: String(it.name ?? '(no name)'),
    type: Number(it.type ?? 1),
    username: it.login?.username ?? undefined,
    uris: (it.login?.uris ?? []).map((u: any) => String(u?.uri ?? '')).filter(Boolean),
    hasPassword: !!it.login?.password,
    hasTotp: !!it.login?.totp,
    hasNotes: !!it.notes,
    favorite: !!it.favorite,
  }))
}

/**
 * BW_SESSION from the environment, else from the user's login shell (apps
 * started from Finder don't inherit shell variables). Never logged.
 */
export function readShellSession(timeoutMs = 3000): Promise<string | null> {
  const own = process.env.BW_SESSION?.trim()
  if (own) return Promise.resolve(own)
  return new Promise((resolve) => {
    const shell = process.env.SHELL || '/bin/zsh'
    const child = spawn(shell, ['-l', '-i', '-c', 'printf "__HL__%s__HL__" "$BW_SESSION"'], { stdio: ['ignore', 'pipe', 'ignore'] })
    let out = ''
    child.stdout.on('data', (d) => (out += d))
    const timer = setTimeout(() => child.kill('SIGKILL'), timeoutMs)
    const done = () => {
      clearTimeout(timer)
      const m = /__HL__([^]*?)__HL__/.exec(out)
      resolve(m?.[1].trim() || null)
    }
    child.on('error', done)
    child.on('close', done)
  })
}
