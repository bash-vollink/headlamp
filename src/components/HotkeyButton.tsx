import { useCallback, useEffect, useState } from 'react'
import * as ipc from '../lib/ipc'
import { formatGlobal, recordKey } from '../lib/keys'

type HotkeyProps = {
  target: string
  /** The current hotkey, if the caller already knows it. */
  saved?: string | null
}

/** A button that shows a command's global hotkey and records a new one when clicked. */
export function HotkeyButton(props: HotkeyProps) {
  // Reset local edits when the caller supplies a different command or shortcut.
  return <HotkeyRecorder key={JSON.stringify(props)} {...props} />
}

function HotkeyRecorder({ target, saved }: HotkeyProps) {
  const [hotkey, setHotkey] = useState<string | null>(saved ?? null)
  const [recording, setRecording] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const load = useCallback(() => {
    void ipc.settingsGet().then((d) => setHotkey(d.commands.find((c) => c.id === target)?.hotkey ?? null))
  }, [target])
  useEffect(() => {
    if (saved === undefined) load()
  }, [load, saved])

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
