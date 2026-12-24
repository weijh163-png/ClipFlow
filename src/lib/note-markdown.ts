/**
 * 便签正文的 Markdown 行模型。
 *
 * 正文仍以纯文本存入 sticky_notes.content，勾选状态直接写回
 * `- [ ]` / `- [x]`，不另外维护任务表。这里只做「行 <-> 块」的双向转换，
 * 保证未编辑的行原样写回。
 */

export type BlockKind = "paragraph" | "blank" | "heading" | "bullet" | "ordered" | "task" | "quote" | "image"

export interface NoteBlock {
  /** 仅用于 React 渲染，不写入正文 */
  id: string
  kind: BlockKind
  text: string
  indent: string
  level: number
  bullet: string
  number: number
  delimiter: "." | ")"
  checked: boolean
  /** 与正式待办的关联标识，写入正文时为不可见注释 */
  marker: string | null
  src?: string
  alt?: string
}

const TASK = /^(\s*)[-*+]\s+\[([ xX])\]\s?(.*)$/
const TASK_UNCHECKED_LEGACY = /^(\s*)[☐]\s*(.*)$/
const TASK_CHECKED_LEGACY = /^(\s*)[☑✅]\s*(.*)$/
const BULLET = /^(\s*)([-*+•])\s+(.*)$/
const ORDERED = /^(\s*)(\d{1,3})([.)])\s+(.*)$/
const HEADING = /^(\s*)(#{1,6})\s+(.*)$/
const QUOTE = /^(\s*)>\s?(.*)$/
const IMAGE = /^\s*!\[([^\]]*)\]\(([^)\s]+)\)\s*$/
const MARKER = /\s*<!--nk:([0-9a-f]{8})-->$/

let blockSeq = 0
const blockId = () => `b${(blockSeq += 1).toString(36)}`

export function newItemKey(): string {
  const bytes = new Uint8Array(4)
  if (typeof crypto !== "undefined" && crypto.getRandomValues) crypto.getRandomValues(bytes)
  else for (let i = 0; i < bytes.length; i += 1) bytes[i] = Math.floor(Math.random() * 256)
  return Array.from(bytes, byte => byte.toString(16).padStart(2, "0")).join("")
}

export function createBlock(kind: BlockKind = "paragraph", text = "", indent = ""): NoteBlock {
  return {
    id: blockId(), kind, text, indent,
    level: kind === "heading" ? 2 : 0,
    bullet: "-", number: 1, delimiter: ".", checked: false, marker: null,
  }
}

function splitMarker(line: string): { rest: string; marker: string | null } {
  const match = MARKER.exec(line)
  if (!match) return { rest: line, marker: null }
  return { rest: line.slice(0, match.index), marker: match[1] }
}

/** 把正文拆成逐行块；无法识别的行一律当普通段落，原样保留。 */
export function parseNote(content: string): NoteBlock[] {
  const lines = content.split("\n")
  return lines.map(line => {
    const { rest, marker } = splitMarker(line)
    const block = parseLine(rest)
    block.marker = marker
    return block
  })
}

function parseLine(line: string): NoteBlock {
  if (line.trim() === "") {
    return { ...createBlock("blank"), indent: line }
  }
  const legacyChecked = TASK_CHECKED_LEGACY.exec(line)
  if (legacyChecked) {
    return { ...createBlock("task", legacyChecked[2], legacyChecked[1]), checked: true }
  }
  const legacyUnchecked = TASK_UNCHECKED_LEGACY.exec(line)
  if (legacyUnchecked) {
    return { ...createBlock("task", legacyUnchecked[2], legacyUnchecked[1]) }
  }
  const task = TASK.exec(line)
  if (task) {
    return { ...createBlock("task", task[3], task[1]), checked: task[2].toLowerCase() === "x" }
  }
  const image = IMAGE.exec(line)
  if (image) {
    return { ...createBlock("image"), alt: image[1], src: image[2] }
  }
  const heading = HEADING.exec(line)
  if (heading) {
    return { ...createBlock("heading", heading[3], heading[1]), level: heading[2].length }
  }
  const ordered = ORDERED.exec(line)
  if (ordered) {
    return { ...createBlock("ordered", ordered[4], ordered[1]), number: Number(ordered[2]), delimiter: ordered[3] as "." | ")" }
  }
  const bullet = BULLET.exec(line)
  if (bullet) {
    return { ...createBlock("bullet", bullet[3], bullet[1]), bullet: bullet[2] }
  }
  const quote = QUOTE.exec(line)
  if (quote) {
    return { ...createBlock("quote", quote[2], quote[1]) }
  }
  return { ...createBlock("paragraph", line) }
}

