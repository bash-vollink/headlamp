import type { Shortcut } from './ipc'

const SPECIAL: Record<string, string> = {
  enter: 'Enter',
  backspace: 'Backspace',
  delete: 'Delete',
  tab: 'Tab',
  space: ' ',
  up: 'ArrowUp',
  arrowup: 'ArrowUp',
  arrowdown: 'ArrowDown',
  arrowleft: 'ArrowLeft',
  arrowright: 'ArrowRight',
  down: 'ArrowDown',
  left: 'ArrowLeft',
  right: 'ArrowRight',
  escape: 'Escape',
}

/** Punctuation by physical key, so Shift doesn't change the name (⇧, is still ","). */
const PUNCT: Record<string, string> = {
  Comma: ',',
  Period: '.',
  Slash: '/',
  Semicolon: ';',
  Quote: "'",
  BracketLeft: '[',
  BracketRight: ']',
  Backslash: '\\',
  Minus: '-',
  Equal: '=',
  Backquote: '`',
}

/** Key name independent of modifiers (Opt+C gives e.key "ç", so prefer e.code). */
function keyName(e: KeyboardEvent | React.KeyboardEvent): string {
  const m = /^Key([A-Z])$/.exec(e.code) ?? /^Digit([0-9])$/.exec(e.code)
  if (m) return m[1].toLowerCase()
  if (PUNCT[e.code]) return PUNCT[e.code]
  return e.key.length === 1 ? e.key.toLowerCase() : e.key
}

export function matchesShortcut(e: KeyboardEvent | React.KeyboardEvent, s: Shortcut | undefined | null): boolean {
  if (!s) return false
  const mods = new Set(s.modifiers ?? [])
  if (e.metaKey !== mods.has('cmd') || e.ctrlKey !== mods.has('ctrl')) return false
  if (e.altKey !== mods.has('opt') || e.shiftKey !== mods.has('shift')) return false
  const want = SPECIAL[s.key.toLowerCase()] ?? s.key.toLowerCase()
  return keyName(e) === want
}

const GLYPH: Record<string, string> = {
  enter: '↵',
  backspace: '⌫',
  delete: '⌦',
  tab: '⇥',
  space: '␣',
  escape: '⎋',
  up: '↑',
  arrowup: '↑',
  arrowdown: '↓',
  arrowleft: '←',
  arrowright: '→',
  down: '↓',
  left: '←',
  right: '→',
}

// Hyper Key: while it's on, labels show its modifier combination as ✦.
const HYPER = '✦'
let hyperGlyphs: Set<string> | null = null
const MOD_GLYPH: Record<string, string> = { ctrl: '⌃', opt: '⌥', shift: '⇧', cmd: '⌘' }

/** Called with the Hyper Key's modifiers (["ctrl","opt","cmd","shift"]) or null when it's off. */
export function setHyperModifiers(mods: string[] | null) {
  hyperGlyphs = mods && mods.length ? new Set(mods.map((m) => MOD_GLYPH[m]).filter(Boolean)) : null
}

/** "⌃⌥⇧⌘" → "✦" (and "⌃⌥⇧⌘" with a ⌃⌥⌘ hyper → "✦⇧"). */
function modPrefix(glyphs: Set<string>): string {
  const ordered = ['⌃', '⌥', '⇧', '⌘'].filter((g) => glyphs.has(g))
  if (hyperGlyphs && [...hyperGlyphs].every((g) => glyphs.has(g))) {
    return HYPER + ordered.filter((g) => !hyperGlyphs!.has(g)).join('')
  }
  return ordered.join('')
}

export function formatShortcut(s: Shortcut): string {
  const m = new Set((s.modifiers ?? []).map((k) => MOD_GLYPH[k]))
  return modPrefix(m) + (GLYPH[s.key.toLowerCase()] ?? s.key.toUpperCase())
}

// ------------------------------------------------- global hotkeys ("Cmd+Shift+V")

