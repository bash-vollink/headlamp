import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { ExtensionView } from './components/ExtensionView'
import { clearListState } from './lib/listState'
import { Footer } from './components/Footer'
import { SettingsView } from './components/SettingsView'
import { Icon } from './components/Icon'
import * as ipc from './lib/ipc'
import type { ExtSession, ResultRow, ToastEvent } from './lib/ipc'
import { afterNextPaint, epochNow, report } from './lib/perf'
import { formatGlobal, matchesShortcut } from './lib/keys'
import { useKeymap } from './lib/keymap'

/** Inline answers (math, conversions, distances) get a larger row. */
const ANSWER_KINDS = new Set(['Calculator', 'Conversion', 'Distance'])

export default function App() {
  const [session, setSession] = useState<ExtSession | null>(null)
  const [settingsOpen, setSettingsOpen] = useState(false)
  const [toast, setToast] = useState<ToastEvent | null>(null)
  const toastTimer = useRef<number | undefined>(undefined)

  const showToast = useCallback((t: ToastEvent) => {
    setToast(t)
    window.clearTimeout(toastTimer.current)
    const ms = t.style === 'loading' ? 15000 : t.style === 'failure' ? 6000 : 3000
    toastTimer.current = window.setTimeout(() => setToast(null), ms)
  }, [])

  useEffect(() => {
    const subs = [
      ipc.onExtSession((s) => {
        if (!s) clearListState()
        setSession(s)
      }),
      ipc.onExtToast(showToast),
      ipc.onHidden(() => {
        void ipc.extEnd()
        setSession(null)
        setSettingsOpen(false)
      }),
      ipc.onSettingsOpen(() => setSettingsOpen(true)),
    ]
    return () => subs.forEach((p) => void p.then((un) => un()))
  }, [showToast])

  if (settingsOpen) {
    return <SettingsView toast={toast} onClose={() => setSettingsOpen(false)} />
  }
  if (session) {
    return <ExtensionView key={`${session.sessionId}:${session.nav}`} session={session} toast={toast} onToast={showToast} />
  }
  return <RootSearch toast={toast} />
}

function RootSearch({ toast }: { toast: ToastEvent | null }) {
  const [query, setQuery] = useState('')
  const [results, setResults] = useState<ResultRow[]>([])
  const [selected, setSelected] = useState(0)
  const inputRef = useRef<HTMLInputElement>(null)
  const listRef = useRef<HTMLDivElement>(null)
  // Latest request wins; stale responses are dropped.
  const seq = useRef(0)
  // performance.now() timestamp of the keystroke whose results are pending paint.
  const pendingKeyAt = useRef<number | null>(null)

  // Current query for async refreshes (set where the query changes).
  const queryRef = useRef('')
  const keymap = useKeymap()

  const runSearch = useCallback(async (q: string, keyAt: number | null, keepSelection?: boolean) => {
    const mine = ++seq.current
    const t0 = performance.now()
    const res = await ipc.search(q)
    if (keyAt != null) report('search_ipc_ms', performance.now() - t0)
    if (mine !== seq.current) return
    pendingKeyAt.current = keyAt
    setResults(res.results)
    setSelected((s) => (keepSelection ? s : 0))
  }, [])

  // Report keystroke → painted results once React commits them.
  useLayoutEffect(() => {
    const keyAt = pendingKeyAt.current
    if (keyAt == null) return
    pendingKeyAt.current = null
    afterNextPaint(() => report('key_to_results_ms', performance.now() - keyAt))
  }, [results])

  const reset = useCallback(() => {
    queryRef.current = ''
    setQuery('')
    void runSearch('', null)
  }, [runSearch])

  useEffect(() => {
    void runSearch('', null)
    const subs = [
      ipc.onShown(({ triggeredAt, bench }) => {
        report('hotkey_to_js_ms', epochNow() - triggeredAt)
        inputRef.current?.focus()
        afterNextPaint(() => report('hotkey_to_paint_ms', epochNow() - triggeredAt))
        if (bench) void benchTyping(inputRef.current)
      }),
      // Reset while hidden so the next show starts clean with no flash of old state.
      ipc.onHidden(reset),
      // An async answer (distance) arrived: search again, keeping the selection.
      ipc.onSearchRefresh(() => {
        void runSearch(queryRef.current, null, true)
      }),
    ]
    return () => subs.forEach((p) => void p.then((un) => un()))
  }, [runSearch, reset])

  // Keep the selected row visible.
  useEffect(() => {
    const el = listRef.current?.children[selected] as HTMLElement | undefined
    el?.scrollIntoView({ block: 'nearest' })
  }, [selected])

  const launch = useCallback(async (row: ResultRow | undefined) => {
    if (!row) return
    try {
      await ipc.activate(row.id)
    } catch (e) {
      console.error('activate failed', e)
    }
  }, [])

  // Coming back from an extension view: focus the search box.
  useEffect(() => {
    inputRef.current?.focus()
  }, [])

  const onKeyDown = (e: React.KeyboardEvent) => {
    const n = results.length
    const move = (d: number) => {
      e.preventDefault()
      if (n) setSelected((s) => (s + d + n) % n)
    }
    if (e.key === 'ArrowDown' || matchesShortcut(e, keymap.next)) move(1)
    else if (e.key === 'ArrowUp' || matchesShortcut(e, keymap.previous)) move(-1)
    else if (matchesShortcut(e, keymap.settings)) {
      e.preventDefault()
      void ipc.activate('settings:open')
    }
    else if (e.key === 'Enter') {
      e.preventDefault()
      void launch(results[selected])
    } else if (e.key === 'Escape') {
      e.preventDefault()
      void ipc.hide()
    }
  }

  return (
    <div className="launcher" onKeyDown={onKeyDown}>
      <input
        ref={inputRef}
        className="search"
        value={query}
        placeholder="Search apps and commands…"
        autoFocus
        spellCheck={false}
        autoCorrect="off"
        autoCapitalize="off"
        autoComplete="off"
        onChange={(e) => {
          setQuery(e.target.value)
          queryRef.current = e.target.value
          void runSearch(e.target.value, e.nativeEvent.timeStamp)
        }}
      />
      <div className="list" ref={listRef} role="listbox">
        {results.map((r, i) => (
          <Row
            key={r.id}
            row={r}
            active={i === selected}
            onHover={() => setSelected(i)}
            onClick={() => void launch(r)}
          />
        ))}
        {results.length === 0 && query && <div className="empty">No results</div>}
      </div>
      <Footer left="Headlamp" toast={toast} primary={primaryLabel(results[selected])} />
    </div>
  )
}

