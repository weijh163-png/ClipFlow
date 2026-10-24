import { invoke } from "@tauri-apps/api/core"

export interface Note {
  id: string
  title: string
  content: string
  category: string | null
  created_at: number
  updated_at: number
  pinned: boolean
  auto_hide: boolean
  opacity: number
  color: NoteColor
  detached: boolean
  x: number | null
  y: number | null
  width: number | null
  height: number | null
}

export const listNotes = () => invoke<Note[]>("notes_list")
export const getNote = (id: string) => invoke<Note>("notes_get", { id })
export const createNote = () => invoke<Note>("notes_create")
export const newNoteDraft = (): Note => ({
  id: crypto.randomUUID(), title: "", content: "", category: null,
  created_at: Date.now(), updated_at: 0, pinned: false, auto_hide: false,
  opacity: 1, color: "yellow", detached: false,
  x: null, y: null, width: null, height: null,
})
export const discardBlankNote = (id: string) => invoke<boolean>("notes_discard_blank", { id })
export const updateNote = (note: Pick<Note, "id" | "title" | "content" | "category" | "updated_at">) =>
  invoke<Note>("notes_update", { note })
export const deleteNote = (id: string) => invoke<void>("notes_delete", { id })
export const setNoteOptions = (id: string, pinned: boolean, autoHide: boolean) =>
  invoke<Note>("notes_options", { id, pinned, autoHide })
export const setNoteColor = (id: string, color: NoteColor) =>
  invoke<Note>("notes_set_color", { id, color })
export const setNoteOpacity = (id: string, opacity: number) =>
  invoke<Note>("notes_set_opacity", { id, opacity })
export const openNoteWindow = (id: string, from?: string) =>
  invoke<void>("notes_open_window", { id, from: from ?? null })

export const NOTE_COLORS = {
  yellow: { label: "奶油黄", paper: "#fff8dd", ink: "#423a26", dot: "#e4bc6d" },
  pink: { label: "浅玫瑰", paper: "#fbeae8", ink: "#493434", dot: "#d9a2a0" },
  blue: { label: "雾蓝", paper: "#eaf2f5", ink: "#304550", dot: "#94b9c8" },
  green: { label: "鼠尾草", paper: "#eaf2e8", ink: "#30483a", dot: "#9bbfa1" },
  purple: { label: "灰紫", paper: "#f0edf5", ink: "#403b50", dot: "#b6a8cb" },
} as const
export type NoteColor = keyof typeof NOTE_COLORS
export const noteColor = (value: string) => NOTE_COLORS[value as NoteColor] ?? NOTE_COLORS.yellow

export type NoteAiAction = "note_tidy" | "note_summary" | "note_checklist"
export const transformNote = (action: NoteAiAction, text: string) =>
  invoke<{ output: string; model: string }>("note_ai_transform", { action, text })

/** 便签清单项与正式待办的关联，只存放在便签专属数据区。 */
export interface NoteTaskLink {
  note_id: string
  item_key: string
  task_id: string
  title: string
  created_at: number
}

export const listNoteTaskLinks = (id: string) => invoke<NoteTaskLink[]>("notes_task_links", { id })
export const setNoteTaskLink = (noteId: string, itemKey: string, taskId: string, title: string) =>
  invoke<void>("notes_task_link_set", { noteId, itemKey, taskId, title })
export const removeNoteTaskLink = (noteId: string, itemKey: string) =>
  invoke<void>("notes_task_link_remove", { noteId, itemKey })
