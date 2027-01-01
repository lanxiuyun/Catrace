/** 调试页的展示格式化：分钟与数字兜底。 */

/** Signal 分钟桶的 timestamp = 分钟结束时间（bucket_start + 60） */
export function formatMinute(ts: number): string {
  const date = new Date(ts * 1000)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${pad(date.getHours())}:${pad(date.getMinutes())}`
}

/** snapshot 里是 Record<string, unknown>，取值前统一兜成有限数字 */
export function toNumber(value: unknown, fallback = 0): number {
  const next = Number(value)
  return Number.isFinite(next) ? next : fallback
}
