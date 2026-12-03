import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import * as ipc from './lib/ipc'
import type { ResultRow } from './lib/ipc'
import { afterNextPaint, epochNow, report } from './lib/perf'

export default function App() {
  const [query, setQuery] = useState('')
  const [results, setResults] = useState<ResultRow[]>([])
  const [selected, setSelected] = useState(0)
  const inputRef = useRef<HTMLInputElement>(null)
  const listRef = useRef<HTMLDivElement>(null)
  // Latest request wins; stale responses are dropped.
  const seq = useRef(0)
  // performance.now() timestamp of the keystroke whose results are pending paint.
  const pendingKeyAt = useRef<number | null>(null)

  const runSearch = useCallback(async (q: string, keyAt: number | null) => {
    const mine = ++seq.current
    const t0 = performance.now()
    const res = await ipc.search(q)
    if (keyAt != null) report('search_ipc_ms', performance.now() - t0)
    if (mine !== seq.current) return
    pendingKeyAt.current = keyAt
    setResults(res.results)
    setSelected(0)
  }, [])

  // Report keystroke → painted results once React commits them.
  useLayoutEffect(() => {
    const keyAt = pendingKeyAt.current
    if (keyAt == null) return
    pendingKeyAt.current = null
    afterNextPaint(() => report('key_to_results_ms', performance.now() - keyAt))
  }, [results])

  const reset = useCallback(() => {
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
    ]
    return () => subs.forEach((p) => void p.then((un) => un()))
  }, [runSearch, reset])

  // Keep the selected row visible.
  useEffect(() => {
    const el = listRef.current?.children[selected] as HTMLElement | undefined
    el?.scrollIntoView({ block: 'nearest' })
  }, [selected])

  const launch = useCallback(
    async (row: ResultRow | undefined) => {
      if (!row) return
      try {
        await ipc.activate(row.id)
      } catch (e) {
        console.error('activate failed', e)
      }
    },
    [],
  )

  const onKeyDown = (e: React.KeyboardEvent) => {
    const n = results.length
    const move = (d: number) => {
      e.preventDefault()
      if (n) setSelected((s) => (s + d + n) % n)
    }
    if (e.key === 'ArrowDown' || (e.ctrlKey && e.key === 'n')) move(1)
    else if (e.key === 'ArrowUp' || (e.ctrlKey && e.key === 'p')) move(-1)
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
        placeholder="Search apps…"
        autoFocus
        spellCheck={false}
        autoCorrect="off"
        autoCapitalize="off"
        autoComplete="off"
        onChange={(e) => {
          setQuery(e.target.value)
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
      <footer className="footer">
        <span className="brand">Headlamp</span>
        <span className="hints">
          <kbd>↵</kbd> Open <kbd>↑</kbd>
          <kbd>↓</kbd> Navigate <kbd>esc</kbd> Close
        </span>
      </footer>
    </div>
  )
}

function Row(props: { row: ResultRow; active: boolean; onHover: () => void; onClick: () => void }) {
  const { row, active } = props
  return (
    <div
      className={active ? 'row active' : 'row'}
      role="option"
      aria-selected={active}
      onMouseMove={active ? undefined : props.onHover}
      onClick={props.onClick}
    >
      {row.icon ? (
        <img className="icon" src={row.icon} alt="" width={32} height={32} loading="lazy" decoding="async" />
      ) : (
        <span className="icon" />
      )}
      <span className="title">
        <Highlighted text={row.title} indices={row.highlights} />
      </span>
      {row.subtitle && <span className="subtitle">{row.subtitle}</span>}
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
