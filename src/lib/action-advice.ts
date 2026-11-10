export type ActionAdvice = {
  key_judgment: string
  now: string
  next: string[]
  script: string
  risk: string
  todo: string
  facts: string
  possible_focus: string
}

export function normalizeActionAdvice(value: unknown): ActionAdvice | null {
  if (!value || typeof value !== "object") return null
  const row = value as Record<string, unknown>
  const text = (key: string) => typeof row[key] === "string" ? (row[key] as string).trim() : ""
  if (!text("now")) return null
  return { key_judgment: text("key_judgment"), now: text("now"),
    next: Array.isArray(row.next) ? row.next.filter((item): item is string => typeof item === "string" && !!item.trim()).slice(0, 3) : [],
    script: text("script"), risk: text("risk"), todo: text("todo"), facts: text("facts"), possible_focus: text("possible_focus") }
}
