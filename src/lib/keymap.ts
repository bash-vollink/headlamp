// The launcher's own in-app keys (⌘K, ⌘, …), user-editable in Settings.
// Loaded once, then kept current from `settings:changed`.
import { useSyncExternalStore } from 'react'
import * as ipc from './ipc'
import type { Keymap, Shortcut } from './ipc'
import { setHyperModifiers } from './keys'

const DEFAULTS: Keymap = {
  'actions-menu': { key: 'k', modifiers: ['cmd'] },
  settings: { key: ',', modifiers: ['cmd'] },
  next: { key: 'n', modifiers: ['ctrl'] },
  previous: { key: 'p', modifiers: ['ctrl'] },
  retry: { key: 'r', modifiers: ['cmd'] },
}

let current: Keymap = DEFAULTS
const listeners = new Set<() => void>()

function set(k: Keymap) {
  const { hyper, ...rest } = k as Record<string, Shortcut | null>
  setHyperModifiers(hyper?.modifiers ?? null)
  current = { ...DEFAULTS, ...(rest as Keymap) }
  listeners.forEach((l) => l())
}

void ipc.settingsKeymap().then(set, () => {})
void ipc.onSettingsChanged(set)

export function keymap(): Keymap {
  return current
}

export function key(name: string): Shortcut | undefined {
  return current[name]
}

export function useKeymap(): Keymap {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l)
      return () => listeners.delete(l)
    },
    () => current,
  )
}
