// Renders the top view of the current extension session (list / detail / form
// / error) and turns keys into actions. State that must survive re-renders of
// the same view (search text, selection) lives here; it resets when `nav`
// changes because the parent keys this component by `${sessionId}:${nav}`.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import * as ipc from '../lib/ipc'
import type { Action, ChatView, DetailView, ExtSession, FormView, ListItem, ListView, OutputView, ToastEvent } from '../lib/ipc'
import { fuzzyFilter } from '../lib/fuzzy'
import { extIcon } from '../lib/icons'
import { formatShortcut, matchesShortcut } from '../lib/keys'
import { key } from '../lib/keymap'
import { listState } from '../lib/listState'
import { renderMarkdown } from '../lib/markdown'
import { ActionsMenu, type MenuAction } from './ActionsMenu'
import { Footer } from './Footer'
import { Icon } from './Icon'
import { Spans } from './Spans'

type FormValues = Record<string, string | boolean>

export function ExtensionView(props: { session: ExtSession; toast: ToastEvent | null; onToast: (t: ToastEvent) => void }) {
  const { session, toast, onToast } = props
  const { view, error } = session
  const [busy, setBusy] = useState(false)
  const [menuOpen, setMenuOpen] = useState(false)
  const menuKeys = useRef<((e: React.KeyboardEvent) => boolean) | null>(null)
  const rootRef = useRef<HTMLDivElement>(null)

  const run = useCallback(
    async (a: MenuAction, formValues?: FormValues) => {
      setMenuOpen(false)
      setBusy(true)
      try {
        await ipc.extAction(session.sessionId, a.action.id, a.itemId, formValues)
      } catch (e) {
        onToast({ style: 'failure', title: `${a.action.title} failed`, message: String(e), source: session.extensionName })
      } finally {
        setBusy(false)
      }
    },
    [session.sessionId, session.extensionName, onToast],
  )

  // Actions for the current context, set by the body component.
  const [ctxActions, setCtxActions] = useState<MenuAction[]>([])
  const formValuesRef = useRef<() => FormValues | undefined>(() => undefined)

  const pop = useCallback(() => {
    void ipc.extPop(session.sessionId)
  }, [session.sessionId])

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault()
      const stop = view?.type === 'chat' && view.streaming ? view.actions.find((a) => a.id === 'stop') : undefined
      if (menuOpen) setMenuOpen(false)
      else if (stop) void run({ action: stop })
      else pop()
      return
    }
    if (matchesShortcut(e, key('settings'))) {
      e.preventDefault()
      void ipc.activate('settings:open')
      return
    }
    if (matchesShortcut(e, key('actions-menu'))) {
      e.preventDefault()
      if (ctxActions.length) setMenuOpen((o) => !o)
      return
    }
    if (menuOpen) {
      if (menuKeys.current?.(e)) e.preventDefault()
      return
    }
    if (error) {
      if (e.key === 'Enter' && error.logPath) void ipc.extOpenLog(error.logPath)
      else if (matchesShortcut(e, key('retry'))) void ipc.extRetry(session.sessionId)
      else return
      e.preventDefault()
      return
    }
    for (const a of ctxActions) {
      if (a.action.shortcut && matchesShortcut(e, a.action.shortcut)) {
        e.preventDefault()
        void run(a, formValuesRef.current())
        return
      }
    }
  }

  // Keep keyboard focus inside the panel when the view changes.
  useEffect(() => {
    const el = rootRef.current
    if (el && !el.contains(document.activeElement)) el.focus()
  }, [view?.type])

  const viewTitle = view?.title ?? session.commandTitle
  const title = viewTitle === session.extensionName ? viewTitle : `${session.extensionName} › ${viewTitle}`
  const loading = busy || session.loading || !!view?.isLoading

  let body: React.ReactNode
  if (error) {
    body = <ErrorBody error={error} />
  } else if (!view) {
    body = <div className="empty">Starting {session.extensionName}…</div>
  } else if (view.type === 'list') {
    body = <ListBody key="list" session={session} view={view} onRun={run} setActions={setCtxActions} />
  } else if (view.type === 'chat') {
    body = <ChatBody view={view} setActions={setCtxActions} onRun={run} valuesRef={formValuesRef} />
  } else if (view.type === 'output') {
    body = <OutputBody view={view} setActions={setCtxActions} onRun={run} />
  } else if (view.type === 'detail') {
    body = <DetailBody view={view} setActions={setCtxActions} onRun={run} />
  } else {
    body = <FormBody view={view} setActions={setCtxActions} onRun={run} valuesRef={formValuesRef} />
  }

  const primary = error ? (error.logPath ? 'Open Log' : undefined) : ctxActions[0]?.action.title
  return (
    <div className="launcher" ref={rootRef} tabIndex={-1} onKeyDown={onKeyDown}>
      {view?.type !== 'list' && (
        <div className="view-header">
          <button className="back" onClick={pop} title="Back (Esc)">
            ←
          </button>
          <span className="view-title">{view?.title ?? session.commandTitle}</span>
          {(view?.type === 'chat' || view?.type === 'output') && view.subtitle && (
            <span className={`view-subtitle${view.type === 'output' && view.failed ? ' failed' : ''}`}>{view.subtitle}</span>
          )}
        </div>
      )}
      <div className={`progress${loading ? ' on' : ''}`} />
      {body}
      {menuOpen && (
        <ActionsMenu
          actions={ctxActions}
          extensionId={session.extensionId}
          onRun={(a) => void run(a, formValuesRef.current())}
          register={(h) => (menuKeys.current = h)}
        />
      )}
      <Footer
        left={title}
        toast={toast}
        primary={primary}
        hasActions={!error && ctxActions.length > 1}
        actionsKey={formatShortcut(key('actions-menu') ?? { key: 'k', modifiers: ['cmd'] })}
        extra={error?.canRetry ? (<><span className="hint-label">Retry</span> <kbd>{formatShortcut(key('retry') ?? { key: 'r', modifiers: ['cmd'] })}</kbd><span className="sep" /></>) : undefined}
      />
    </div>
  )
}