const GLOBAL_MODS: Record<string, string> = {
  ctrl: '⌃',
  control: '⌃',
  alt: '⌥',
  option: '⌥',
  shift: '⇧',
  cmd: '⌘',
  command: '⌘',
  super: '⌘',
  cmdorctrl: '⌘',
  commandorcontrol: '⌘',
}
const GLOBAL_KEYS: Record<string, string> = {
  space: 'Space',
  enter: '↵',
  return: '↵',
  backspace: '⌫',
  delete: '⌦',
  tab: '⇥',
  escape: '⎋',
  left: '←',
  arrowleft: '←',
  right: '→',
  arrowright: '→',
  up: '↑',
  arrowup: '↑',
  down: '↓',
  arrowdown: '↓',
  comma: ',',
  period: '.',
  slash: '/',
  semicolon: ';',
  quote: "'",
  bracketleft: '[',
  bracketright: ']',
  backslash: '\\',
  minus: '-',
  equal: '=',
  backquote: '`',
}

/** "Cmd+Shift+V" → "⇧⌘V" (modifiers in macOS order). */
export function formatGlobal(text: string | null | undefined): string {
  if (!text) return ''
  const parts = text.split('+').map((p) => p.trim())
  const key = parts.pop() ?? ''
  const mods = new Set(parts.map((p) => GLOBAL_MODS[p.toLowerCase()] ?? p))
  const prefix = modPrefix(mods)
  const k = key.replace(/^Key(?=[A-Z]$)/, '').replace(/^Digit(?=\d$)/, '')
  return prefix + (GLOBAL_KEYS[k.toLowerCase()] ?? (k.length === 1 ? k.toUpperCase() : k))
}

const MODIFIER_KEYS = new Set(['Meta', 'Control', 'Alt', 'Shift', 'CapsLock', 'Fn'])

export type Recorded =
  | { kind: 'cancel' }
  | { kind: 'clear' }
  | { kind: 'pending' }
  | { kind: 'invalid'; reason: string }
  | { kind: 'global'; text: string }
  | { kind: 'local'; shortcut: Shortcut }

function mainKey(e: KeyboardEvent | React.KeyboardEvent): { global: string; local: string } | null {
  const c = e.code
  let m
  if ((m = /^Key([A-Z])$/.exec(c))) return { global: m[1], local: m[1].toLowerCase() }
  if ((m = /^Digit([0-9])$/.exec(c))) return { global: m[1], local: m[1] }
  if (/^F([1-9]|1[0-9]|20)$/.test(c)) return { global: c, local: c.toLowerCase() }
  const arrows: Record<string, string> = { ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down' }
  if (arrows[c]) return { global: arrows[c][0].toUpperCase() + arrows[c].slice(1), local: arrows[c] }
  const named: Record<string, string> = { Space: 'space', Enter: 'enter', Backspace: 'backspace', Delete: 'delete', Tab: 'tab' }
  if (named[c]) return { global: c, local: named[c] }
  if (PUNCT[c]) return { global: c, local: PUNCT[c] }
  return null
}

/**
 * Turn a keydown into a shortcut while recording. Esc alone cancels,
 * Backspace/Delete alone clears. Global hotkeys need a modifier (or an F-key).
 */
export function recordKey(e: KeyboardEvent | React.KeyboardEvent, mode: 'global' | 'local'): Recorded {
  const bare = !e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey
  if (bare && e.key === 'Escape') return { kind: 'cancel' }
  if (bare && (e.key === 'Backspace' || e.key === 'Delete')) return { kind: 'clear' }
  if (MODIFIER_KEYS.has(e.key)) return { kind: 'pending' }
  const k = mainKey(e)
  if (!k) return { kind: 'invalid', reason: `${e.key} can't be used in a shortcut` }
  if (mode === 'global') {
    if (bare && !/^F\d+$/.test(k.global)) return { kind: 'invalid', reason: 'Add a modifier (⌘ ⌥ ⌃ ⇧)' }
    const mods = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Cmd'].filter(Boolean)
    return { kind: 'global', text: [...mods, k.global].join('+') }
  }
  if (bare && ['enter', 'tab', 'up', 'down'].includes(k.local)) {
    return { kind: 'invalid', reason: `${k.local} alone is reserved` }
  }
  const modifiers = [e.metaKey && 'cmd', e.ctrlKey && 'ctrl', e.altKey && 'opt', e.shiftKey && 'shift'].filter(Boolean) as Shortcut['modifiers']
  return { kind: 'local', shortcut: { key: k.local, modifiers } }
}
