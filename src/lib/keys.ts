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

/** Key name independent of modifiers (Opt+C gives e.key "ç", so prefer e.code). */
function keyName(e: KeyboardEvent | React.KeyboardEvent): string {
  const m = /^Key([A-Z])$/.exec(e.code) ?? /^Digit([0-9])$/.exec(e.code)
  return m ? m[1].toLowerCase() : e.key.length === 1 ? e.key.toLowerCase() : e.key
}

export function matchesShortcut(e: KeyboardEvent | React.KeyboardEvent, s: Shortcut): boolean {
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
  up: '↑',
  arrowup: '↑',
  arrowdown: '↓',
  arrowleft: '←',
  arrowright: '→',
  down: '↓',
  left: '←',
  right: '→',
}

export function formatShortcut(s: Shortcut): string {
  const m = s.modifiers ?? []
  const order: [string, string][] = [
    ['ctrl', '⌃'],
    ['opt', '⌥'],
    ['shift', '⇧'],
    ['cmd', '⌘'],
  ]
  const prefix = order.filter(([k]) => m.includes(k as never)).map(([, g]) => g).join('')
  return prefix + (GLYPH[s.key.toLowerCase()] ?? s.key.toUpperCase())
}
