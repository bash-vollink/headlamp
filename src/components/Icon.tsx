/** Renders an icon URL (`icon://…`) or `text:<emoji>`. */
export function Icon({ src, size = 32 }: { src?: string | null; size?: number }) {
  if (!src) return <span className="icon" style={{ width: size, height: size }} />
  if (src.startsWith('text:')) {
    return (
      <span className="icon icon-text" style={{ width: size, height: size, fontSize: size * 0.7 }}>
        {src.slice(5)}
      </span>
    )
  }
  return <img className="icon" src={src} alt="" width={size} height={size} loading="lazy" decoding="async" />
}
