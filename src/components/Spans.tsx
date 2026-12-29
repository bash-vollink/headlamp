import type { Span } from '../lib/ipc'

/** Script output with its terminal colors. */
export function Spans({ spans }: { spans: Span[] }) {
  return (
    <>
      {spans.map((s, i) => {
        if (!s.fg && !s.bg && !s.underline && !s.strike) return s.text
        const line = [s.underline && 'underline', s.strike && 'line-through'].filter(Boolean).join(' ')
        return (
          <span key={i} style={{ color: s.fg, backgroundColor: s.bg, textDecoration: line || undefined }}>
            {s.text}
          </span>
        )
      })}
    </>
  )
}
