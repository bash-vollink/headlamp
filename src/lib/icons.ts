const FILE = /\.(png|svg|jpe?g|gif|webp)$/i

/** Resolve an extension icon (emoji/text or a file in the extension folder). */
export function extIcon(extensionId: string, icon: string | undefined): string | undefined {
  if (!icon) return undefined
  return FILE.test(icon) ? `icon://localhost/ext/${extensionId}/${encodeURIComponent(icon)}` : `text:${icon}`
}
