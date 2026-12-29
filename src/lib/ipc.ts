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
  /** Script Commands: inputs shown next to the search field while the row is selected. */
  arguments?: ScriptArgument[]
  /** Script Commands: latest output of an inline script, shown instead of the subtitle. */
  output?: Span[]
}

export interface ScriptArgument {
  type: 'text' | 'password' | 'dropdown'
  placeholder: string
  optional: boolean
  options?: { title: string; value: string }[]
}

/** A run of terminal output with its colors (src-tauri/src/scripts/ansi.rs). */
export interface Span {
  text: string
  fg?: string
  bg?: string
  underline?: boolean
  strike?: boolean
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
/** `args`: values for the row's `arguments`, in order. */
export const activate = (id: string, args?: string[]) => invoke<Outcome>('activate', { id, arguments: args })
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
/** Built-in script output view (host-only; not part of the extension protocol). */
export interface OutputView {
  type: 'output'
  id?: string
  title?: string
  subtitle: string
  isLoading: boolean
  failed: boolean
  truncated: boolean
  error: string | null
  output: Span[]
  actions: Action[]
}
export type AnyView = View | ChatView | OutputView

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
/** In-app keys by name; `hyper` holds the Hyper Key's modifiers (or null when off). */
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
  hyper: HyperSettings
  fileSearch: FileSearchSettings
  /** "0.2.0 (build 57, abc1234)" */
  version: string
}
export interface HyperSettings {
  enabled: boolean
  key: string
  includeShift: boolean
  alone: string
  /** The key mapping and event tap are working right now. */
  active: boolean
  problem: string | null
  /** Accessibility permission granted. */
  trusted: boolean
  keys: [string, string][]
  aloneOptions: [string, string][]
}
export interface FileSearchSettings {
  enabled: boolean
  /** "Search Files for …" at the end of the main search. */
  fallback: boolean
  /** Folders searched recursively; `~` expands. */
  scopes: string[]
  /** Path prefixes (with a `/` or starting with `~`) or exact folder/file names. */
  exclude: string[]
  showHidden: boolean
  maxResults: number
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
export const settingsSetFileSearch = (f: FileSearchSettings) => invoke<void>('settings_set_file_search', { ...f })
export const settingsSetHyper = (h: Pick<HyperSettings, 'enabled' | 'key' | 'includeShift' | 'alone'>) =>
  invoke<void>('settings_set_hyper', { enabled: h.enabled, key: h.key, includeShift: h.includeShift, alone: h.alone })
/** "Start at login" as macOS reports it (src-tauri/src/platform/login_item.rs). */
export type LoginItem = 'on' | 'off' | 'needs-approval' | 'unavailable'
export const settingsLoginItem = () => invoke<LoginItem>('settings_login_item')
export const settingsSetLoginItem = (enabled: boolean) => invoke<LoginItem>('settings_set_login_item', { enabled })
export const settingsOpenLoginItems = () => invoke<void>('settings_open_login_items')
export const settingsCheckUpdates = () => invoke<void>('settings_check_updates')
export const settingsRequestAccessibility = () => invoke<void>('settings_request_accessibility')
export interface SettingsPref {
  id: string
  title: string
  description: string | null
  type: 'text' | 'password' | 'number' | 'checkbox' | 'dropdown'
  required: boolean
  secret: boolean
  placeholder: string | null
  options: { value: string; title: string }[]
  /** null for secrets (never sent to the UI). */
  value: string | number | boolean | null
  /** Whether a value is saved (the only thing the UI learns about secrets). */
  isSet: boolean
}
export interface SettingsExtension {
  id: string
  name: string
  version: string
  description: string
  author: string | null
  icon: string | null
  dir: string
  dev: boolean
  /** Installed as a symlink to a local folder (`headlamp ext install <dir> --link`). */
  linked: boolean
  /** Where it was installed from, if from git. */
  source: { url: string; gitRef: string | null; folder: string; commit: string; installedAt: number } | null
  capabilities: string[]
  preferences: SettingsPref[]
  commands: { id: string; title: string; subtitle: string | null }[]
  missing: string[]
}
export interface SettingsExtensions {
  extensions: SettingsExtension[]
  loadErrors: { dir: string; errors: string[] }[]
}
export const settingsExtensions = () => invoke<SettingsExtensions>('settings_extensions')
export const settingsSaveExtensionPrefs = (extId: string, values: Record<string, string | boolean>, clear: string[]) =>
  invoke<void>('settings_save_extension_prefs', { extId, values, clear })
export interface ScanCandidate {
  folder: string
  id: string | null
  name: string | null
  version: string | null
  description: string | null
  capabilities: string[]
  commands: string[]
  errors: string[]
  installedVersion: string | null
  conflict: string | null
}
export interface ScanResult {
  token: number
  url: string
  commit: string
  candidates: ScanCandidate[]
}
/** Clone a repository (owner/repo, URL, #ref, /tree/<ref>/<path>) and list its extensions. */
export const settingsExtScan = (source: string) => invoke<ScanResult>('settings_ext_scan', { source })
export const settingsExtInstall = (token: number, ids: string[], replace: boolean) =>
  invoke<{ id: string; error: string | null }[]>('settings_ext_install', { token, ids, replace })
export const settingsExtUpdate = (id: string) => invoke<string>('settings_ext_update', { id })
/** Uninstall, or stop loading a development folder. */
export const settingsExtRemove = (id: string) => invoke<void>('settings_ext_remove', { id })
export const settingsExtDefaultParent = () => invoke<string>('settings_ext_default_parent')
export const settingsExtCreate = (parent: string, name: string, id: string, lang: 'ts' | 'python') =>
  invoke<{ dir: string; id: string; note: string }>('settings_ext_create', { parent, name, id, lang })
export const settingsReveal = (path: string) => invoke<void>('settings_reveal', { path })
// ---------------------------------------------------------------- script commands
export interface SettingsScript {
  /** Global id, for hotkeys. */
  id: string
  path: string
  title: string
  package: string
  description: string | null
  author: string | null
  icon: string
  mode: 'fullOutput' | 'compact' | 'silent' | 'inline'
  hotkey: string | null
  notes: string[]
}
export interface SettingsScripts {
  folders: string[]
  scripts: SettingsScript[]
  problems: { path: string; errors: string[] }[]
}
export const settingsScripts = () => invoke<SettingsScripts>('settings_scripts')
export const settingsSetScriptFolders = (folders: string[]) => invoke<void>('settings_set_script_folders', { folders })
/** The system folder picker; null if cancelled. */
export const settingsPickFolder = () => invoke<string | null>('settings_pick_folder')
export const settingsCreateScript = (s: {
  folder: string
  title: string
  lang: string
  mode: string
  icon: string
  argument: boolean
}) => invoke<string>('settings_create_script', { ...s })
export const settingsOpenScript = (path: string, reveal: boolean) => invoke<void>('settings_open_script', { path, reveal })
export const onScriptsChanged = (cb: () => void): Promise<UnlistenFn> => listen('scripts:changed', () => cb())

export const onSettingsNavigate = (cb: (page: string) => void): Promise<UnlistenFn> =>
  listen<string>('settings:navigate', (e) => cb(e.payload))
export const settingsClose = () => invoke<void>('settings_close')
export const hotkeysSuspend = (suspend: boolean) => invoke<void>('hotkeys_suspend', { suspend })

export const onSettingsChanged = (cb: (k: Keymap) => void): Promise<UnlistenFn> =>
  listen<Keymap>('settings:changed', (e) => cb(e.payload))
/** An async answer (distance lookup) finished: run the current search again. */
export const onSearchRefresh = (cb: () => void): Promise<UnlistenFn> => listen('search:refresh', () => cb())
