import type { ToastEvent } from '../lib/ipc'

export function Footer(props: {
  left: string
  toast: ToastEvent | null
  primary?: string
  hasActions?: boolean
  /** Display text of the actions-menu key (default ⌘K). */
  actionsKey?: string
  extra?: React.ReactNode
}) {
  const { toast } = props
  return (
    <footer className="footer">
      {toast ? (
        <span className={`toast toast-${toast.style}`} title={toast.message ?? undefined}>
          <span className="toast-dot" />
          {toast.title}
          {toast.message && <span className="toast-msg">{toast.message}</span>}
        </span>
      ) : (
        <span className="brand">{props.left}</span>
      )}
      <span className="hints">
        {props.extra}
        {props.primary && (
          <>
            <span className="hint-label">{props.primary}</span> <kbd>↵</kbd>
          </>
        )}
        {props.hasActions && (
          <>
            <span className="sep" /> <span className="hint-label">Actions</span> <kbd>{props.actionsKey ?? '⌘K'}</kbd>
          </>
        )}
      </span>
    </footer>
  )
}
