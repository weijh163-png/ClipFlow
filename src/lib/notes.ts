import { invoke } from "@tauri-apps/api/core"
import type { NoteColor } from "@/lib/note-colors"
import type { NoteDisplayMode } from "@/lib/note-display"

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
  display_mode: NoteDisplayMode
  hover_inactive_pct: number
  full_editor: boolean
  privacy_local: boolean
}

export const listNotes = () => invoke<Note[]>("notes_list")
export const getNote = (id: string) => invoke<Note>("notes_get", { id })
export const createNote = () => invoke<Note>("notes_create")
export const newNoteDraft = (): Note => ({
  id: crypto.randomUUID(), title: "", content: "", category: null,
  created_at: Date.now(), updated_at: 0, pinned: false, auto_hide: false,
  opacity: 1, color: "yellow", detached: false,
  x: null, y: null, width: null, height: null,
  display_mode: "normal", hover_inactive_pct: 3, full_editor: false, privacy_local: false,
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
export const setNoteDisplay = (id: string, mode: NoteDisplayMode) =>
  invoke<Note>("notes_set_display", { id, mode })
export const setNoteHoverPct = (id: string, pct: number) =>
  invoke<Note>("notes_set_hover_pct", { id, pct })
export const setNoteFullEditor = (id: string, visible: boolean) =>
  invoke<Note>("notes_set_full_editor", { id, visible })
/** 只改窗口原生透明度，用于鼠标感应的淡入淡出，不写数据库 */
export const setNoteWindowAlpha = (id: string, alpha: number) =>
  invoke<void>("notes_set_window_alpha", { id, alpha })
export const setNotePrivacy = (id: string, hidden: boolean) =>
  invoke<void>("notes_set_privacy", { id, hidden })
export const togglePrivacyAll = () => invoke<boolean>("notes_privacy_toggle_all")

export interface PrivacyStatus {
  all_hidden: boolean
  local_hidden: string[]
  shortcut_ok: boolean
  shortcut_error: string | null
}
export const privacyStatus = () => invoke<PrivacyStatus>("notes_privacy_status")
export const openNoteWindow = (id: string, from?: string) =>
  invoke<void>("notes_open_window", { id, from: from ?? null })

export { NOTE_COLORS, noteColor } from "@/lib/note-colors"
export type { NoteColor } from "@/lib/note-colors"

export type NoteAiAction = "note_tidy" | "note_summary" | "note_checklist"
export const transformNote = (action: NoteAiAction, text: string) =>
  invoke<{ output: string; model: string }>("note_ai_transform", { action, text, requestId: null })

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