function ErrorBody({ error }: { error: NonNullable<ExtSession['error']> }) {
  return (
    <div className="detail error-view">
      <h2>⚠️ {error.title}</h2>
      <pre>{error.message}</pre>
      {error.logPath && <p className="muted">Log: {error.logPath}</p>}
    </div>
  )
}

function ListBody(props: {
  session: ExtSession
  view: ListView
  onRun: (a: MenuAction) => void
  setActions: (a: MenuAction[]) => void
}) {
  const { session, view, onRun, setActions } = props
  const stateKey = `${session.sessionId}:${session.depth}`
  const saved = listState.get(stateKey)
  const [query, setQuery] = useState(saved?.query ?? view.searchText ?? '')
  const [selected, setSelected] = useState(saved?.selected ?? 0)
  useEffect(() => {
    listState.set(stateKey, { query, selected })
  }, [stateKey, query, selected])
  const listRef = useRef<HTMLDivElement>(null)
  const inputRef = useRef<HTMLInputElement>(null)
  const hostFilter = (view.filtering ?? 'host') === 'host'

  const visible = useMemo(
    () =>
      hostFilter
        ? fuzzyFilter(view.items, query, (it) => [it.title, it.subtitle, ...(it.keywords ?? [])])
        : view.items,
    [view.items, query, hostFilter],
  )
  const grouped = !query.trim() || !hostFilter
  const sel = Math.min(selected, Math.max(visible.length - 1, 0))
  const current: ListItem | undefined = visible[sel]

  useEffect(() => {
    const acts: MenuAction[] = [
      ...(current?.actions ?? []).map((action) => ({ action, itemId: current!.id })),
      ...(view.actions ?? []).map((action) => ({ action })),
    ]
    setActions(acts)
  }, [current, view.actions, setActions])

  useEffect(() => {
    inputRef.current?.focus()
  }, [])
  useEffect(() => {
    listRef.current?.querySelector('.row.active')?.scrollIntoView({ block: 'nearest' })
  }, [sel])

  const onKeyDown = (e: React.KeyboardEvent) => {
    const n = visible.length
    if (e.key === 'ArrowDown' || matchesShortcut(e, key('next'))) {
      e.preventDefault()
      if (n) setSelected((sel + 1) % n)
    } else if (e.key === 'ArrowUp' || matchesShortcut(e, key('previous'))) {
      e.preventDefault()
      if (n) setSelected((sel - 1 + n) % n)
    } else if (e.key === 'Enter' && !e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey) {
      e.preventDefault()
      const a = current?.actions?.[0] ? { action: current.actions[0], itemId: current.id } : view.actions?.[0] ? { action: view.actions[0] } : null
      if (a) onRun(a)
    }
  }

  // Section headers: shown on the first item of each section (unsorted lists only).
  const headers = visible.map((it, i) =>
    grouped && it.section && (i === 0 || visible[i - 1].section !== it.section) ? it.section : null,
  )
  return (
    <>
      <input
        ref={inputRef}
        className="search"
        value={query}
        placeholder={view.searchBarPlaceholder ?? `Search ${view.title ?? session.commandTitle}…`}
        spellCheck={false}
        autoCorrect="off"
        autoCapitalize="off"
        autoComplete="off"
        onKeyDown={onKeyDown}
        onChange={(e) => {
          setQuery(e.target.value)
          setSelected(0)
          if (!hostFilter) void ipc.extQuery(session.sessionId, e.target.value)
        }}
      />
      <div className={view.isShowingDetail ? 'split' : 'split-off'}>
      <div className="list" ref={listRef} role="listbox">
        {visible.map((it, i) => {
          const header = headers[i]
          return (
            <div key={it.id}>
              {header && <div className="section">{header}</div>}
              <div
                className={i === sel ? 'row active' : 'row'}
                role="option"
                aria-selected={i === sel}
                onMouseMove={i === sel ? undefined : () => setSelected(i)}
                onClick={() => it.actions?.[0] && onRun({ action: it.actions[0], itemId: it.id })}
              >
                <Icon src={extIcon(session.extensionId, it.icon)} size={24} />
                <span className="title">{it.title}</span>
                {it.subtitle && <span className="subtitle">{it.subtitle}</span>}
                <span className="accessories">
                  {(it.accessories ?? []).map((a, j) => (
                    <span key={j} className={a.tag ? 'tag' : 'acc'} title={a.tooltip}>
                      {a.icon && <Icon src={extIcon(session.extensionId, a.icon)} size={14} />}
                      {a.tag ?? a.text}
                    </span>
                  ))}
                </span>
              </div>
            </div>
          )
        })}
        {visible.length === 0 && !view.isLoading && (
          <div className="empty">
            <div className="empty-title">{view.emptyView?.title ?? (query ? 'No results' : 'Nothing here')}</div>
            {view.emptyView?.description && <div className="muted">{view.emptyView.description}</div>}
          </div>
        )}
      </div>
      {view.isShowingDetail && <ItemPreview item={current} />}
      </div>
    </>
  )
}