/** 写回正文：未识别的段落与缩进保持原样。 */
export function serializeBlock(block: NoteBlock): string {
  const suffix = block.marker ? ` <!--nk:${block.marker}-->` : ""
  switch (block.kind) {
    case "blank":
      return block.indent
    case "heading":
      return `${block.indent}${"#".repeat(Math.min(6, Math.max(1, block.level)))} ${block.text}`
    case "bullet":
      return `${block.indent}${block.bullet} ${block.text}`
    case "ordered":
      return `${block.indent}${block.number}${block.delimiter} ${block.text}`
    case "task":
      return `${block.indent}- [${block.checked ? "x" : " "}] ${block.text}${suffix}`
    case "quote":
      return `${block.indent}>${block.text ? ` ${block.text}` : ""}`
    case "image":
      return `${block.indent}![${block.alt ?? ""}](${block.src ?? ""})`
    default:
      return `${block.indent}${block.text}${suffix}`
  }
}

export function serializeNote(blocks: NoteBlock[]): string {
  return blocks.map(serializeBlock).join("\n")
}

/** Replace just the selected text. Keep the original row identity and any task link. */
export function pasteNoteText(block: NoteBlock, start: number, end: number, value: string) {
  const lines = value.replace(/\r\n?/g, "\n").split("\n")
  const prefix = block.text.slice(0, start)
  const suffix = block.text.slice(end)
  const plain = block.kind === "blank" || block.kind === "paragraph"
  const first = plain && !prefix && !suffix && !block.marker
    ? { ...parseLine(lines[0]), id: block.id }
    : { ...block, kind: block.kind === "blank" ? "paragraph" as const : block.kind, text: prefix + lines[0] }
  const rows = [first, ...lines.slice(1).map(parseLine)]
  let last = rows[rows.length - 1]
  if (last.kind === "image") {
    last = createBlock("paragraph")
    rows.push(last)
  }
  const caret = last.text.length
  if (suffix) {
    if (last.kind === "blank") last.kind = "paragraph"
    last.text += suffix
  }
  return { rows, focus: { id: last.id, caret } }
}

export function splitNoteImage(block: NoteBlock, start: number, end: number, src: string, alt: string) {
  const image = { ...createBlock("image"), src, alt: alt.replace(/[\]\r\n]/g, "_") }
  const before = block.text.slice(0, start)
  const after = block.text.slice(end)
  const rows: NoteBlock[] = []
  if (block.kind === "image") rows.push(block)
  else if (before || (block.kind !== "blank" && block.kind !== "paragraph") || block.marker)
    rows.push({ ...block, text: before })
  const next = createBlock("paragraph", after)
  rows.push(image, next)
  return { rows, focus: { id: next.id, caret: 0 } }
}

export function isListItem(block: NoteBlock): boolean {
  return block.kind === "bullet" || block.kind === "ordered" || block.kind === "task"
}

/** 回车续行时新建的同类块。 */
export function continuationOf(block: NoteBlock): NoteBlock {
  if (block.kind === "task") return { ...createBlock("task", "", block.indent), marker: null }
  if (block.kind === "bullet") return { ...createBlock("bullet", "", block.indent), bullet: block.bullet }
  if (block.kind === "ordered") return { ...createBlock("ordered", "", block.indent), number: block.number + 1, delimiter: block.delimiter }
  if (block.kind === "quote") return { ...createBlock("quote", "", block.indent) }
  return { ...createBlock("paragraph", "", block.indent) }
}

/** 与上一块衔接的编号：相邻有序列表顺延，否则重新从 1 开始。 */
export function nextOrderedNumber(blocks: NoteBlock[], index: number): number {
  const previous = blocks[index - 1]
  return previous && previous.kind === "ordered" ? previous.number + 1 : 1
}

