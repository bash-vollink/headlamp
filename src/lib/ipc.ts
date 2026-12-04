// Typed wrappers for the Rust side. Keep in sync with src-tauri/src/commands.rs
// and the events emitted in src-tauri/src/panel.rs.
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

export interface ResultRow {
  /** Global id "<provider>:<item>"; pass back to activate(). */
  id: string
  title: string
  subtitle: string | null
  /** URL the <img> can load (icon://localhost/...). */
  icon: string | null
  kind: string
  /** Code-point indices in `title` that matched the query. */
  highlights: number[]
  score: number
  /** Global hotkey bound to this item, in global-shortcut syntax ("Cmd+Shift+V"). */
  hotkey: string | null
}

export interface SearchResponse {
  results: ResultRow[]
  coreUs: number
}

export type Outcome = 'hide' | 'keepOpen'

export interface ShownPayload {
  /** Epoch ms (fractional) when the hotkey/trigger fired in Rust. */
  triggeredAt: number
  bench: boolean
}

export const search = (query: string) => invoke<SearchResponse>('search', { query })
export const activate = (id: string) => invoke<Outcome>('activate', { id })
export const hide = () => invoke<void>('hide')
export const reportMetric = (name: string, value: number) =>
  invoke<void>('report_metric', { name, value })

export const onShown = (cb: (p: ShownPayload) => void): Promise<UnlistenFn> =>
  listen<ShownPayload>('panel:shown', (e) => cb(e.payload))
export const onHidden = (cb: () => void): Promise<UnlistenFn> => listen('panel:hidden', () => cb())

// ---------------------------------------------------------------- extensions
// View types come from the SDK's protocol.ts, mirroring the JSON Schema.
export type {
  Action,
  DetailView,
  FormField,
  FormView,
  ListItem,
  ListView,
  Shortcut,
  View,
} from '../../extensions/sdk/typescript/protocol.ts'
import type { Action, Shortcut, View } from '../../extensions/sdk/typescript/protocol.ts'

/** Built-in AI chat view (host-only; not part of the extension protocol). */
export interface ChatMessage {
  role: 'user' | 'assistant' | 'system'
  content: string
  streaming?: boolean
}
export interface ChatView {
  type: 'chat'
  id?: string
  title?: string
  subtitle?: string
  isLoading?: boolean
  messages: ChatMessage[]
  streaming: boolean
  error?: string | null
  placeholder?: string
  actions: Action[]
}
export type AnyView = View | ChatView

export interface SessionError {
  title: string
  message: string
  logPath: string | null
  canRetry: boolean
}

/** The extension command currently shown in the panel (Rust owns the stack). */
export interface ExtSession {
  sessionId: number
  extensionId: string
  extensionName: string
  commandTitle: string
  view: AnyView | null
  depth: number
  /** Changes on push/pop/restart: local view state resets when it changes. */
  nav: number
  loading: boolean
  error: SessionError | null
}

export interface ToastEvent {
  style: 'success' | 'failure' | 'info' | 'loading'
  title: string
  message: string | null
  source: string
}

export const extQuery = (sessionId: number, query: string) => invoke<void>('ext_query', { sessionId, query })
export const extAction = (
  sessionId: number,
  actionId: string,
  itemId?: string,
  formValues?: Record<string, string | boolean>,
) => invoke<void>('ext_action', { sessionId, actionId, itemId, formValues })
export const extPop = (sessionId: number) => invoke<boolean>('ext_pop', { sessionId })
export const extEnd = () => invoke<void>('ext_end')
export const extRetry = (sessionId: number) => invoke<void>('ext_retry', { sessionId })
export const extOpenLog = (path: string) => invoke<void>('ext_open_log', { path })
/** Plain (not concealed) copy, e.g. a code block from an AI answer. */
export const copyText = (text: string) => invoke<void>('copy_text', { text })

export const onExtSession = (cb: (s: ExtSession | null) => void): Promise<UnlistenFn> =>
  listen<ExtSession | null>('ext:session', (e) => cb(e.payload))
export const onExtToast = (cb: (t: ToastEvent) => void): Promise<UnlistenFn> =>
  listen<ToastEvent>('ext:toast', (e) => cb(e.payload))

// ---------------------------------------------------------------- settings
/** In-app keys by name (actions-menu, settings, next, previous, retry). */
export type Keymap = Record<string, Shortcut>

export interface SettingsCommand {
  /** Hotkey target: "launcher" or a global id. */
  id: string
  title: string
  subtitle: string | null
  icon: string | null
  kind: string
  hotkey: string | null
}
export interface SettingsKey {
  id: string
  title: string
  shortcut: Shortcut
  isDefault: boolean
}
export interface SettingsAction {
  key: string
  sourceName: string
  title: string
  default: Shortcut | null
  /** undefined: default; null: removed; else the user's shortcut. */
  custom?: Shortcut | null
}
export interface SettingsData {
  commands: SettingsCommand[]
  keymap: SettingsKey[]
  actions: SettingsAction[]
  hotkeyErrors: [string, string][]
  envOverride: string | null
  answers: AnswersSettings
}
export interface AnswersSettings {
  distanceUnit: 'mi' | 'km'
  onlineFallback: boolean
  driving: boolean
}

export const settingsGet = () => invoke<SettingsData>('settings_get')
export const settingsKeymap = () => invoke<Keymap>('settings_keymap')
export const settingsSetHotkey = (target: string, shortcut: string | null) =>
  invoke<void>('settings_set_hotkey', { target, shortcut })
export const settingsSetKeymap = (id: string, shortcut: Shortcut | null) =>
  invoke<void>('settings_set_keymap', { id, shortcut })
export const settingsSetActionShortcut = (key: string, shortcut: Shortcut | null, reset: boolean) =>
  invoke<void>('settings_set_action_shortcut', { key, shortcut, reset })
export const settingsSetAnswers = (a: AnswersSettings) => invoke<void>('settings_set_answers', { ...a })
export const hotkeysSuspend = (suspend: boolean) => invoke<void>('hotkeys_suspend', { suspend })

export const onSettingsOpen = (cb: () => void): Promise<UnlistenFn> => listen('settings:open', () => cb())
export const onSettingsChanged = (cb: (k: Keymap) => void): Promise<UnlistenFn> =>
  listen<Keymap>('settings:changed', (e) => cb(e.payload))
/** An async answer (distance lookup) finished: run the current search again. */
export const onSearchRefresh = (cb: () => void): Promise<UnlistenFn> => listen('search:refresh', () => cb())