function ItemPreview({ item }: { item: ListItem | undefined }) {
  const md = item?.detail?.markdown ?? ''
  const html = useMemo(() => renderMarkdown(md), [md])
  if (!item?.detail) return <div className="preview preview-empty" />
  return (
    <div className="preview">
      {md && <div className="markdown" onClick={(e) => (e.target as HTMLElement).closest('a') && e.preventDefault()} dangerouslySetInnerHTML={{ __html: html }} />}
      {item.detail.metadata && item.detail.metadata.length > 0 && (
        <dl className="metadata">
          {item.detail.metadata.map((m, i) => (
            <div key={i}>
              <dt>{m.label}</dt>
              <dd>{m.value}</dd>
            </div>
          ))}
        </dl>
      )}
    </div>
  )
}

function DetailBody(props: { view: DetailView; setActions: (a: MenuAction[]) => void; onRun: (a: MenuAction) => void }) {
  const { view, setActions, onRun } = props
  const html = useMemo(() => renderMarkdown(view.markdown), [view.markdown])
  useEffect(() => setActions((view.actions ?? []).map((action) => ({ action }))), [view.actions, setActions])
  return (
    <div
      className="detail"
      tabIndex={0}
      onKeyDown={(e) => {
        if (e.key === 'Enter' && !e.metaKey && view.actions?.[0]) {
          e.preventDefault()
          onRun({ action: view.actions[0] })
        }
      }}
      ref={(el) => el?.focus()}
    >
      {/* Links would navigate the panel away; ignore clicks on them. */}
      <div className="markdown" onClick={(e) => (e.target as HTMLElement).closest('a') && e.preventDefault()} dangerouslySetInnerHTML={{ __html: html }} />
      {view.metadata && view.metadata.length > 0 && (
        <dl className="metadata">
          {view.metadata.map((m, i) => (
            <div key={i}>
              <dt>{m.label}</dt>
              <dd>{m.value}</dd>
            </div>
          ))}
        </dl>
      )}
    </div>
  )
}