/** 提示文案里使用的口语化时间。 */
export function formatReminderLabel(time: Date, now = new Date()): string {
  const pad = (value: number) => value.toString().padStart(2, "0")
  const clock = `${pad(time.getHours())}:${pad(time.getMinutes())}`
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
  const startOfTarget = new Date(time.getFullYear(), time.getMonth(), time.getDate()).getTime()
  const days = Math.round((startOfTarget - startOfToday) / 86400000)
  if (days === 0) return `今天 ${clock}`
  if (days === 1) return `明天 ${clock}`
  return `${time.getFullYear()}-${pad(time.getMonth() + 1)}-${pad(time.getDate())} ${clock}`
}

/** 默认提醒 17:15；已过 17:15 顺延到次日同一时刻。 */
export function defaultReminderTime(now = new Date()): Date {
  const target = new Date(now.getFullYear(), now.getMonth(), now.getDate(), 17, 15, 0, 0)
  if (now.getTime() >= target.getTime()) target.setDate(target.getDate() + 1)
  return target
}

export function toDateInput(time: Date): string {
  const pad = (value: number) => value.toString().padStart(2, "0")
  return `${time.getFullYear()}-${pad(time.getMonth() + 1)}-${pad(time.getDate())}`
}

export function toTimeInput(time: Date): string {
  const pad = (value: number) => value.toString().padStart(2, "0")
  return `${pad(time.getHours())}:${pad(time.getMinutes())}`
}

/** 把日期与时间输入合成本地时间；非法输入返回 null。 */
export function combineDateTime(date: string, clock: string): Date | null {
  const dateMatch = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date)
  const clockMatch = /^(\d{1,2}):(\d{2})(?::\d{2})?$/.exec(clock)
  if (!dateMatch || !clockMatch) return null
  const [year, month, day] = [Number(dateMatch[1]), Number(dateMatch[2]), Number(dateMatch[3])]
  const [hour, minute] = [Number(clockMatch[1]), Number(clockMatch[2])]
  if (hour > 23 || minute > 59) return null
  const value = new Date(year, month - 1, day, hour, minute, 0, 0)
  if (value.getFullYear() !== year || value.getMonth() !== month - 1 || value.getDate() !== day) return null
  return value
}

export type InlineToken =
  | { kind: "text"; text: string }
  | { kind: "bold"; text: string }
  | { kind: "italic"; text: string }
  | { kind: "strike"; text: string }
  | { kind: "code"; text: string }
  | { kind: "link"; text: string; href: string }

const INLINE = /\*\*([^*]+)\*\*|\*([^*\n]+)\*|~~([^~]+)~~|`([^`]+)`|\[([^\]]+)\]\(([^)\s]+)\)/g

/** 仅用于展示的轻量行内 Markdown，不改动正文。 */
export function parseInline(text: string): InlineToken[] {
  const tokens: InlineToken[] = []
  let cursor = 0
  INLINE.lastIndex = 0
  for (let match = INLINE.exec(text); match; match = INLINE.exec(text)) {
    if (match.index > cursor) tokens.push({ kind: "text", text: text.slice(cursor, match.index) })
    if (match[1] !== undefined) tokens.push({ kind: "bold", text: match[1] })
    else if (match[2] !== undefined) tokens.push({ kind: "italic", text: match[2] })
    else if (match[3] !== undefined) tokens.push({ kind: "strike", text: match[3] })
    else if (match[4] !== undefined) tokens.push({ kind: "code", text: match[4] })
    else tokens.push({ kind: "link", text: match[5], href: match[6] })
    cursor = match.index + match[0].length
  }
  if (cursor < text.length) tokens.push({ kind: "text", text: text.slice(cursor) })
  return tokens
}

/** 正文里仍然存在的关联标识，用于清理失效关联。 */
export function itemKeysIn(content: string): Set<string> {
  const keys = new Set<string>()
  for (const line of content.split("\n")) {
    const { marker } = splitMarker(line)
    if (marker) keys.add(marker)
  }
  return keys
}

/** 从「1. 项目」中取出纯文字作为待办标题。 */
export function blockTitle(block: NoteBlock): string {
  const text = block.text.replace(/<!--nk:[0-9a-f]{8}-->$/, "").trim()
  return text
}
