import { invoke } from "@tauri-apps/api/core"
import { emit } from "@tauri-apps/api/event"
import { loadTasks, saveTask } from "@/lib/db"
import type { Task } from "@/components/task-card"
import { listNoteTaskLinks, removeNoteTaskLink, setNoteTaskLink, type NoteTaskLink } from "@/lib/notes"

/**
 * 便签 -> 正式待办的适配层。
 *
 * 写入只走现有 `saveTask`（与待办页面 handleAddTask 同一入口），不新增
 * 待办引擎、不改 tasks 表结构；来源关联记在便签专属的 note_task_links。
 */

export function errorText(error: unknown): string {
  const text = String(error ?? "")
  return text.replace(/^Error:\s*/, "") || "未知错误"
}

export interface NoteTaskDraft {
  noteId: string
  noteTitle: string
  itemKey: string
  title: string
  /** 提醒时间，同时也是待办截止时间，沿用原有提醒机制 */
  time: Date
  allowDuplicate?: boolean
}

/**
 * 读取当前便签的关联，并清理两类失效关联：
 * 正式待办已被删除、清单项已从正文删除。清理不会删除任何待办。
 */
export async function loadNoteTaskLinks(noteId: string, liveKeys?: Set<string>): Promise<Map<string, NoteTaskLink>> {
  const [links, tasks] = await Promise.all([listNoteTaskLinks(noteId), loadTasks()])
  const existing = new Set(tasks.map(task => task.id))
  const result = new Map<string, NoteTaskLink>()
  for (const link of links) {
    if (!existing.has(link.task_id) || (liveKeys && !liveKeys.has(link.item_key))) {
      void removeNoteTaskLink(noteId, link.item_key).catch(() => {})
      continue
    }
    result.set(link.item_key, link)
  }
  return result
}

/** 通过现有待办创建接口新增一条提醒待办，并记录来源关联。 */
export async function createNoteTask(draft: NoteTaskDraft): Promise<Task> {
  const title = draft.title.trim()
  if (!title) throw new Error("请填写待办内容")
  if (Number.isNaN(draft.time.getTime())) throw new Error("提醒时间无效")

  const task: Task = {
    id: crypto.randomUUID(),
    title,
    description: `来自便签：${draft.noteTitle.trim() || "便签"}`,
    deadline: draft.time,
    deadlineDateOnly: false,
    completed: false,
    category: "general",
    createdAt: new Date(),
    isImportant: false,
    isUrgent: false,
    reminder: { enabled: true, time: draft.time },
    // 复用 tasks.source_key 的既有去重语义，不新增字段
    sourceKey: draft.allowDuplicate ? undefined : `note:${draft.noteId}:${draft.itemKey}`,
  }

  // 先落关联再创建待办：便签尚未保存时立即失败，不会留下孤儿待办。
  await setNoteTaskLink(draft.noteId, draft.itemKey, task.id, title)
  try {
    await saveTask(task)
  } catch (error) {
    await removeNoteTaskLink(draft.noteId, draft.itemKey).catch(() => {})
    throw error
  }
  return task
}

/** 复用现有待办页面定位事项：先唤起主窗口，再走 view-todo-task 导航。 */
export async function openNoteTask(taskId: string): Promise<void> {
  await invoke("show_main_window").catch(() => {})
  await emit("view-todo-task", taskId)
}
