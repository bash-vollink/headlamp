// Settings: global hotkeys for the launcher and any command, and the in-app
// keyboard shortcuts (the launcher's own keys plus every action shortcut of
// extensions and built-in features). Changes save to config.json immediately
// and apply live; Rust validates everything (see src-tauri/src/settings.rs).
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import * as ipc from '../lib/ipc'
import type { SettingsData, Shortcut, ToastEvent } from '../lib/ipc'
import { fuzzyFilter } from '../lib/fuzzy'
import { formatGlobal, formatShortcut, matchesShortcut, recordKey } from '../lib/keys'
import { Footer } from './Footer'
import { Icon } from './Icon'
import { key } from '../lib/keymap'

type Tab = 'hotkeys' | 'shortcuts' | 'answers'
const TABS: [Tab, string][] = [
  ['hotkeys', 'Global Hotkeys'],
  ['shortcuts', 'Keyboard Shortcuts'],
  ['answers', 'Answers'],
]

type AnswerOption = 'distanceUnit' | 'onlineFallback' | 'driving'

type Row =
  | { type: 'command'; id: string; title: string; subtitle: string | null; icon: string | null; value: string | null; section: string }
  | { type: 'key'; id: string; title: string; subtitle: string | null; value: Shortcut | null; isDefault: boolean; section: string }
  | {
      type: 'action'
      id: string
      title: string
      subtitle: string | null
      value: Shortcut | null
      isDefault: boolean
      defaultValue: Shortcut | null
      section: string
    }
  | { type: 'option'; id: AnswerOption; title: string; subtitle: string | null; value: string; section: string }

const REMOVE: Shortcut = { key: 'backspace', modifiers: ['ctrl'] }
const RESET: Shortcut = { key: 'backspace', modifiers: ['cmd'] }
const SWITCH_TAB: Shortcut = { key: 'tab', modifiers: [] }

