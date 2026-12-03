// Latency measurement helpers. Samples go to Rust (metrics.rs), which logs
// p50/p95 summaries. "Painted" = after the next rendering opportunity: a rAF
// callback runs just before paint, and a task queued from it runs just after.
import { reportMetric } from './ipc'

export function afterNextPaint(cb: () => void) {
  requestAnimationFrame(() => {
    const ch = new MessageChannel()
    ch.port1.onmessage = () => cb()
    ch.port2.postMessage(null)
  })
}

/** Wall-clock ms with sub-ms precision, comparable to Rust's epoch_ms(). */
export const epochNow = () => performance.timeOrigin + performance.now()

export function report(name: string, value: number) {
  void reportMetric(name, Math.round(value * 100) / 100).catch(() => {})
}
