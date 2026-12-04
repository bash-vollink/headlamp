// Headlamp extension protocol types (protocol version 1).
// Hand-written to match extensions/schema/protocol.schema.json, which is the
// source of truth: the host validates every message against the schema.
// Types only: no runtime code, safe to import anywhere.

/** An emoji / short text ("🔑") or a .png/.svg/.jpg path relative to the extension folder. */
export type Icon = string

export type Modifier = 'cmd' | 'ctrl' | 'opt' | 'shift'

/** Enter (no modifiers) runs the first action and Cmd+K opens the actions menu; don't bind those. */
export interface Shortcut {
  key: string
  modifiers?: Modifier[]
}

export interface Action {
  id: string
  title: string
  icon?: Icon
  shortcut?: Shortcut
  style?: 'default' | 'destructive'
}

export interface Accessory {
  text?: string
  tag?: string
  icon?: Icon
  tooltip?: string
}

export interface ListItem {
  id: string
  title: string
  subtitle?: string
  icon?: Icon
  keywords?: string[]
  accessories?: Accessory[]
  section?: string
  /** Preview shown beside the list when the view has isShowingDetail. */
  detail?: ItemDetail
  actions?: Action[]
}

export interface ItemDetail {
  markdown?: string
  metadata?: MetadataEntry[]
}

export interface EmptyView {
  title?: string
  description?: string
  icon?: Icon
}

export interface ListView {
  type: 'list'
  id?: string
  title?: string
  isLoading?: boolean
  searchBarPlaceholder?: string
  /** host (default): Headlamp filters items. extension: you get query/changed and re-render. */
  filtering?: 'host' | 'extension'
  searchText?: string
  /** Show the selected item's detail in a pane beside the list. */
  isShowingDetail?: boolean
  items: ListItem[]
  emptyView?: EmptyView
  actions?: Action[]
}

export interface MetadataEntry {
  label: string
  value: string
}

export interface DetailView {
  type: 'detail'
  id?: string
  title?: string
  isLoading?: boolean
  markdown: string
  metadata?: MetadataEntry[]
  actions?: Action[]
}

export interface Option {
  value: string
  title: string
}

export interface FormField {
  id: string
  type: 'text' | 'password' | 'textarea' | 'dropdown' | 'checkbox'
  title: string
  placeholder?: string
  info?: string
  value?: string | boolean
  options?: Option[]
  required?: boolean
}

export interface FormView {
  type: 'form'
  id?: string
  title?: string
  isLoading?: boolean
  description?: string
  error?: string
  fields: FormField[]
  /** The first action submits (Enter / Cmd+Enter); action/run carries formValues. */
  actions: Action[]
}

export type View = ListView | DetailView | FormView

export type ToastStyle = 'success' | 'failure' | 'info'

// ---- Manifest (headlamp.json) ----

export type Capability = 'clipboard' | 'paste' | 'open' | 'storage' | 'secrets'

export interface ManifestCommand {
  id: string
  title: string
  subtitle?: string
  description?: string
  keywords?: string[]
  icon?: Icon
  mode: 'view' | 'no-view'
}

export interface Preference {
  id: string
  title: string
  description?: string
  type: 'text' | 'password' | 'number' | 'checkbox' | 'dropdown'
  required?: boolean
  secret?: boolean
  default?: string | number | boolean
  placeholder?: string
  options?: Option[]
}

export interface Manifest {
  $schema?: string
  id: string
  name: string
  version: string
  description?: string
  author?: string
  icon?: Icon
  run: { command: string; args?: string[]; env?: Record<string, string> }
  commands: ManifestCommand[]
  preferences?: Preference[]
  capabilities?: Capability[]
  idleTimeoutSeconds?: number
}

// ---- Method params (host → extension) ----

export interface InitializeParams {
  protocolVersion: number
  hostVersion: string
  extensionId: string
  preferences: Record<string, string | number | boolean>
  supportPath: string
}
export interface CommandRunParams {
  command: string
  arguments?: Record<string, unknown>
}
export interface ActionRunParams {
  actionId: string
  itemId?: string
  viewId?: string
  formValues?: Record<string, string | boolean>
}
export interface QueryChangedParams {
  query: string
  viewId?: string
}
export interface ViewPoppedParams {
  viewId?: string
}
export interface CancelParams {
  id: number | string
}

// ---- Method params (extension → host) ----

export interface UiRenderParams {
  view: View
}
export interface ToastParams {
  style?: ToastStyle
  title: string
  message?: string
}
export interface ClipboardCopyParams {
  text: string
  /** Sets org.nspasteboard.ConcealedType so clipboard managers skip it. */
  concealed?: boolean
  /** Clear after this many ms unless the clipboard changed meanwhile. */
  clearAfterMs?: number
}
export interface OpenParams {
  target: string
  application?: string
  /** Open without bringing the app forward (`open -g`), e.g. silent x-callback-url actions. */
  background?: boolean
}

export type HostToExtensionMethod =
  | 'initialize'
  | 'command/run'
  | 'action/run'
  | 'query/changed'
  | 'view/popped'
  | 'view/closed'
  | 'cancel'
  | 'shutdown'

export type ExtensionToHostMethod =
  | 'ui/render'
  | 'ui/push'
  | 'ui/pop'
  | 'ui/toast'
  | 'panel/close'
  | 'clipboard/copy'
  | 'clipboard/paste'
  | 'open'
  | 'storage/get'
  | 'storage/set'
  | 'storage/delete'
  | 'secrets/get'
  | 'secrets/set'
  | 'secrets/delete'

export const ErrorCode = {
  ParseError: -32700,
  InvalidRequest: -32600,
  MethodNotFound: -32601,
  InvalidParams: -32602,
  Internal: -32603,
  Capability: -32000,
  Timeout: -32001,
  Cancelled: -32002,
  NotAvailable: -32003,
  ExtensionError: -32004,
} as const
