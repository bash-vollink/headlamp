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
