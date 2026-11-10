/**
 * 便签正文右键菜单的模型与状态判定。
 *
 * 菜单项对照 PaperTodo @773a7cb 的 src/PaperWindow.Note.cs：
 * 「格式」组 9 项 + 分隔线 + 「文本」组 3 项，文案取自 Resources/Strings.resx。
 * 本次升级只在「格式」组末尾、分隔线之前追加一个动态槽位，
 * 原版条目的名称、顺序、分组一律不动。
 */
import type { NoteBlock } from "@/lib/note-markdown"

export const NOTE_MENU_TEXT = {
  format: "格式",
  bold: "加粗",
  italic: "斜体",
  strike: "删除线",
  heading: "标题",
  quote: "引用",
  list: "列表",
  code: "代码块",
  link: "插入链接",
  image: "插入图片",
  insertTask: "插入待办任务",
  addTodo: "加入小秘书待办提醒",
  text: "文本",
  copy: "复制",
  paste: "粘贴",
  selectAll: "全选",
} as const

export type NoteMenuAction =
  | "bold" | "italic" | "strike" | "heading" | "quote" | "list" | "code" | "link" | "image"
  | "insertTask" | "addTodo"
  | "copy" | "paste" | "selectAll"

export interface NoteMenuEntry {
  kind: "header" | "item" | "separator"
  label?: string
  action?: NoteMenuAction
  /** 动态槽位标记，便于测试“同一时刻只有一个” */
  dynamic?: boolean
}

export interface NoteMenuState {
  /** 正文顺序下被选中的完整清单任务（只含 task 块） */
  selectedTaskCount: number
  /** 右键落点是否落在当前选中集合内 */
  contextInSelection: boolean
}

/** Position inside the WebView in CSS pixels; oversized menus scroll internally. */
export function clampNoteMenu(x: number, y: number, width: number, height: number, viewportWidth: number, viewportHeight: number) {
  const margin = 4
  const w = Math.min(width, Math.max(0, viewportWidth - margin * 2))
  const h = Math.min(height, Math.max(0, viewportHeight - margin * 2))
  return { x: Math.max(margin, Math.min(x, viewportWidth - w - margin)),
    y: Math.max(margin, Math.min(y, viewportHeight - h - margin)) }
}

/** 动态槽位：未选中完整任务时插入任务；选中时原位变成加入待办提醒。 */
export function dynamicMenuSlot(state: NoteMenuState): { action: "insertTask" | "addTodo"; label: string } {
  const adding = state.contextInSelection && state.selectedTaskCount > 0
  return adding
    ? { action: "addTodo", label: NOTE_MENU_TEXT.addTodo }
    : { action: "insertTask", label: NOTE_MENU_TEXT.insertTask }
}

export function buildNoteMenu(state: NoteMenuState): NoteMenuEntry[] {
  const slot = dynamicMenuSlot(state)
  return [
    { kind: "header", label: NOTE_MENU_TEXT.format },
    { kind: "item", label: NOTE_MENU_TEXT.bold, action: "bold" },
    { kind: "item", label: NOTE_MENU_TEXT.italic, action: "italic" },
    { kind: "item", label: NOTE_MENU_TEXT.strike, action: "strike" },
    { kind: "item", label: NOTE_MENU_TEXT.heading, action: "heading" },
    { kind: "item", label: NOTE_MENU_TEXT.quote, action: "quote" },
    { kind: "item", label: NOTE_MENU_TEXT.list, action: "list" },
    { kind: "item", label: NOTE_MENU_TEXT.code, action: "code" },
    { kind: "item", label: NOTE_MENU_TEXT.link, action: "link" },
    { kind: "item", label: NOTE_MENU_TEXT.image, action: "image" },
    { kind: "item", label: slot.label, action: slot.action, dynamic: true },
    { kind: "separator" },
    { kind: "header", label: NOTE_MENU_TEXT.text },
    { kind: "item", label: NOTE_MENU_TEXT.copy, action: "copy" },
    { kind: "item", label: NOTE_MENU_TEXT.paste, action: "paste" },
    { kind: "item", label: NOTE_MENU_TEXT.selectAll, action: "selectAll" },
  ]
}

/** 只把完整的 task 块计入选择集合，普通文字/图片/空白一律不算。 */
export function selectedTaskBlocks(blocks: NoteBlock[], selected: ReadonlySet<string>): NoteBlock[] {
  return blocks.filter(block => block.kind === "task" && selected.has(block.id))
}

/**
 * Shift 连选：取锚点与目标之间（含两端）的 task 块。
 * 中间夹着的普通段落不进集合，避免把非任务内容当成待办。
 */
export function rangeTaskIds(blocks: NoteBlock[], anchorId: string, targetId: string): string[] {
  const from = blocks.findIndex(block => block.id === anchorId)
  const to = blocks.findIndex(block => block.id === targetId)
  if (from < 0 || to < 0) return []
  const [start, end] = from <= to ? [from, to] : [to, from]
  return blocks.slice(start, end + 1).filter(block => block.kind === "task").map(block => block.id)
}

/** 右键判定：落点在选中集合内才沿用整组选中，否则按“未选中任务”处理。 */
export function menuStateFor(blocks: NoteBlock[], selected: ReadonlySet<string>, contextBlockId: string | null): NoteMenuState {
  const tasks = selectedTaskBlocks(blocks, selected)
  const contextInSelection = contextBlockId !== null && selected.has(contextBlockId) &&
    tasks.some(block => block.id === contextBlockId)
  return { selectedTaskCount: tasks.length, contextInSelection }
}
