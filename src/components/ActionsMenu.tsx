import { useEffect, useState } from 'react'
import type { Action } from '../lib/ipc'
import { formatShortcut, matchesShortcut } from '../lib/keys'
import { key } from '../lib/keymap'

export interface MenuAction {
  action: Action
  itemId?: string
}

/** Cmd+K menu: arrows to move, Enter to run, Esc to close. Keys are routed here by the parent. */
export function ActionsMenu(props: {
  actions: MenuAction[]
  extensionId: string
  onRun: (a: MenuAction) => void
  register: (handler: (e: React.KeyboardEvent) => boolean) => void
}) {
  const { actions, onRun, register } = props
  const [sel, setSel] = useState(0)
  useEffect(() => {
    register((e) => {
      if (e.key === 'ArrowDown' || matchesShortcut(e, key('next'))) setSel((s) => (s + 1) % actions.length)
      else if (e.key === 'ArrowUp' || matchesShortcut(e, key('previous'))) setSel((s) => (s - 1 + actions.length) % actions.length)
      else if (e.key === 'Enter') onRun(actions[sel])
      else return false
      return true
    })
  }, [actions, sel, onRun, register])
  return (
    <div className="actions-menu" role="menu">
      <div className="actions-title">Actions</div>
      {actions.map((a, i) => (
        <div
          key={`${a.itemId ?? ''}:${a.action.id}:${i}`}
          className={`actions-row${i === sel ? ' active' : ''}${a.action.style === 'destructive' ? ' destructive' : ''}`}
          onMouseMove={() => setSel(i)}
          onClick={() => onRun(a)}
        >
          <span>{a.action.title}</span>
          <span className="actions-kbd">
            {i === 0 ? '↵' : a.action.shortcut ? formatShortcut(a.action.shortcut) : ''}
          </span>
        </div>
      ))}
    </div>
  )
}