export function SettingsView(props: { onClose: () => void; toast: ToastEvent | null }) {
  const { onClose, toast } = props
  const [data, setData] = useState<SettingsData | null>(null)
  const [tab, setTab] = useState<Tab>('hotkeys')
  const [query, setQuery] = useState('')
  const [selected, setSelected] = useState(0)
  const [recording, setRecording] = useState<string | null>(null)
  const [message, setMessage] = useState<{ error: boolean; text: string } | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)
  const listRef = useRef<HTMLDivElement>(null)

  const reload = useCallback(() => {
    void ipc.settingsGet().then(setData, (e) => setMessage({ error: true, text: String(e) }))
  }, [])
  useEffect(reload, [reload])

  const rows: Row[] = useMemo(() => {
    if (!data) return []
    if (tab === 'hotkeys') {
      return data.commands.map((c) => ({
        type: 'command' as const,
        id: c.id,
        title: c.title,
        subtitle: c.subtitle,
        icon: c.icon,
        value: c.hotkey,
        section: c.id === 'launcher' ? 'Launcher' : c.kind === 'Application' ? 'Applications' : 'Commands',
      }))
    }
    if (tab === 'answers') {
      const a = data.answers
      return [
        {
          type: 'option' as const,
          id: 'distanceUnit' as const,
          title: 'Distance unit',
          subtitle: 'For "Houston TX to Baton Rouge LA distance" (add "km" or "miles" to override once)',
          value: a.distanceUnit === 'km' ? 'Kilometers' : 'Miles',
          section: 'Distances',
        },
        {
          type: 'option' as const,
          id: 'onlineFallback' as const,
          title: 'Look up unknown places online',
          subtitle: 'Places outside the built-in list of 70,000 cities are sent to photon.komoot.io',
          value: a.onlineFallback ? 'On' : 'Off',
          section: 'Distances',
        },
        {
          type: 'option' as const,
          id: 'driving' as const,
          title: 'Show driving distance',
          subtitle: 'Sends both places\' coordinates to routing.openstreetmap.de',
          value: a.driving ? 'On' : 'Off',
          section: 'Distances',
        },
      ]
    }
    const keys: Row[] = data.keymap.map((k) => ({
      type: 'key' as const,
      id: k.id,
      title: k.title,
      subtitle: null,
      value: k.shortcut,
      isDefault: k.isDefault,
      section: 'Headlamp',
    }))
    const actions: Row[] = data.actions
      .map((a) => ({
        type: 'action' as const,
        id: a.key,
        title: a.title,
        subtitle: a.sourceName,
        value: a.custom === undefined ? a.default : a.custom,
        isDefault: a.custom === undefined,
        defaultValue: a.default,
        section: a.sourceName,
      }))
      .sort((x, y) => x.section.localeCompare(y.section) || x.title.localeCompare(y.title))
    return [...keys, ...actions]
  }, [data, tab])

  const visible = useMemo(() => fuzzyFilter(rows, query, (r) => [r.title, r.subtitle ?? '', r.section]), [rows, query])
  const sel = Math.min(selected, Math.max(visible.length - 1, 0))
  const current = visible[sel]

  useEffect(() => {
    listRef.current?.querySelector('.row.active')?.scrollIntoView({ block: 'nearest' })
  }, [sel, tab])
  useEffect(() => {
    if (!recording) inputRef.current?.focus()
  }, [recording, tab])

  const save = useCallback(
    async (row: Row, op: { set: string | Shortcut | null } | { reset: true }) => {
      if (row.type === 'option') return
      try {
        if (row.type === 'command') {
          await ipc.settingsSetHotkey(row.id, 'set' in op ? (op.set as string | null) : null)
        } else if (row.type === 'key') {
          await ipc.settingsSetKeymap(row.id, 'set' in op ? (op.set as Shortcut | null) : null)
        } else if ('reset' in op) {
          await ipc.settingsSetActionShortcut(row.id, null, true)
        } else {
          await ipc.settingsSetActionShortcut(row.id, op.set as Shortcut | null, false)
        }
        setMessage(null)
      } catch (e) {
        setMessage({ error: true, text: String(e) })
      }
      reload()
    },
    [reload],
  )

  const toggleOption = useCallback(
    async (id: AnswerOption) => {
      if (!data) return
      const a = { ...data.answers }
      if (id === 'distanceUnit') a.distanceUnit = a.distanceUnit === 'km' ? 'mi' : 'km'
      else a[id] = !a[id]
      try {
        await ipc.settingsSetAnswers(a)
        setMessage(null)
      } catch (e) {
        setMessage({ error: true, text: String(e) })
      }
      reload()
    },
    [data, reload],
  )

  // While recording, every key goes to the recorder (capture phase, before
  // anything else sees it). Global hotkeys are paused so pressing one records it.
  useEffect(() => {
    if (!recording || !current || current.type === 'option') return
    const row = current
    const mode = row.type === 'command' ? 'global' : 'local'
    if (mode === 'global') void ipc.hotkeysSuspend(true)
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault()
      e.stopPropagation()
      const r = recordKey(e, mode)
      if (r.kind === 'pending') return
      if (r.kind === 'invalid') {
        setMessage({ error: true, text: r.reason })
        return
      }
      setRecording(null)
      if (r.kind === 'cancel') return
      if (r.kind === 'clear') void save(row, { set: null })
      else if (r.kind === 'global') void save(row, { set: r.text })
      else void save(row, { set: r.shortcut })
    }
    window.addEventListener('keydown', onKey, true)
    return () => {
      window.removeEventListener('keydown', onKey, true)
      if (mode === 'global') void ipc.hotkeysSuspend(false)
    }
  }, [recording, current, save])

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (recording) return
    const n = visible.length
    if (e.key === 'ArrowDown' || matchesShortcut(e, key('next'))) {
      e.preventDefault()
      if (n) setSelected((sel + 1) % n)
    } else if (e.key === 'ArrowUp' || matchesShortcut(e, key('previous'))) {
      e.preventDefault()
      if (n) setSelected((sel - 1 + n) % n)
    } else if (matchesShortcut(e, SWITCH_TAB)) {
      e.preventDefault()
      setTab((t) => TABS[(TABS.findIndex(([id]) => id === t) + 1) % TABS.length][0])
      setSelected(0)
      setMessage(null)
    } else if (e.key === 'Enter' && current?.type === 'option') {
      e.preventDefault()
      void toggleOption(current.id)
    } else if (e.key === 'Enter' && current) {
      e.preventDefault()
      setMessage({ error: false, text: 'Press the new shortcut. Esc cancels, ⌫ removes it.' })
      setRecording(current.id)
    } else if (matchesShortcut(e, REMOVE) && current && current.type !== 'option') {
      e.preventDefault()
      void save(current, { set: null })
    } else if (matchesShortcut(e, RESET) && current && (current.type === 'key' || current.type === 'action')) {
      e.preventDefault()
      void save(current, { reset: true })
    } else if (e.key === 'Escape') {
      e.preventDefault()
      if (query) setQuery('')
      else onClose()
    }
  }

  const headers = visible.map((r, i) => (!query && (i === 0 || visible[i - 1].section !== r.section) ? r.section : null))

  return (
    <div className="launcher settings" onKeyDown={onKeyDown}>
      <div className="view-header">
        <button className="back" onClick={onClose} title="Back (Esc)">
          ←
        </button>
        <span className="view-title">Settings</span>
        <span className="tabs">
          {TABS.map(([t, label]) => (
            <button
              key={t}
              className={`tab${tab === t ? ' on' : ''}`}
              onClick={() => {
                setTab(t)
                setSelected(0)
                setMessage(null)
              }}
            >
              {label}
            </button>
          ))}
        </span>
      </div>
      <input
        ref={inputRef}
        className="search search-small"
        value={query}
        placeholder={tab === 'hotkeys' ? 'Search commands and apps…' : tab === 'answers' ? 'Search options…' : 'Search shortcuts…'}
        spellCheck={false}
        autoCorrect="off"
        autoCapitalize="off"
        autoComplete="off"
        onChange={(e) => {
          setQuery(e.target.value)
          setSelected(0)
        }}
      />
      {data?.envOverride && tab === 'hotkeys' && (
        <div className="settings-note">
          HEADLAMP_HOTKEY={data.envOverride} is set: only that launcher hotkey is active in this build. Changes are still saved.
        </div>
      )}
      {message && <div className={`settings-note${message.error ? ' error' : ''}`}>{message.text}</div>}
      {tab === 'answers' && !query && (
        <div className="settings-note">
          Distances are straight-line and computed on this Mac from a built-in list of cities (GeoNames, CC BY 4.0). Nothing is sent
          anywhere unless you turn on an online option.
        </div>
      )}
      {tab === 'shortcuts' && !query && (
        <div className="settings-note">
          Extension and feature actions appear here after you've seen them once. Arrows, Enter and Esc are fixed.
        </div>
      )}
      <div className="list" ref={listRef} role="listbox">
        {visible.map((r, i) => (
          <div key={`${r.type}:${r.id}`}>
            {headers[i] && <div className="section">{headers[i]}</div>}
            <div
              className={i === sel ? 'row active' : 'row'}
              role="option"
              aria-selected={i === sel}
              onMouseMove={i === sel || recording ? undefined : () => setSelected(i)}
              onClick={() => {
                if (recording) return
                setSelected(i)
                if (r.type === 'option') void toggleOption(r.id)
                else setRecording(r.id)
              }}
            >
              {r.type === 'command' && <Icon src={r.icon} size={24} />}
              <span className="title">{r.title}</span>
              {r.subtitle && (r.type === 'command' || r.type === 'option') && <span className="subtitle">{r.subtitle}</span>}
              <span className="accessories">
                {(r.type === 'key' || r.type === 'action') && !r.isDefault && <span className="tag">Custom</span>}
                <ShortcutCell row={r} recording={recording === r.id && i === sel} />
              </span>
            </div>
          </div>
        ))}
        {data && visible.length === 0 && <div className="empty">{query ? 'No results' : 'Nothing here yet'}</div>}
      </div>
      <Footer
        left="Headlamp Settings"
        toast={toast}
        primary={recording ? undefined : current?.type === 'option' ? 'Change' : 'Record'}
        extra={
          recording ? (
            <>
              <span className="hint-label">Cancel</span> <kbd>esc</kbd>
            </>
          ) : (
            <>
              {tab !== 'answers' && (
                <>
                  <span className="hint-label">Remove</span> <kbd>⌃⌫</kbd>
                </>
              )}
              {tab === 'shortcuts' && (
                <>
                  <span className="sep" /> <span className="hint-label">Reset</span> <kbd>⌘⌫</kbd>
                </>
              )}
              {tab !== 'answers' && <span className="sep" />} <span className="hint-label">Switch tab</span> <kbd>⇥</kbd>
              <span className="sep" />
            </>
          )
        }
      />
    </div>
  )
}

function ShortcutCell({ row, recording }: { row: Row; recording: boolean }) {
  if (recording) return <span className="kbd-cell recording">Press keys…</span>
  if (row.type === 'option') return <span className="kbd-cell">{row.value}</span>
  if (row.type === 'command') {
    return row.value ? <span className="kbd-cell">{formatGlobal(row.value)}</span> : <span className="kbd-cell empty-cell">Record Hotkey</span>
  }
  return row.value ? <span className="kbd-cell">{formatShortcut(row.value)}</span> : <span className="kbd-cell empty-cell">None</span>
}