function primaryLabel(row: ResultRow | undefined): string | undefined {
  if (!row) return undefined
  if (ANSWER_KINDS.has(row.kind)) return row.id.startsWith('answer:copy:') ? 'Copy Answer' : undefined
  return row.kind === 'Application' ? 'Open' : 'Run'
}

function Row(props: { row: ResultRow; active: boolean; onHover: () => void; onClick: () => void }) {
  const { row, active } = props
  if (ANSWER_KINDS.has(row.kind)) {
    // Answer card: the question on the left, the answer large on the right.
    return (
      <div
        className={`row answer${active ? ' active' : ''}`}
        role="option"
        aria-selected={active}
        onMouseMove={active ? undefined : props.onHover}
        onClick={props.onClick}
      >
        <Icon src={row.icon} />
        <span className="answer-body">
          <span className="answer-value">{row.title}</span>
          {row.subtitle && <span className="answer-question">{row.subtitle}</span>}
        </span>
        <span className="kind">{row.kind}</span>
      </div>
    )
  }
  return (
    <div
      className={active ? 'row active' : 'row'}
      role="option"
      aria-selected={active}
      onMouseMove={active ? undefined : props.onHover}
      onClick={props.onClick}
    >
      <Icon src={row.icon} />
      <span className="title">
        <Highlighted text={row.title} indices={row.highlights} />
      </span>
      {row.subtitle && <span className="subtitle">{row.subtitle}</span>}
      {row.hotkey && <span className="row-hotkey">{formatGlobal(row.hotkey)}</span>}
      <span className="kind">{row.kind}</span>
    </div>
  )
}

function Highlighted({ text, indices }: { text: string; indices: number[] }) {
  if (!indices.length) return <>{text}</>
  const set = new Set(indices)
  const chars = Array.from(text)
  const parts: React.ReactNode[] = []
  let buf = ''
  let on = false
  const flush = (k: number) => {
    if (buf) parts.push(on ? <mark key={k}>{buf}</mark> : buf)
    buf = ''
  }
  chars.forEach((c, i) => {
    const hit = set.has(i)
    if (hit !== on) {
      flush(i)
      on = hit
    }
    buf += c
  })
  flush(chars.length)
  return <>{parts}</>
}

// Bench mode (HEADLAMP_BENCH): type test queries through real input events so
// the same measurement path as a human keystroke is exercised.
async function benchTyping(input: HTMLInputElement | null) {
  if (!input) return
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!
  const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
  const type = (v: string) => {
    setter.call(input, v)
    input.dispatchEvent(new Event('input', { bubbles: true }))
  }
  await sleep(60)
  for (const v of ['t', 'te', 'ter', 'term', 'ter', 'te', 't', '', 's', 'sa', 'saf']) {
    type(v)
    await sleep(70)
  }
}
