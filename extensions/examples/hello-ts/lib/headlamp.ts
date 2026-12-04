// Headlamp extension SDK for TypeScript / JavaScript (optional).
//
// Copy this file and protocol.ts into your extension (e.g. lib/) and run it
// with Node 22.18+ (`node index.ts`, no build step: only erasable TS syntax).
// The SDK speaks newline-delimited JSON-RPC 2.0 on stdin/stdout. Don't write
// to stdout yourself: console.log is redirected to stderr (your log file).
//
//   import { run } from './lib/headlamp.ts'
//   run({
//     commands: {
//       async hello(ctx) {
//         ctx.render({ type: 'list', items: [{ id: 'a', title: 'Hi',
//           actions: [{ id: 'copy', title: 'Copy', onAction: () => ctx.copy('Hi') }] }] })
//       },
//     },
//   })
//
// Docs: docs/extensions/ in the Headlamp repo.

import { createInterface } from 'node:readline'
import type {
  Action,
  ActionRunParams,
  DetailView,
  FormView,
  InitializeParams,
  ListItem,
  ListView,
  ToastStyle,
  View,
} from './protocol.ts'

export type * from './protocol.ts'

/** Event passed to action handlers. */
export interface ActionEvent extends ActionRunParams {
  signal: AbortSignal
}

/** An action with an optional inline handler (stripped before sending). */
export type SdkAction = Action & { onAction?: (ev: ActionEvent) => unknown | Promise<unknown> }
export type SdkListItem = Omit<ListItem, 'actions'> & { actions?: SdkAction[] }
export type SdkListView = Omit<ListView, 'items' | 'actions'> & { items: SdkListItem[]; actions?: SdkAction[] }
export type SdkDetailView = Omit<DetailView, 'actions'> & { actions?: SdkAction[] }
export type SdkFormView = Omit<FormView, 'actions'> & { actions: SdkAction[] }
export type SdkView = SdkListView | SdkDetailView | SdkFormView

export interface Context {
  /** Preference values from initialize (defaults applied, secrets included). */
  preferences: Record<string, string | number | boolean>
  /** A folder you may write to. */
  supportPath: string
  /** Replace the current view. */
  render(view: SdkView): void
  /** Push a view (Esc goes back). */
  push(view: SdkView): void
  pop(): void
  toast(title: string, opts?: { style?: ToastStyle; message?: string }): void
  closePanel(): void
  copy(text: string, opts?: { concealed?: boolean; clearAfterMs?: number }): Promise<void>
  paste(text: string, opts?: { concealed?: boolean; clearAfterMs?: number }): Promise<void>
  /** Open a URL or file. `options.background`: don't bring the app forward (`open -g`). */
  open(target: string, application?: string, options?: { background?: boolean }): Promise<void>
  storage: {
    get<T = unknown>(key: string): Promise<T | null>
    set(key: string, value: unknown): Promise<void>
    delete(key: string): Promise<void>
  }
  secrets: {
    get(key: string): Promise<string | null>
    set(key: string, value: string): Promise<void>
    delete(key: string): Promise<void>
  }
  /** Write to your log file (stderr). Never log secrets. */
  log(...args: unknown[]): void
}

export interface ExtensionDefinition {
  /** Command id (from headlamp.json) → handler. */
  commands: Record<string, (ctx: Context, args: Record<string, unknown>, signal: AbortSignal) => unknown | Promise<unknown>>
  onInitialize?(ctx: Context): unknown | Promise<unknown>
  /** Live search: called for list views with filtering: "extension". */
  onQuery?(ctx: Context, query: string, viewId?: string): unknown | Promise<unknown>
  /** Fallback for actions without an inline onAction. */
  onAction?(ctx: Context, ev: ActionEvent): unknown | Promise<unknown>
  onViewPopped?(ctx: Context, viewId?: string): unknown | Promise<unknown>
  /**
   * Every view of your open command is gone: the panel was hidden, the user
   * pressed Esc on the root view, or another command took the panel. Stop
   * timers that re-render, and drop data you kept only for the view.
   */
  onViewClosed?(ctx: Context): unknown | Promise<unknown>
}

export class HeadlampError extends Error {
  code: number
  constructor(code: number, message: string) {
    super(message)
    this.code = code
  }
}

type Json = null | boolean | number | string | Json[] | { [k: string]: Json }
type Handler = (ev: ActionEvent) => unknown | Promise<unknown>

