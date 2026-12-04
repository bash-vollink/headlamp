// The Settings window (a normal macOS window, label "settings", opened by
// settings::open): sidebar with Global Hotkeys, Keyboard Shortcuts, Answers and
// one page per extension (preferences + command hotkeys). Changes save to
// config.json / extension-preferences.json / Keychain immediately and apply
// live; Rust validates everything (see src-tauri/src/settings.rs).
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import * as ipc from '../lib/ipc'
import type { SettingsData, Shortcut } from '../lib/ipc'
import { fuzzyFilter } from '../lib/fuzzy'
import { formatGlobal, formatShortcut, matchesShortcut, recordKey } from '../lib/keys'
import { Icon } from './Icon'
import { key } from '../lib/keymap'

type ListTab = 'hotkeys' | 'shortcuts' | 'hyper' | 'answers'
/** A list page, or `ext:<extension id>`. */
type Page = ListTab | `ext:${string}`
const LIST_PAGES: [ListTab, string, string][] = [
  ['hotkeys', 'Global Hotkeys', '⌨️'],
  ['shortcuts', 'Keyboard Shortcuts', '⌘'],
  ['hyper', 'Hyper Key', '✦'],
  ['answers', 'Answers', '🧮'],
]

type AnswerOption = 'distanceUnit' | 'onlineFallback' | 'driving'
type HyperOption = 'hyperEnabled' | 'hyperKey' | 'hyperShift' | 'hyperAlone'
type Option = AnswerOption | HyperOption

/** The entry after `current` in a [value, label] list (wrapping). */
function nextOf(list: [string, string][], current: string): string {
  const i = list.findIndex(([v]) => v === current)
  return list[(i + 1) % list.length][0]
}
const labelOf = (list: [string, string][], v: string) => list.find(([k]) => k === v)?.[1] ?? v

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
  | { type: 'option'; id: Option; title: string; subtitle: string | null; value: string; section: string }

const REMOVE: Shortcut = { key: 'backspace', modifiers: ['ctrl'] }
const RESET: Shortcut = { key: 'backspace', modifiers: ['cmd'] }

