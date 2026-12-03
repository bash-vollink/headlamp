const FILE = /\.(png|svg|jpe?g|gif|webp)$/i

/** Resolve an extension icon (emoji/text or a file in the extension folder). */
export function extIcon(extensionId: string, icon: string | undefined): string | undefined {
  if (!icon) return undefined
  // Built-in features pass ready-made URLs.
  if (icon.startsWith('icon://') || icon.startsWith('text:')) return icon
  return FILE.test(icon) ? `icon://localhost/ext/${extensionId}/${encodeURIComponent(icon)}` : `text:${icon}`
}