export function run(def: ExtensionDefinition): void {
  // stdout is the protocol channel.
  console.log = (...a: unknown[]) => console.error(...a)
  console.info = console.log

  const send = (msg: object) => process.stdout.write(JSON.stringify({ jsonrpc: '2.0', ...msg }) + '\n')
  const pending = new Map<number, { resolve: (v: any) => void; reject: (e: Error) => void }>()
  const aborts = new Map<number | string, AbortController>()
  let nextId = 1
  // One handler map per pushed view; the top one is current.
  const handlerStack: Map<string, Handler>[] = [new Map()]
  const key = (itemId: string | undefined, actionId: string) => `${itemId ?? ''}\u0000${actionId}`

  const request = <T>(method: string, params: object): Promise<T> =>
    new Promise((resolve, reject) => {
      const id = nextId++
      pending.set(id, { resolve, reject })
      send({ id, method, params })
    })
  const notify = (method: string, params: object = {}) => send({ method, params })

  /** Strip onAction handlers out of a view, recording them in `map`. */
  const strip = (view: SdkView, map: Map<string, Handler>): View => {
    const acts = (actions: SdkAction[] | undefined, itemId?: string) =>
      actions?.map(({ onAction, ...a }) => {
        if (onAction) map.set(key(itemId, a.id), onAction)
        return a
      })
    if (view.type === 'list') {
      return {
        ...view,
        actions: acts(view.actions),
        items: view.items.map((it) => ({ ...it, actions: acts(it.actions, it.id) })),
      } as ListView
    }
    return { ...view, actions: acts(view.actions) } as View
  }

  const ctx: Context = {
    preferences: {},
    supportPath: '',
    render(view) {
      const map = new Map<string, Handler>()
      const v = strip(view, map)
      handlerStack[handlerStack.length - 1] = map
      notify('ui/render', { view: v })
    },
    push(view) {
      const map = new Map<string, Handler>()
      const v = strip(view, map)
      handlerStack.push(map)
      notify('ui/push', { view: v })
    },
    pop() {
      if (handlerStack.length > 1) handlerStack.pop()
      notify('ui/pop')
    },
    toast(title, opts = {}) {
      notify('ui/toast', { title, ...opts })
    },
    closePanel() {
      notify('panel/close')
    },
    copy: (text, opts = {}) => request('clipboard/copy', { text, ...opts }),
    paste: (text, opts = {}) => request('clipboard/paste', { text, ...opts }),
    open: (target, application, options) =>
      request('open', {
        target,
        ...(application ? { application } : {}),
        ...(options?.background ? { background: true } : {}),
      }),
    storage: {
      get: async (k) => (await request<{ value: any }>('storage/get', { key: k })).value,
      set: (k, value) => request('storage/set', { key: k, value }),
      delete: (k) => request('storage/delete', { key: k }),
    },
    secrets: {
      get: async (k) => (await request<{ value: string | null }>('secrets/get', { key: k })).value,
      set: (k, value) => request('secrets/set', { key: k, value }),
      delete: (k) => request('secrets/delete', { key: k }),
    },
    log: (...a) => console.error(...a),
  }

  const reply = async (id: number | string, fn: (signal: AbortSignal) => unknown) => {
    const ac = new AbortController()
    aborts.set(id, ac)
    try {
      await fn(ac.signal)
      send({ id, result: {} })
    } catch (e) {
      const err = e as HeadlampError
      if (!(e instanceof HeadlampError)) console.error(e)
      send({ id, error: { code: err.code ?? -32004, message: err.message ?? String(e) } })
    } finally {
      aborts.delete(id)
    }
  }

  const onMessage = async (msg: any) => {
    // Response to one of our requests.
    if (msg.method === undefined) {
      const p = pending.get(msg.id)
      if (!p) return
      pending.delete(msg.id)
      if (msg.error) p.reject(new HeadlampError(msg.error.code, msg.error.message))
      else p.resolve(msg.result)
      return
    }
    const params = msg.params ?? {}
    switch (msg.method) {
      case 'initialize': {
        const p = params as InitializeParams
        ctx.preferences = p.preferences
        ctx.supportPath = p.supportPath
        try {
          await def.onInitialize?.(ctx)
          send({ id: msg.id, result: {} })
        } catch (e) {
          send({ id: msg.id, error: { code: -32004, message: String((e as Error).message ?? e) } })
        }
        return
      }
      case 'command/run': {
        const fn = def.commands[params.command]
        if (!fn) {
          send({ id: msg.id, error: { code: -32601, message: `unknown command ${params.command}` } })
          return
        }
        handlerStack.length = 1
        handlerStack[0] = new Map()
        return reply(msg.id, (signal) => fn(ctx, params.arguments ?? {}, signal))
      }
      case 'action/run': {
        const p = params as ActionRunParams
        return reply(msg.id, async (signal) => {
          const ev: ActionEvent = { ...p, signal }
          const h = handlerStack[handlerStack.length - 1].get(key(p.itemId, p.actionId))
          if (h) return h(ev)
          if (def.onAction) return def.onAction(ctx, ev)
          throw new HeadlampError(-32601, `no handler for action ${p.actionId}`)
        })
      }
      case 'query/changed':
        return def.onQuery?.(ctx, params.query, params.viewId)
      case 'view/popped':
        if (handlerStack.length > 1) handlerStack.pop()
        return def.onViewPopped?.(ctx, params.viewId)
      case 'view/closed':
        handlerStack.splice(1)
        return def.onViewClosed?.(ctx)
      case 'cancel':
        aborts.get(params.id)?.abort()
        return
      case 'shutdown':
        process.exit(0)
      default:
        if (msg.id !== undefined) send({ id: msg.id, error: { code: -32601, message: `unknown method ${msg.method}` } })
    }
  }

  const rl = createInterface({ input: process.stdin })
  rl.on('line', (line) => {
    if (!line.trim()) return
    let msg: Json
    try {
      msg = JSON.parse(line)
    } catch {
      console.error('headlamp sdk: invalid JSON from host')
      return
    }
    Promise.resolve(onMessage(msg)).catch((e) => console.error(e))
  })
  rl.on('close', () => process.exit(0))
}