function ListPage({ tab }: { tab: ListTab }) {
  const [data, setData] = useState<SettingsData | null>(null)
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
  useEffect(() => {
    const un = ipc.onSettingsChanged(reload)
    return () => void un.then((f) => f())
  }, [reload])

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
    if (tab === 'hyper') {
      const h = data.hyper
      const rows: Row[] = [
        {
          type: 'option' as const,
          id: 'hyperEnabled' as const,
          title: 'Hyper Key',
          subtitle: `Hold ${labelOf(h.keys, h.key)} to press ${h.includeShift ? '⌃⌥⇧⌘' : '⌃⌥⌘'} at once`,
          value: h.enabled ? 'On' : 'Off',
          section: 'Hyper Key',
        },
        {
          type: 'option' as const,
          id: 'hyperKey' as const,
          title: 'Key',
          subtitle: 'The key that becomes Hyper',
          value: labelOf(h.keys, h.key),
          section: 'Hyper Key',
        },
        {
          type: 'option' as const,
          id: 'hyperShift' as const,
          title: 'Include Shift',
          subtitle: 'On: ⌃⌥⇧⌘. Off: ⌃⌥⌘, so Hyper+Shift is a separate combination',
          value: h.includeShift ? 'On' : 'Off',
          section: 'Hyper Key',
        },
        {
          type: 'option' as const,
          id: 'hyperAlone' as const,
          title: 'Pressing it alone',
          subtitle: 'A quick press and release with no other key',
          value: labelOf(h.aloneOptions, h.alone),
          section: 'Hyper Key',
        },
      ]
      return rows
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
    async (id: Option) => {
      if (!data) return
      try {
        if (id.startsWith('hyper')) {
          const h = { ...data.hyper }
          if (id === 'hyperEnabled') h.enabled = !h.enabled
          else if (id === 'hyperShift') h.includeShift = !h.includeShift
          else if (id === 'hyperKey') h.key = nextOf(h.keys, h.key)
          else h.alone = nextOf(h.aloneOptions, h.alone)
          await ipc.settingsSetHyper(h)
        } else {
          const a = { ...data.answers }
          if (id === 'distanceUnit') a.distanceUnit = a.distanceUnit === 'km' ? 'mi' : 'km'
          else a[id as 'onlineFallback' | 'driving'] = !a[id as 'onlineFallback' | 'driving']
          await ipc.settingsSetAnswers(a)
        }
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
    }
  }

  const headers = visible.map((r, i) => (!query && (i === 0 || visible[i - 1].section !== r.section) ? r.section : null))

  return (
    <div className="settings-page" onKeyDown={onKeyDown}>
      <h1 className="page-title">{LIST_PAGES.find(([t]) => t === tab)?.[1]}</h1>
      <input
        ref={inputRef}
        className="settings-search"
        value={query}
        placeholder={tab === 'hotkeys' ? 'Search commands and apps…' : tab === 'answers' || tab === 'hyper' ? 'Search options…' : 'Search shortcuts…'}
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
      {tab === 'hyper' && !query && data && <HyperNote h={data.hyper} onRetry={reload} />}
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
      <div className="settings-hints">
        {recording ? (
          <>
            <span className="hint-label">Cancel</span> <kbd>esc</kbd>
          </>
        ) : current?.type === 'option' ? (
          <>
            <span className="hint-label">Change</span> <kbd>↵</kbd>
          </>
        ) : (
          <>
            <span className="hint-label">Record</span> <kbd>↵</kbd>
            <span className="sep" /> <span className="hint-label">Remove</span> <kbd>⌃⌫</kbd>
            {tab === 'shortcuts' && (
              <>
                <span className="sep" /> <span className="hint-label">Reset</span> <kbd>⌘⌫</kbd>
              </>
            )}
          </>
        )}
      </div>
    </div>
  )
}

function HyperNote({ h, onRetry }: { h: ipc.HyperSettings; onRetry: () => void }) {
  if (h.enabled && h.problem) {
    return (
      <div className="settings-note error">
        {h.problem}
        {!h.trusted && (
          <>
            {' '}
            <button
              className="btn small"
              onClick={() => {
                void ipc.settingsRequestAccessibility()
              }}
            >
              Open Accessibility Settings
            </button>
          </>
        )}{' '}
        <button
          className="btn small"
          onClick={() => {
            void ipc.settingsSetHyper(h).finally(onRetry)
          }}
        >
          Try Again
        </button>
      </div>
    )
  }
  return (
    <div className="settings-note">
      {h.enabled && h.active ? 'On. ' : ''}Record any hotkey while holding the Hyper Key and it shows as ✦ (for example ✦T). Hyper
      combinations don't clash with app shortcuts. The key works normally again when Headlamp quits or this is off.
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

// ---------------------------------------------------------------- window shell

export function SettingsWindow() {
  const [page, setPage] = useState<Page>(() => (new URLSearchParams(location.search).get('page') as Page | null) ?? 'hotkeys')
  useEffect(() => {
    const un = ipc.onSettingsNavigate((p) => setPage(p as Page))
    return () => void un.then((f) => f())
  }, [])
  const [exts, setExts] = useState<ipc.SettingsExtensions | null>(null)
  const [version, setVersion] = useState<string | null>(null)
  useEffect(() => {
    void ipc.settingsGet().then((d) => setVersion(d.version), () => {})
  }, [])
  const reloadExts = useCallback(() => {
    void ipc.settingsExtensions().then(setExts, () => {})
  }, [])
  useEffect(reloadExts, [reloadExts])

  // ⌘W closes the window (there's no menu bar to do it); ⌃Tab cycles pages.
  useEffect(() => {
    const pages: Page[] = [...LIST_PAGES.map(([t]) => t), ...(exts?.extensions ?? []).map((e) => `ext:${e.id}` as Page)]
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey && !e.shiftKey && !e.altKey && !e.ctrlKey && e.code === 'KeyW') {
        e.preventDefault()
        void ipc.settingsClose()
      } else if (e.ctrlKey && e.key === 'Tab') {
        e.preventDefault()
        const i = pages.indexOf(page)
        setPage(pages[(i + (e.shiftKey ? pages.length - 1 : 1)) % pages.length])
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [page, exts])

  const ext = page.startsWith('ext:') ? exts?.extensions.find((e) => `ext:${e.id}` === page) : undefined
  return (
    <div className="settings-window">
      <nav className="sidebar">
        <div className="sidebar-drag" data-tauri-drag-region />
        {LIST_PAGES.map(([t, label, icon]) => (
          <button key={t} className={`side-item${page === t ? ' on' : ''}`} onClick={() => setPage(t)}>
            <span className="side-icon">{icon}</span>
            {label}
          </button>
        ))}
        <div className="side-section">Extensions</div>
        {(exts?.extensions ?? []).map((e) => (
          <button key={e.id} className={`side-item${page === `ext:${e.id}` ? ' on' : ''}`} onClick={() => setPage(`ext:${e.id}`)}>
            <Icon src={e.icon ?? 'text:🧩'} size={16} />
            <span className="side-label">{e.name}</span>
            {e.missing.length > 0 && <span className="side-dot" title="Needs configuration" />}
          </button>
        ))}
        {exts && exts.extensions.length === 0 && <div className="side-empty">No extensions installed</div>}
        <div className="side-spacer" />
        {version && (
          <div className="side-version">
            Headlamp {version}
            <button className="link-btn" onClick={() => void ipc.settingsCheckUpdates()}>
              Check for Updates
            </button>
          </div>
        )}
        {exts && exts.loadErrors.length > 0 && (
          <div className="side-empty error" title={exts.loadErrors.map((e) => `${e.dir}: ${e.errors.join('; ')}`).join('\n')}>
            ⚠️ {exts.loadErrors.length} failed to load
          </div>
        )}
      </nav>
      <main className="settings-main">
        {/* The overlay title bar has no native drag area: this strip is it. */}
        <div className="main-drag" data-tauri-drag-region />
        {page.startsWith('ext:') ? (
          ext ? (
            <ExtensionPage key={ext.id} ext={ext} onSaved={reloadExts} />
          ) : (
            <div className="empty">Extension not loaded</div>
          )
        ) : (
          <ListPage key={page} tab={page as ListTab} />
        )}
      </main>
    </div>
  )
}

// ---------------------------------------------------------------- extension page

type PrefValue = string | boolean

function ExtensionPage({ ext, onSaved }: { ext: ipc.SettingsExtension; onSaved: () => void }) {
  const initial = useMemo(() => {
    const v: Record<string, PrefValue> = {}
    for (const p of ext.preferences) {
      if (p.secret) v[p.id] = ''
      else if (p.type === 'checkbox') v[p.id] = p.value === true
      else v[p.id] = p.value == null ? '' : String(p.value)
    }
    return v
  }, [ext])
  const [values, setValues] = useState(initial)
  const [clear, setClear] = useState<string[]>([])
  const [message, setMessage] = useState<{ error: boolean; text: string } | null>(null)
  const [saving, setSaving] = useState(false)
  const dirty = clear.length > 0 || ext.preferences.some((p) => values[p.id] !== initial[p.id])

  const save = async () => {
    // Send only what changed; empty secret fields mean "keep".
    const changed: Record<string, PrefValue> = {}
    for (const p of ext.preferences) {
      if (values[p.id] === initial[p.id]) continue
      changed[p.id] = values[p.id]
    }
    setSaving(true)
    try {
      await ipc.settingsSaveExtensionPrefs(ext.id, changed, clear)
      setMessage({ error: false, text: 'Saved. The extension uses the new settings from its next command.' })
      setClear([])
      onSaved()
    } catch (e) {
      setMessage({ error: true, text: String(e) })
    } finally {
      setSaving(false)
    }
  }

  return (
    <div className="settings-page scroll">
      <div className="ext-header">
        <Icon src={ext.icon ?? 'text:🧩'} size={40} />
        <div>
          <h1 className="page-title">{ext.name}</h1>
          <div className="muted">
            v{ext.version}
            {ext.author && ` · ${ext.author}`} · {ext.dev ? 'development folder' : 'installed'} · <span className="mono">{ext.dir}</span>
          </div>
        </div>
      </div>
      {ext.description && <p className="ext-desc">{ext.description}</p>}
      {ext.missing.length > 0 && <div className="settings-note error">Needs: {ext.missing.join(', ')}</div>}

      {ext.preferences.length > 0 && (
        <section className="card">
          <h2>Preferences</h2>
          <form
            onSubmit={(e) => {
              e.preventDefault()
              void save()
            }}
          >
            {ext.preferences.map((p) => (
              <PrefField
                key={p.id}
                pref={p}
                value={values[p.id]}
                cleared={clear.includes(p.id)}
                onChange={(v) => setValues((old) => ({ ...old, [p.id]: v }))}
                onClear={() => {
                  setClear((c) => [...c, p.id])
                  setValues((old) => ({ ...old, [p.id]: '' }))
                }}
              />
            ))}
            <div className="form-row-actions">
              {message && <span className={message.error ? 'form-error' : 'muted'}>{message.text}</span>}
              <button type="submit" className="btn primary" disabled={!dirty || saving}>
                {saving ? 'Saving…' : 'Save'}
              </button>
            </div>
          </form>
        </section>
      )}

      <section className="card">
        <h2>Commands</h2>
        {ext.commands.map((c) => (
          <div key={c.id} className="cmd-row">
            <span>
              {c.title}
              {c.subtitle && <span className="muted"> · {c.subtitle}</span>}
            </span>
            <HotkeyButton target={c.id} />
          </div>
        ))}
      </section>

      {ext.capabilities.length > 0 && (
        <section className="card">
          <h2>Permissions</h2>
          <div className="muted">{ext.capabilities.join(', ')}</div>
        </section>
      )}
    </div>
  )
}

function PrefField(props: {
  pref: ipc.SettingsPref
  value: PrefValue
  cleared: boolean
  onChange: (v: PrefValue) => void
  onClear: () => void
}) {
  const { pref: p, value, cleared, onChange, onClear } = props
  let input: React.ReactNode
  if (p.type === 'checkbox') {
    input = <input type="checkbox" checked={value === true} onChange={(e) => onChange(e.target.checked)} />
  } else if (p.type === 'dropdown') {
    input = (
      <select value={String(value)} onChange={(e) => onChange(e.target.value)}>
        {p.options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.title}
          </option>
        ))}
      </select>
    )
  } else if (p.secret) {
    input = (
      <span className="secret-input">
        <input
          type="password"
          value={String(value)}
          autoComplete="off"
          spellCheck={false}
          placeholder={p.isSet && !cleared ? 'Saved in Keychain. Type to replace.' : (p.placeholder ?? '')}
          onChange={(e) => onChange(e.target.value)}
        />
        {p.isSet && !cleared && (
          <button type="button" className="btn" onClick={onClear}>
            Clear
          </button>
        )}
      </span>
    )
  } else {
    input = (
      <input
        type="text"
        inputMode={p.type === 'number' ? 'decimal' : undefined}
        value={String(value)}
        placeholder={p.placeholder ?? ''}
        spellCheck={false}
        autoComplete="off"
        onChange={(e) => onChange(e.target.value)}
      />
    )
  }
  return (
    <label className="pref">
      <span className="pref-title">
        {p.title}
        {p.required && <span className="req">*</span>}
      </span>
      <span className="pref-input">
        {input}
        {p.description && <span className="field-info">{p.description}</span>}
      </span>
    </label>
  )
}

/** A button that shows a command's global hotkey and records a new one when clicked. */
function HotkeyButton({ target }: { target: string }) {
  const [hotkey, setHotkey] = useState<string | null>(null)
  const [recording, setRecording] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const load = useCallback(() => {
    void ipc.settingsGet().then((d) => setHotkey(d.commands.find((c) => c.id === target)?.hotkey ?? null))
  }, [target])
  useEffect(load, [load])

  useEffect(() => {
    if (!recording) return
    void ipc.hotkeysSuspend(true)
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault()
      e.stopPropagation()
      const r = recordKey(e, 'global')
      if (r.kind === 'pending') return
      if (r.kind === 'invalid') return setError(r.reason)
      setRecording(false)
      if (r.kind === 'cancel') return
      const next = r.kind === 'global' ? r.text : null
      ipc.settingsSetHotkey(target, next).then(
        () => {
          setError(null)
          load()
        },
        (err) => setError(String(err)),
      )
    }
    window.addEventListener('keydown', onKey, true)
    return () => {
      window.removeEventListener('keydown', onKey, true)
      void ipc.hotkeysSuspend(false)
    }
  }, [recording, target, load])

  return (
    <span className="hotkey-button-wrap">
      {error && <span className="form-error">{error}</span>}
      <button
        className={`kbd-cell btn-kbd${recording ? ' recording' : hotkey ? '' : ' empty-cell'}`}
        onClick={() => {
          setError(null)
          setRecording((r) => !r)
        }}
        title="Click, then press the shortcut. Esc cancels, ⌫ removes it."
      >
        {recording ? 'Press keys…' : hotkey ? formatGlobal(hotkey) : 'Record Hotkey'}
      </button>
    </span>
  )
}
