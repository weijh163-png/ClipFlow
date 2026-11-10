export interface PoolEntry {
  model_id: string; state: string; precision: number | null; recall: number | null
  note: string; last_error?: string | null
}
export interface PoolStatus {
  qualification_version: string; min_precision: number; min_recall: number
  required: string[]; qualified: string[]; fallback_pool: string[]; entries: PoolEntry[]
  auto_discover: boolean; auto_follow: boolean; last_refresh?: string | null; last_detail?: string
}
const record = (value: unknown): Record<string, unknown> => value && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : {}
const strings = (value: unknown): string[] => Array.isArray(value) ? value.filter((v): v is string => typeof v === 'string') : []
function score(value: unknown): number | null {
  if (typeof value !== 'number' && (typeof value !== 'string' || !value.trim())) return null
  const number = Number(value)
  return Number.isFinite(number) && number >= 0 && number <= 1 ? number : null
}
export function poolScoreLabel(value: unknown): string {
  const number = score(value)
  return number === null ? '未完成' : number.toFixed(2)
}
// IPC JSON is untyped at runtime; older refresh results omitted fallback_pool and use string scores.
export function normalizePoolStatus(value: unknown): PoolStatus {
  const data = record(value)
  return {
    qualification_version: typeof data.qualification_version === 'string' ? data.qualification_version : '',
    min_precision: score(data.min_precision) ?? 0.95, min_recall: score(data.min_recall) ?? 0.9,
    required: strings(data.required), qualified: strings(data.qualified), fallback_pool: strings(data.fallback_pool),
    entries: (Array.isArray(data.entries) ? data.entries : []).map(record).filter(e => typeof e.model_id === 'string').map(e => ({
      model_id: e.model_id as string, state: typeof e.state === 'string' ? e.state : 'DISCOVERED',
      precision: score(e.precision), recall: score(e.recall), note: typeof e.note === 'string' ? e.note : '',
      last_error: typeof e.last_error === 'string' ? e.last_error : null,
    })),
    auto_discover: data.auto_discover === true, auto_follow: data.auto_follow === true,
    last_refresh: typeof data.last_refresh === 'string' ? data.last_refresh : null,
    last_detail: typeof data.last_detail === 'string' ? data.last_detail : '',
  }
}
