// Settings → Script Commands: folders, loaded scripts with their hotkeys,
// scripts that didn't load, and a small "create" form.
import { useCallback, useEffect, useState } from 'react'
import * as ipc from '../lib/ipc'
import { HotkeyButton } from './HotkeyButton'
import { Icon } from './Icon'

const LANGS: [string, string][] = [
  ['bash', 'Bash'],
  ['zsh', 'Zsh'],
  ['python', 'Python'],
  ['node', 'JavaScript (Node)'],
  ['applescript', 'AppleScript'],
  ['swift', 'Swift'],
  ['ruby', 'Ruby'],
]
const MODES: [ipc.SettingsScript['mode'], string, string][] = [
  ['fullOutput', 'Full output', 'show everything it prints in a view'],
  ['compact', 'Compact', 'show the last line in Headlamp'],
  ['silent', 'Silent', 'close Headlamp, show the last line briefly'],
  ['inline', 'Inline', 'show the first line in the search, refreshed on a timer'],
]
const modeName = (m: string) => MODES.find(([v]) => v === m)?.[1] ?? m

export function ScriptsPage() {
  const [data, setData] = useState<ipc.SettingsScripts | null>(null)
  const [error, setError] = useState<string | null>(null)
  const load = useCallback(() => {
    void ipc.settingsScripts().then(setData, (e) => setError(String(e)))
  }, [])
  useEffect(() => {
    load()
    const un = ipc.onScriptsChanged(load)
    return () => void un.then((f) => f())
  }, [load])

  const setFolders = async (folders: string[]) => {
    setError(null)
    try {
      await ipc.settingsSetScriptFolders(folders)
    } catch (e) {
      setError(String(e))
    }
    load()
  }
  const add = async () => {
    try {
      const f = await ipc.settingsPickFolder()
      if (f && data) await setFolders([...data.folders, f])
    } catch (e) {
      setError(String(e))
    }
  }
  const open = (path: string, reveal: boolean) => void ipc.settingsOpenScript(path, reveal).catch((e) => setError(String(e)))

  return (
    <div className="settings-page scroll">
      <h1 className="page-title">Script Commands</h1>
      <div className="settings-note">
        Scripts with a Raycast header (<span className="mono"># @raycast.title …</span>) in these folders become commands in the search.
      </div>
      {error && <div className="settings-note error">{error}</div>}
      {data && (
        <>
          <section className="card">
            <h2>Folders</h2>
            {data.folders.map((f) => (
              <div className="cmd-row" key={f}>
                <span className="mono">{f}</span>
                <button className="btn small" onClick={() => void setFolders(data.folders.filter((x) => x !== f))}>
                  Remove
                </button>
              </div>
            ))}
            {data.folders.length === 0 && <div className="muted">No folders yet. Add one, or create a script below.</div>}
            <div className="form-row-actions">
              <span className="muted">Subfolders are included. Inline scripts run by themselves, so only add scripts you trust.</span>
              <button className="btn" onClick={() => void add()}>
                Add Folder…
              </button>
            </div>
          </section>
          {data.problems.length > 0 && (
            <section className="card">
              <h2>Not loaded</h2>
              {data.problems.map((p) => (
                <div className="cmd-row" key={p.path}>
                  <span className="script-text">
                    <span className="mono">{p.path}</span>
                    {p.errors.map((e) => (
                      <span className="warn small" key={e}>
                        {e}
                      </span>
                    ))}
                  </span>
                  <span className="source-actions">
                    <button className="btn small" onClick={() => open(p.path, true)}>
                      Show
                    </button>
                  </span>
                </div>
              ))}
            </section>
          )}
          {data.scripts.length > 0 && (
            <section className="card">
              <h2>Scripts</h2>
              {data.scripts.map((s) => (
                <div className="cmd-row" key={s.path}>
                  <span className="script-name" title={s.path}>
                    <Icon src={s.icon} size={20} />
                    <span className="script-text">
                      <span>{s.title}</span>
                      <span className="muted small">{[s.package, modeName(s.mode), s.description].filter(Boolean).join(' · ')}</span>
                      {s.notes.map((n) => (
                        <span className="warn small" key={n}>
                          {n}
                        </span>
                      ))}
                    </span>
                  </span>
                  <span className="source-actions">
                    <button className="btn small" onClick={() => open(s.path, false)}>
                      Edit
                    </button>
                    <button className="btn small" onClick={() => open(s.path, true)}>
                      Show
                    </button>
                    <HotkeyButton target={s.id} saved={s.hotkey} />
                  </span>
                </div>
              ))}
            </section>
          )}
          <CreateScript defaultFolder={data.folders[0] ?? '~/headlamp-scripts'} onCreated={load} />
        </>
      )}
    </div>
  )
}

function CreateScript({ defaultFolder, onCreated }: { defaultFolder: string; onCreated: () => void }) {
  const [title, setTitle] = useState('')
  const [lang, setLang] = useState('bash')
  const [mode, setMode] = useState<string>('fullOutput')
  const [icon, setIcon] = useState('')
  const [argument, setArgument] = useState(false)
  const [picked, setPicked] = useState<string | null>(null)
  const [message, setMessage] = useState<{ error: boolean; text: string } | null>(null)
  const folder = picked ?? defaultFolder

  const create = async () => {
    try {
      const path = await ipc.settingsCreateScript({ folder, title, lang, mode, icon, argument })
      setMessage({ error: false, text: `Created ${path.split('/').pop()}` })
      setTitle('')
      onCreated()
      await ipc.settingsOpenScript(path, false)
    } catch (e) {
      setMessage({ error: true, text: String(e) })
    }
  }

  return (
    <section className="card">
      <h2>Create a script</h2>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          void create()
        }}
      >
        <label className="pref">
          <span className="pref-title">Title</span>
          <span className="pref-input">
            <input type="text" value={title} placeholder="Restart Dock" onChange={(e) => setTitle(e.target.value)} />
          </span>
        </label>
        <label className="pref">
          <span className="pref-title">Language</span>
          <span className="pref-input">
            <select value={lang} onChange={(e) => setLang(e.target.value)}>
              {LANGS.map(([v, label]) => (
                <option key={v} value={v}>
                  {label}
                </option>
              ))}
            </select>
          </span>
        </label>
        <label className="pref">
          <span className="pref-title">Output</span>
          <span className="pref-input">
            <select value={mode} onChange={(e) => setMode(e.target.value)}>
              {MODES.map(([v, label, what]) => (
                <option key={v} value={v}>
                  {label}: {what}
                </option>
              ))}
            </select>
          </span>
        </label>
        <label className="pref">
          <span className="pref-title">Icon</span>
          <span className="pref-input">
            <input type="text" value={icon} placeholder="🤖" onChange={(e) => setIcon(e.target.value)} />
            <span className="field-info">An emoji, an image path (relative to the script is fine) or an https URL.</span>
          </span>
        </label>
        <label className="pref">
          <span className="pref-title">Ask for text first</span>
          <span className="pref-input">
            <input type="checkbox" checked={argument} onChange={(e) => setArgument(e.target.checked)} />
          </span>
        </label>
        <label className="pref">
          <span className="pref-title">Folder</span>
          <span className="pref-input">
            <input type="text" value={folder} spellCheck={false} onChange={(e) => setPicked(e.target.value)} />
          </span>
        </label>
        <div className="form-row-actions">
          {message && <span className={message.error ? 'form-error' : 'muted'}>{message.text}</span>}
          <button type="submit" className="btn primary" disabled={!title.trim() || !folder.trim()}>
            Create and Edit
          </button>
        </div>
      </form>
    </section>
  )
}
