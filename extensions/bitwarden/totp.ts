// One-time codes computed locally (RFC 6238 TOTP / RFC 4226 HOTP truncation),
// from the authenticator keys Bitwarden stores in login.totp. Accepts the same
// formats Bitwarden does: a bare base32 secret, an otpauth://totp/… URI
// (secret, algorithm, digits, period) and steam://SECRET (Steam Guard codes).
// Keys and codes are never logged.
import { createHmac } from 'node:crypto'

export interface TotpSpec {
  secret: Buffer
  algorithm: 'sha1' | 'sha256' | 'sha512'
  digits: number
  period: number
  steam: boolean
}

const STEAM_CHARS = '23456789BCDFGHJKMNPQRTVWXY'

/** RFC 4648 base32 (case, spaces, dashes and padding ignored). Null if invalid. */
export function base32Decode(text: string): Buffer | null {
  const s = text.toUpperCase().replace(/[\s=-]/g, '')
  if (!s || /[^A-Z2-7]/.test(s)) return null
  const out: number[] = []
  let bits = 0
  let value = 0
  for (const c of s) {
    value = (value << 5) | 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567'.indexOf(c)
    bits += 5
    if (bits >= 8) {
      out.push((value >>> (bits - 8)) & 0xff)
      bits -= 8
    }
  }
  return out.length ? Buffer.from(out) : null
}

/** Parse what Bitwarden stores in login.totp. Null if it isn't a usable key. */
export function parseTotp(raw: string): TotpSpec | null {
  const text = raw.trim()
  let secret = text
  let algorithm: TotpSpec['algorithm'] = 'sha1'
  let digits = 6
  let period = 30
  let steam = false
  if (/^steam:\/\//i.test(text)) {
    secret = text.slice('steam://'.length)
    steam = true
    digits = 5
  } else if (/^otpauth:\/\//i.test(text)) {
    let url: URL
    try {
      url = new URL(text)
    } catch {
      return null
    }
    if (url.host.toLowerCase() !== 'totp') return null // HOTP counters can't be shown offline
    const p = url.searchParams
    secret = p.get('secret') ?? ''
    const alg = (p.get('algorithm') ?? 'SHA1').toLowerCase()
    if (alg !== 'sha1' && alg !== 'sha256' && alg !== 'sha512') return null
    algorithm = alg
    if (p.has('digits')) digits = Number(p.get('digits'))
    if (p.has('period')) period = Number(p.get('period'))
    // Some issuers (Steam via otpauth) say so in the parameters.
    if ((p.get('encoder') ?? '').toLowerCase() === 'steam') {
      steam = true
      digits = 5
    }
  }
  if (!Number.isInteger(digits) || digits < 1 || digits > 10) return null
  if (!Number.isInteger(period) || period < 1 || period > 3600) return null
  const key = base32Decode(secret)
  return key ? { secret: key, algorithm, digits, period, steam } : null
}

/** The code at `nowMs` (default: now). */
export function totpCode(spec: TotpSpec, nowMs = Date.now()): string {
  const counter = Math.floor(nowMs / 1000 / spec.period)
  const msg = Buffer.alloc(8)
  msg.writeBigUInt64BE(BigInt(counter))
  const h = createHmac(spec.algorithm, spec.secret).update(msg).digest()
  const off = h[h.length - 1] & 0x0f
  let bin = ((h[off] & 0x7f) << 24) | (h[off + 1] << 16) | (h[off + 2] << 8) | h[off + 3]
  if (spec.steam) {
    let code = ''
    for (let i = 0; i < spec.digits; i++) {
      code += STEAM_CHARS[bin % STEAM_CHARS.length]
      bin = Math.floor(bin / STEAM_CHARS.length)
    }
    return code
  }
  return String(bin % 10 ** spec.digits).padStart(spec.digits, '0')
}

/** Whole seconds until the code changes (1…period). */
export function secondsLeft(spec: TotpSpec, nowMs = Date.now()): number {
  const s = Math.floor(nowMs / 1000)
  return spec.period - (s % spec.period)
}

/** "123 456", "1234 5678"; Steam codes stay as they are. */
export function formatCode(code: string, steam = false): string {
  if (steam || code.length < 6) return code
  const half = Math.ceil(code.length / 2)
  return `${code.slice(0, half)} ${code.slice(half)}`
}