/** Output of a fullOutput script, terminal style, following the end while it runs. */
function OutputBody(props: { view: OutputView; setActions: (a: MenuAction[]) => void; onRun: (a: MenuAction) => void }) {
  const { view, setActions, onRun } = props
  const ref = useRef<HTMLDivElement>(null)
  const stick = useRef(true)
  useEffect(() => setActions(view.actions.map((action) => ({ action }))), [view.actions, setActions])
  useEffect(() => {
    ref.current?.focus()
  }, [])
  // Follow new output unless the user scrolled up; a finished script opens at the top.
  useEffect(() => {
    const el = ref.current
    if (el && stick.current && view.isLoading) el.scrollTop = el.scrollHeight
  }, [view.output, view.isLoading])
  return (
    <div
      className="detail output"
      tabIndex={0}
      ref={ref}
      onScroll={(e) => {
        const el = e.currentTarget
        stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40
      }}
      onKeyDown={(e) => {
        if (e.key === 'Enter' && !e.metaKey && view.actions[0]) {
          e.preventDefault()
          onRun({ action: view.actions[0] })
        }
      }}
    >
      {view.truncated && <p className="muted">Only the end is shown. Copy Output copies more.</p>}
      {view.output.length > 0 && (
        <pre>
          <Spans spans={view.output} />
        </pre>
      )}
      {view.error && <p className="form-error">{view.error}</p>}
      {!view.isLoading && !view.error && view.output.length === 0 && <p className="muted">The script didn't print anything.</p>}
    </div>
  )
}

function initialValues(view: FormView): FormValues {
  const v: FormValues = {}
  for (const f of view.fields) {
    if (f.type === 'checkbox') v[f.id] = typeof f.value === 'boolean' ? f.value : false
    else if (f.type === 'dropdown') v[f.id] = typeof f.value === 'string' ? f.value : (f.options?.[0]?.value ?? '')
    else v[f.id] = typeof f.value === 'string' ? f.value : ''
  }
  return v
}

function FormBody(props: {
  view: FormView
  setActions: (a: MenuAction[]) => void
  onRun: (a: MenuAction, values?: FormValues) => void
  valuesRef: React.MutableRefObject<() => FormValues | undefined>
}) {
  const { view, setActions, onRun, valuesRef } = props
  // Re-rendering a form resets its values to the ones the extension sends.
  const [values, setValues] = useState<FormValues>(() => initialValues(view))
  const [missing, setMissing] = useState<string | null>(null)
  const [prevView, setPrevView] = useState(view)
  if (view !== prevView) {
    setPrevView(view)
    setValues(initialValues(view))
    setMissing(null)
  }
  const firstRef = useRef<HTMLElement | null>(null)
  useEffect(() => {
    firstRef.current?.focus()
  }, [view])
  useEffect(() => setActions(view.actions.map((action) => ({ action }))), [view.actions, setActions])
  useEffect(() => {
    valuesRef.current = () => values
  }, [values, valuesRef])

  const submit = () => {
    const empty = view.fields.find((f) => f.required && f.type !== 'checkbox' && !String(values[f.id] ?? '').trim())
    if (empty) {
      setMissing(`${empty.title} is required`)
      return
    }
    onRun({ action: view.actions[0] }, values)
  }
  const set = (id: string, v: string | boolean) => setValues((old) => ({ ...old, [id]: v }))

  return (
    <form
      className="form"
      onSubmit={(e) => {
        e.preventDefault()
        submit()
      }}
      onKeyDown={(e) => {
        const isTextarea = (e.target as HTMLElement).tagName === 'TEXTAREA'
        if (e.key === 'Enter' && (e.metaKey || !isTextarea) && !e.shiftKey) {
          e.preventDefault()
          submit()
        }
      }}
    >
      {view.description && <p className="form-desc">{view.description}</p>}
      {(view.error || missing) && <p className="form-error">{missing ?? view.error}</p>}
      {view.fields.map((f, i) => {
        const ref =
          i === 0
            ? (el: HTMLElement | null) => {
                firstRef.current = el
              }
            : undefined
        return (
          <label key={f.id} className={`field field-${f.type}`}>
            <span className="field-title">
              {f.title}
              {f.required && <span className="req">*</span>}
            </span>
            <span className="field-input">
              {f.type === 'textarea' ? (
                <textarea ref={ref} value={String(values[f.id] ?? '')} placeholder={f.placeholder} rows={4} onChange={(e) => set(f.id, e.target.value)} />
              ) : f.type === 'dropdown' ? (
                <select ref={ref} value={String(values[f.id] ?? '')} onChange={(e) => set(f.id, e.target.value)}>
                  {(f.options ?? []).map((o) => (
                    <option key={o.value} value={o.value}>
                      {o.title}
                    </option>
                  ))}
                </select>
              ) : f.type === 'checkbox' ? (
                <input ref={ref} type="checkbox" checked={values[f.id] === true} onChange={(e) => set(f.id, e.target.checked)} />
              ) : (
                <input
                  ref={ref}
                  type={f.type === 'password' ? 'password' : 'text'}
                  value={String(values[f.id] ?? '')}
                  placeholder={f.placeholder}
                  spellCheck={false}
                  autoComplete="off"
                  onChange={(e) => set(f.id, e.target.value)}
                />
              )}
              {f.info && <span className="field-info">{f.info}</span>}
            </span>
          </label>
        )
      })}
    </form>
  )
}

function ChatBody(props: {
  view: ChatView
  setActions: (a: MenuAction[]) => void
  onRun: (a: MenuAction, values?: FormValues) => void
  valuesRef: React.MutableRefObject<() => FormValues | undefined>
}) {
  const { view, setActions, onRun, valuesRef } = props
  const [text, setText] = useState('')
  const scrollRef = useRef<HTMLDivElement>(null)
  const inputRef = useRef<HTMLTextAreaElement>(null)
  const stick = useRef(true)

  useEffect(() => setActions(view.actions.map((action) => ({ action }))), [view.actions, setActions])
  useEffect(() => {
    valuesRef.current = () => ({ text })
  }, [text, valuesRef])
  useEffect(() => {
    inputRef.current?.focus()
  }, [])
  // Follow the stream unless the user scrolled up.
  useEffect(() => {
    const el = scrollRef.current
    if (el && stick.current) el.scrollTop = el.scrollHeight
  }, [view.messages, view.error])

  const send = () => {
    const send = view.actions.find((a) => a.id === 'send')
    if (!send || !text.trim() || view.streaming) return
    onRun({ action: send }, { text })
    setText('')
    stick.current = true
  }

  const onClick = (e: React.MouseEvent) => {
    const t = e.target as HTMLElement
    if (t.closest('a')) e.preventDefault()
    const btn = t.closest('.copy-code')
    if (btn) {
      e.preventDefault()
      const code = btn.parentElement?.querySelector('code')?.textContent ?? ''
      void ipc.copyText(code).then(() => {
        btn.textContent = 'Copied'
        window.setTimeout(() => (btn.textContent = 'Copy'), 1200)
      })
    }
  }

  return (
    <div className="chat">
      <div
        className="chat-messages"
        ref={scrollRef}
        onClick={onClick}
        onScroll={(e) => {
          const el = e.currentTarget
          stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40
        }}
      >
        {view.messages.length === 0 && <div className="empty muted">Ask anything. ⌘M changes the model, ⌘Y opens saved chats.</div>}
        {view.messages
          .filter((m) => m.role !== 'system')
          .map((m, i) => (
            <ChatBubble key={i} role={m.role} content={m.content} streaming={!!m.streaming} />
          ))}
        {view.error && <div className="chat-error">⚠️ {view.error}</div>}
      </div>
      <textarea
        ref={inputRef}
        className="chat-input"
        value={text}
        rows={2}
        placeholder={view.placeholder ?? 'Message…'}
        spellCheck={false}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && !e.shiftKey && !e.metaKey && !e.ctrlKey && !e.altKey) {
            e.preventDefault()
            send()
          }
        }}
      />
    </div>
  )
}

function ChatBubble({ role, content, streaming }: { role: string; content: string; streaming: boolean }) {
  const html = useMemo(
    () => (role === 'assistant' ? renderMarkdown(content).replace(/<pre>/g, '<pre><button class="copy-code" type="button">Copy</button>') : ''),
    [role, content],
  )
  if (role === 'user') return <div className="bubble user">{content}</div>
  return (
    <div className={`bubble assistant${streaming ? ' streaming' : ''}`}>
      {content ? <div className="markdown" dangerouslySetInnerHTML={{ __html: html }} /> : <span className="muted">Thinking…</span>}
    </div>
  )
}

export type { Action }
