import { ViewportMenu } from "@/components/viewport-menu"
import { copyDataImage, viewOriginal } from "@/lib/image-actions"
import { noteImageData, readCopiedNote } from "@/lib/note-clipboard"
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { open as openDialog } from "@tauri-apps/plugin-dialog"
import { readFile } from "@tauri-apps/plugin-fs"
import { open as openUrl } from "@tauri-apps/plugin-shell"
import { Bold, Heading2, Image as ImageIcon, Italic, List, ListChecks, ListOrdered, Redo2, Undo2, X } from "lucide-react"
import { NoteBatchDialog, type BatchPayload, type BatchResult } from "@/components/note-batch-dialog"
import { createNoteTask, errorText, loadNoteTaskLinks, openNoteTask } from "@/lib/note-todo"
import type { NoteTaskLink } from "@/lib/notes"
import { noteTextOnly } from "@/lib/note-title"
import {
  buildNoteMenu, menuStateFor, rangeTaskIds, selectedTaskBlocks,
  type NoteMenuAction, type NoteMenuState,
} from "@/lib/note-menu"
import {
  blockTitle, continuationOf, createBlock, itemKeysIn, isListItem, newItemKey,
  nextOrderedNumber, parseInline, parseNote, pasteNoteText, splitNoteImage, serializeNote, type BlockKind, type NoteBlock,
} from "@/lib/note-markdown"

type FocusTarget = { id: string; caret: number | "end" }

interface MenuState { range: { start: number; end: number; text: string }; blockId: string; x: number; y: number; image: boolean; state: NoteMenuState; selectedText: string }

/**
 * 便签正文编辑区。
 *
 * 右键菜单对照 PaperTodo @773a7cb 的 Note 菜单（格式 9 项 + 文本 3 项），
 * 只在「格式」组末尾追加一个动态槽位：未选中清单任务时插入待办任务，
 * 选中一项或多项时同一位置变成加入小秘书待办提醒。
 */
export function NoteBody({ pendingEdits, content, onChange, noteId, noteTitle, floating, ensureSaved, onError, activeInputRef, showToolbar, onHideNote, menuTheme }: {
  pendingEdits: { current: Set<Promise<void>> }
  content: string
  onChange: (content: string, immediate?: boolean) => void
  noteId: string
  noteTitle: string
  floating?: boolean
  ensureSaved: () => Promise<void>
  onError: (message: string) => void
  activeInputRef?: { current: HTMLTextAreaElement | null }
  /** 桌面纸片是否显示完整编辑栏；主界面编辑器始终显示 */
  showToolbar?: boolean
  onHideNote?: () => void
  menuTheme?: { paper: string; ink: string }
}) {
  const [blocks, setBlocks] = useState<NoteBlock[]>(() => parseNote(content))
  const [editingId, setEditingId] = useState<string | null>(null)
  const [selected, setSelected] = useState<Set<string>>(new Set())
  const [menu, setMenu] = useState<MenuState | null>(null)
  const [batch, setBatch] = useState<NoteBlock[] | null>(null)
  const [links, setLinks] = useState<Map<string, NoteTaskLink>>(new Map())
  const [notice, setNotice] = useState<{ text: string; taskId?: string } | null>(null)
  const [aiOpen, setAiOpen] = useState(false)

  const serializedRef = useRef(content)
  const blocksRef = useRef(blocks)
  const editingIdRef = useRef<string | null>(null)
  const selectedRef = useRef(selected)
  const anchorRef = useRef<string | null>(null)
  const bodyRef = useRef<HTMLDivElement | null>(null)
  const pendingFocus = useRef<FocusTarget | null>(null)
  const historyRef = useRef<string[]>([])
  const futureRef = useRef<string[]>([])
  const menuRef = useRef<HTMLDivElement | null>(null)
  const menuReturnFocus = useRef<HTMLElement | null>(null)

  // 外部改动（AI 采用、另一窗口编辑、撤销恢复）才重新解析；自身输入不回灌。
  useEffect(() => {
    if (content === serializedRef.current) return
    serializedRef.current = content
    setBlocks(parseNote(content))
  }, [content])

  const undoRef = useRef<() => void>(() => {})
  const redoRef = useRef<() => void>(() => {})

  const commit = useCallback((next: NoteBlock[], immediate = false) => {
    const serialized = serializeNote(next)
    serializedRef.current = serialized
    blocksRef.current = next
    setBlocks(next)
    onChange(serialized, immediate)
  }, [onChange])

  const snapshot = useCallback(() => {
    historyRef.current = [...historyRef.current.slice(-49), serializedRef.current]
    futureRef.current = []
  }, [])

  const undo = useCallback(() => {
    const previous = historyRef.current.pop()
    if (previous === undefined) return
    futureRef.current = [...futureRef.current, serializedRef.current]
    serializedRef.current = previous
    setBlocks(parseNote(previous))
    setEditingId(null)
    onChange(previous, true)
  }, [onChange])

  const redo = useCallback(() => {
    const next = futureRef.current.pop()
    if (next === undefined) return
    historyRef.current = [...historyRef.current, serializedRef.current]
    serializedRef.current = next
    setBlocks(parseNote(next))
    setEditingId(null)
    onChange(next, true)
  }, [onChange])

  // 渲染提交后同步最新值，供事件回调使用（避免渲染期写 ref）
  useEffect(() => {
    blocksRef.current = blocks
    editingIdRef.current = editingId
    selectedRef.current = selected
    undoRef.current = undo
    redoRef.current = redo
  }, [blocks, editingId, selected, undo, redo])

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setSelected(new Set())
        anchorRef.current = null
      }
      if (!(event.ctrlKey || event.metaKey)) return
      const target = event.target as HTMLElement | null
      const tag = target?.tagName
      const typing = tag === "TEXTAREA" || (tag === "INPUT" && (target as HTMLInputElement).type !== "checkbox")
      if (typing) return
      const key = event.key.toLowerCase()
      if (key === "z" && !event.shiftKey) { event.preventDefault(); undoRef.current() }
      else if ((key === "z" && event.shiftKey) || key === "y") { event.preventDefault(); redoRef.current() }
    }
    window.addEventListener("keydown", handler)
    return () => window.removeEventListener("keydown", handler)
  }, [])

  const refreshLinks = useCallback(async (pruneContent = false) => {
    try {
      const map = await loadNoteTaskLinks(noteId, pruneContent ? itemKeysIn(serializedRef.current) : undefined)
      setLinks(map)
    } catch {
      // 关联读取失败不影响正文编辑，创建待办时会单独提示原因
    }
  }, [noteId])

  useEffect(() => { void refreshLinks(true) }, [refreshLinks])

  useEffect(() => {
    if (!notice) return
    const timer = window.setTimeout(() => setNotice(null), 9000)
    return () => window.clearTimeout(timer)
  }, [notice])

  useEffect(() => {
    if (!menu) return
    const onBlur = () => setMenu(null)
    window.addEventListener("blur", onBlur)
    const onPointer = (event: MouseEvent) => {
      if (menuRef.current?.contains(event.target as Node)) return
      setMenu(null)
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return
      event.preventDefault()
      setMenu(null)
      if (menuReturnFocus.current?.isConnected && menuReturnFocus.current !== document.body) menuReturnFocus.current.focus()
      else if (!menu.image) startEdit(menu.blockId, "end")
    }
    window.addEventListener("mousedown", onPointer)
    window.addEventListener("keydown", onKey)
    return () => { window.removeEventListener("blur", onBlur); window.removeEventListener("mousedown", onPointer); window.removeEventListener("keydown", onKey) }
  }, [menu])

  const inputFor = (id: string) =>
    bodyRef.current?.querySelector<HTMLTextAreaElement>(`textarea[data-block-id="${id}"]`) ?? null

  useLayoutEffect(() => {
    bodyRef.current?.querySelectorAll<HTMLTextAreaElement>("textarea.note-block-input").forEach(element => {
      element.style.height = "0px"
      element.style.height = `${element.scrollHeight}px`
    })
    const pending = pendingFocus.current
    if (!pending) return
    const element = inputFor(pending.id)
    if (!element) return
    pendingFocus.current = null
    element.focus()
    const caret = pending.caret === "end" ? element.value.length : Math.max(0, Math.min(pending.caret, element.value.length))
    element.setSelectionRange(caret, caret)
  }, [blocks, editingId])

  const startEdit = (id: string, caret: number | "end" = "end") => {
    if (editingIdRef.current === id) {
      const element = inputFor(id)
      if (element) {
        element.focus()
        const at = caret === "end" ? element.value.length : caret
        element.setSelectionRange(at, at)
      }
      return
    }
    pendingFocus.current = { id, caret }
    setEditingId(id)
  }

  const updateText = (id: string, text: string) => {
    commit(blocksRef.current.map(block => block.id === id ? { ...block, kind: block.kind === "blank" && text ? "paragraph" : block.kind, text } : block))
  }

  const toggleTask = (block: NoteBlock) => {
    snapshot()
    commit(blocksRef.current.map(item => item.id === block.id ? { ...item, checked: !item.checked } : item), true)
  }

  const onKeyDown = (event: React.KeyboardEvent<HTMLTextAreaElement>, block: NoteBlock, index: number) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return
    const element = event.currentTarget
    const start = element.selectionStart
    const end = element.selectionEnd

    if (event.key === "Enter") {
      event.preventDefault()
      const before = block.text.slice(0, start)
      if (isListItem(block) && !block.text.trim()) {
        // 空白项回车：退出清单，保留这一行继续写普通文字
        const next = blocksRef.current.map(item => item.id === block.id
          ? { ...item, kind: "paragraph" as BlockKind, checked: false, level: 0, number: 1 }
          : item)
        snapshot()
        commit(next)
        startEdit(block.id, 0)
        return
      }
      const continuation = continuationOf(block)
      continuation.text = block.text.slice(end)
      const next = [...blocksRef.current]
      next[index] = { ...block, text: before }
      next.splice(index + 1, 0, continuation)
      snapshot()
      commit(next)
      startEdit(continuation.id, 0)
      return
    }

    if (event.key === "Backspace" && start === 0 && end === 0) {
      if (!block.text) {
        const previous = blocksRef.current[index - 1]
        if (!previous) return
        event.preventDefault()
        snapshot()
        commit(blocksRef.current.filter(item => item.id !== block.id))
        startEdit(previous.id, "end")
        return
      }
      if (isListItem(block)) {
        // 行首退格把清单项变回普通段落，不丢文字
        event.preventDefault()
        snapshot()
        commit(blocksRef.current.map(item => item.id === block.id
          ? { ...item, kind: "paragraph" as BlockKind, checked: false, level: 0, number: 1 }
          : item))
        startEdit(block.id, 0)
      }
    }
  }

  const targetIndex = () => {
    const list = blocksRef.current
    const id = editingIdRef.current
    const found = id ? list.findIndex(block => block.id === id) : -1
    return found >= 0 ? found : list.length - 1
  }

  const applyKind = (kind: BlockKind, targetId?: string) => {
    const list = blocksRef.current
    const found = targetId ? list.findIndex(block => block.id === targetId) : -1
    if (found < 0) {
      // 没有光标时：复用末尾空行，否则在末尾新建一条并聚焦
      const last = list[list.length - 1]
      snapshot()
      if (last && (last.kind === "blank" || (last.kind === "paragraph" && !last.text.trim()))) {
        const converted = { ...last, kind, checked: false, level: kind === "heading" ? 2 : 0, number: 1 }
        commit(list.map(block => block.id === last.id ? converted : block))
        startEdit(converted.id, 0)
        return
      }
      const created = createBlock(kind)
      commit([...list, created])
      startEdit(created.id, 0)
      return
    }
    const block = list[found]
    snapshot()
    const next = [...list]
    const same = block.kind === kind
    next[found] = same
      ? { ...block, kind: "paragraph", checked: false, level: 0, number: 1 }
      : {
          ...block,
          kind,
          checked: false,
          level: kind === "heading" ? 2 : 0,
          number: kind === "ordered" ? nextOrderedNumber(list, found) : 1,
        }
    commit(next)
    startEdit(next[found].id, "end")
  }

  /** 给指定块套行内标记；不在编辑态时包裹整段文字，避免菜单点了没反应。 */
  const wrapInline = (marker: string, targetId?: string) => {
    const id = targetId ?? editingIdRef.current
    if (!id) return
    const block = blocksRef.current.find(item => item.id === id)
    if (!block) return
    const element = editingIdRef.current === id ? inputFor(id) : null
    const start = element ? element.selectionStart : 0
    const end = element ? element.selectionEnd : block.text.length
    const picked = block.text.slice(start, end)
    const wrapped = picked.length > marker.length * 2 &&
      picked.startsWith(marker) && picked.endsWith(marker)
    const text = wrapped
      ? `${block.text.slice(0, start)}${picked.slice(marker.length, picked.length - marker.length)}${block.text.slice(end)}`
      : `${block.text.slice(0, start)}${marker}${picked}${marker}${block.text.slice(end)}`
    snapshot()
    commit(blocksRef.current.map(item => item.id === id ? { ...item, text } : item))
    startEdit(id, wrapped ? start : start + marker.length + picked.length)
  }

  /** 代码块：拆成 ``` / 内容 / ``` 三行，正文里是可移植的 Markdown。 */
  const wrapCodeBlock = (targetId: string) => {
    const list = blocksRef.current
    const index = list.findIndex(block => block.id === targetId)
    if (index < 0) return
    const block = list[index]
    const fenceOpen = createBlock("paragraph", "```")
    const body = createBlock("paragraph", block.text)
    const fenceClose = createBlock("paragraph", "```")
    const next = [...list.slice(0, index), fenceOpen, body, fenceClose, ...list.slice(index + 1)]
    snapshot()
    commit(next)
    startEdit(body.id, 0)
  }

  const insertLink = (targetId: string) => {
    const block = blocksRef.current.find(item => item.id === targetId)
    if (!block) return
    const element = editingIdRef.current === targetId ? inputFor(targetId) : null
    const start = element ? element.selectionStart : block.text.length
    const end = element ? element.selectionEnd : block.text.length
    const labelText = block.text.slice(start, end) || "链接文字"
    const text = `${block.text.slice(0, start)}[${labelText}](https://)${block.text.slice(end)}`
    snapshot()
    commit(blocksRef.current.map(item => item.id === targetId ? { ...item, text } : item))
    startEdit(targetId, start + labelText.length + 3)
  }

  const selectAllIn = (targetId: string) => {
    const element = inputFor(targetId)
    if (element) { element.focus(); element.select(); return }
    // 阅读态下“全选”选中全部清单任务，便于批量加入待办
    const ids = blocksRef.current.filter(block => block.kind === "task").map(block => block.id)
    if (!ids.length) { startEdit(targetId); requestAnimationFrame(() => inputFor(targetId)?.select()); return }
    setSelected(new Set(ids))
    anchorRef.current = ids[0]
  }

  const insertTaskAt = (targetId: string) => {
    const list = blocksRef.current
    const index = list.findIndex(block => block.id === targetId)
    if (index < 0) return
    const block = list[index]
    if (block.kind === "blank" || (block.kind === "paragraph" && !block.text.trim())) {
      const next = [...list]
      next[index] = { ...block, kind: "task", checked: false }
      snapshot()
      commit(next)
      startEdit(next[index].id, "end")
      return
    }
    const element = editingIdRef.current === targetId ? inputFor(targetId) : null
    const start = element ? element.selectionStart : block.text.length
    const end = element ? element.selectionEnd : block.text.length
    const task = { ...createBlock("task"), text: block.text.slice(end) }
    const next = [...list]
    next[index] = { ...block, text: block.text.slice(0, start) }
    next.splice(index + 1, 0, task)
    snapshot()
    commit(next)
    startEdit(task.id, 0)
  }

  const rangeFor = (id: string) => {
    const block = blocksRef.current.find(row => row.id === id)
    const input = inputFor(id)
    const start = input?.selectionStart ?? block?.text.length ?? 0
    return { start, end: input?.selectionEnd ?? start, text: block?.text ?? "" }
  }

  const replaceAt = (id: string, range: ReturnType<typeof rangeFor>, value: string, imageAlt?: string) => {
    const list = blocksRef.current
    const index = list.findIndex(block => block.id === id)
    const block = list[index]
    if (!block || block.text !== range.text) {
      onError("插入位置已变化，请重新粘贴")
      return
    }
    const { start, end } = range
    const result = imageAlt ? splitNoteImage(block, start, end, value, imageAlt)
      : pasteNoteText(block.kind === "image" ? createBlock("paragraph") : block, start, end, value)
    if (block.kind === "image" && !imageAlt) result.rows.unshift(block)
    const next = [...list]
    next.splice(index, 1, ...result.rows)
    snapshot()
    pendingFocus.current = result.focus
    setEditingId(result.focus.id)
    commit(next, true)
  }

  const copyText = async (current: MenuState, cut = false) => {
    const chosen = current.state.contextInSelection ? selectedTaskBlocks(blocksRef.current, selectedRef.current) : []
    const value = current.selectedText || (chosen.length ? chosen.map(item => blockTitle(item)).join("\n") : current.range.text)
    if (!value) return
    try {
      await navigator.clipboard.writeText(value)
      if (cut && current.selectedText) replaceAt(current.blockId, current.range, "")
      else menuReturnFocus.current?.focus({ preventScroll: true })
    } catch (error) { onError(errorText(error)) }
  }

  const track = (work: Promise<void>) => {
    pendingEdits.current.add(work)
    void work.catch(error => onError(errorText(error))).finally(() => pendingEdits.current.delete(work))
  }

  const pasteInto = async ({ blockId, range }: MenuState) => {
    let text = ""
    try {
      const entries = await navigator.clipboard.read()
      for (const entry of entries) {
        if (entry.types.includes("text/html")) {
          text = readCopiedNote(await (await entry.getType("text/html")).text())
          if (text) break
        }
        const type = entry.types.find(t => t.startsWith("image/"))
        if (type) {
          const data = await noteImageData(await entry.getType(type))
          replaceAt(blockId, range, data, "粘贴的图片")
          return
        }
        if (entry.types.includes("text/plain")) text = await (await entry.getType("text/plain")).text()
        if (text) break
      }
    } catch {
      text = await navigator.clipboard.readText()
    }
    if (!text) throw new Error("剪贴板中没有可粘贴的文字或图片")
    replaceAt(blockId, range, text)
  }

  const pickImage = async (id = blocksRef.current[targetIndex()].id) => {
    const range = rangeFor(id)
    const path = await openDialog({ multiple: false, filters: [{ name: "图片", extensions: ["png", "jpg", "jpeg", "webp", "gif", "bmp"] }] })
    if (!path || typeof path !== "string") return
    const bytes = await readFile(path)
    const data = await noteImageData(new Blob([bytes as unknown as BlobPart]))
    replaceAt(id, range, data, path.split(/[\\/]/).pop() || "图片")
  }

  const onPaste = (event: React.ClipboardEvent | ClipboardEvent, block: NoteBlock) => {
    if (!event.clipboardData) return
    const range = rangeFor(block.id)
    const mixed = readCopiedNote(event.clipboardData.getData("text/html"))
    if (mixed) {
      event.preventDefault()
      replaceAt(block.id, range, mixed)
      return
    }
    const file = Array.from(event.clipboardData.items).find(item => item.type.startsWith("image/"))?.getAsFile()
    if (file) {
      event.preventDefault()
      track(noteImageData(file).then(src => replaceAt(block.id, range, src, "粘贴的图片")))
      return
    }
    const text = event.clipboardData.getData("text/plain")
    if (!text || (!/[\r\n]/.test(text) && event.target instanceof HTMLTextAreaElement)) return
    event.preventDefault()
    replaceAt(block.id, range, text)
  }

  useEffect(() => {
    const paste = (e: ClipboardEvent) => {
      if (e.defaultPrevented || e.target !== document.body || batch || menu) return
      const list = blocksRef.current
      onPaste(e, list[list.length - 1])
    }
    window.addEventListener("paste", paste)
    return () => window.removeEventListener("paste", paste)
  })

  const focusEnd = () => {
    const list = blocksRef.current
    const last = list[list.length - 1]
    if (last.kind !== "image") { startEdit(last.id); return }
    const paragraph = createBlock("paragraph")
    commit([...list, paragraph])
    startEdit(paragraph.id)
  }

  const selectRow = (event: React.MouseEvent, block: NoteBlock) => {
    if (block.kind !== "task") {
      setSelected(new Set())
      anchorRef.current = null
      return
    }
    if (event.shiftKey && anchorRef.current) {
      setSelected(new Set(rangeTaskIds(blocksRef.current, anchorRef.current, block.id)))
      return
    }
    setSelected(previous => {
      const next = new Set(previous)
      if (next.has(block.id)) next.delete(block.id)
      else next.add(block.id)
      return next
    })
    anchorRef.current = block.id
  }

  const openMenu = (event: React.MouseEvent, block: NoteBlock) => {
    event.preventDefault()
    const state = menuStateFor(blocksRef.current, selectedRef.current, block.id)
    const image = block.kind === "image"
    const range = rangeFor(block.id)
    const selection = window.getSelection()
    const picked = selection && !selection.isCollapsed && bodyRef.current?.contains(selection.anchorNode) &&
      bodyRef.current.contains(selection.focusNode) && selection.containsNode(event.currentTarget, true)
      ? selection.toString() : ""
    const selectedText = range.text.slice(range.start, range.end) || picked
    menuReturnFocus.current = document.activeElement instanceof HTMLElement ? document.activeElement : null
    setAiOpen(false)
    setMenu({
      blockId: block.id,
      x: event.clientX,
      y: event.clientY,
      image,
      state,
      selectedText, range,
    })
    if (!image) void refreshLinks()
  }

  useEffect(() => {
    if (!menu) return
    menuRef.current?.querySelector<HTMLButtonElement>('[role="menuitem"]')?.focus({ preventScroll: true })
  }, [menu?.blockId])

  useLayoutEffect(() => {
    if (aiOpen) menuRef.current?.querySelector(".note-menu-child:last-child")?.scrollIntoView({ block: "nearest" })
  }, [aiOpen])

  const openBatch = () => {
    const tasks = selectedTaskBlocks(blocksRef.current, selectedRef.current)
    if (!tasks.length) return
    setBatch(tasks)
  }

  const removeBlock = (block: NoteBlock) => {
    const list = blocksRef.current
    snapshot()
    commit(list.length === 1 ? [createBlock("paragraph")] : list.filter(item => item.id !== block.id), true)
    setMenu(null)
  }

  const copyImage = (block: NoteBlock) => copyDataImage(block.src ?? "").catch(error => onError(errorText(error)))

  const submitBatch = async (payload: BatchPayload[]): Promise<BatchResult[]> => {
    const list = blocksRef.current
    const markerById = new Map<string, string>()
    let next = list
    for (const row of payload) {
      const block = next.find(item => item.id === row.key)
      if (!block) continue
      let marker = block.marker
      if (!marker) {
        marker = newItemKey()
        next = next.map(item => item.id === block.id ? { ...item, marker } : item)
      }
      markerById.set(row.key, marker)
    }
    if (next !== list) {
      snapshot()
      commit(next, true)
    }
    await ensureSaved()

    const results: BatchResult[] = []
    for (const row of payload) {
      const marker = markerById.get(row.key)
      if (!marker) {
        results.push({ key: row.key, ok: false, error: "清单项已不存在，请重新选择" })
        continue
      }
      try {
        const task = await createNoteTask({
          noteId, noteTitle, itemKey: marker, title: row.title, time: row.time, allowDuplicate: row.allowDuplicate,
        })
        setLinks(previous => new Map(previous).set(marker as string, {
          note_id: noteId, item_key: marker as string, task_id: task.id, title: task.title, created_at: Date.now(),
        }))
        results.push({ key: row.key, ok: true, taskId: task.id })
      } catch (error) {
        results.push({ key: row.key, ok: false, error: errorText(error) })
      }
    }
    return results
  }

  /** 便签右键 AI：有选区时只发选区，否则发送整篇正文；不改写便签。 */
  const runNoteAi = (action: "note_key_points" | "note_actions", block: NoteBlock | null) => {
    const element = editingIdRef.current ? inputFor(editingIdRef.current) : null
    const picked = menu?.selectedText || (element && element.selectionEnd > element.selectionStart
      ? element.value.slice(element.selectionStart, element.selectionEnd)
      : "")
    const fullSource = serializedRef.current
    const scoped = noteTextOnly(picked.trim() || (block && block.kind !== "image" ? fullSource : ""))
    if (!scoped) { setMenu(null); onError("当前便签没有可处理的文字"); return }
    setMenu(null)
    void ensureSaved().then(() => invoke("open_ai_reply_window", {
      text: scoped, source: "note", noteId, action, noteSnapshot: fullSource,
    })).catch(error => onError(errorText(error)))
  }

  const runAction = (action: NoteMenuAction) => {
    const current = menu
    setMenu(null)
    if (!current) return
    switch (action) {
      case "bold": wrapInline("**", current.blockId); break
      case "italic": wrapInline("*", current.blockId); break
      case "strike": wrapInline("~~", current.blockId); break
      case "heading": applyKind("heading", current.blockId); break
      case "quote": applyKind("quote", current.blockId); break
      case "list": applyKind("bullet", current.blockId); break
      case "code": wrapCodeBlock(current.blockId); break
      case "link": insertLink(current.blockId); break
      case "image": track(pickImage(current.blockId)); break
      case "insertTask": insertTaskAt(current.blockId); break
      case "addTodo": openBatch(); break
      case "copy": void copyText(current); break
      case "paste": track(pasteInto(current)); break
      case "selectAll": selectAllIn(current.blockId); break
    }
  }

  const menuBlock = menu ? blocks.find(block => block.id === menu.blockId) : null
  const batchItems = batch ? batch.map(block => {
    const link = block.marker ? links.get(block.marker) : undefined
    return {
      key: block.id,
      title: blockTitle(block),
      linked: link ? { taskId: link.task_id, title: link.title } : undefined,
    }
  }) : []
  const editingKind = editingId ? blocks.find(block => block.id === editingId)?.kind ?? null : null

  return <div className="note-body-wrap flex min-h-0 flex-1 flex-col">
    {/* 桌面纸片默认不显示格式工具栏，也不预留高度；主界面编辑器始终保留完整工具栏 */}
    {(!floating || showToolbar) && <div className="note-toolbar" role="toolbar" aria-label="插入与格式">
      <button type="button" className={`note-tool ${editingKind === "bullet" ? "is-on" : ""}`} title="项目列表"
        aria-label="插入项目列表" onMouseDown={event => event.preventDefault()} onClick={() => applyKind("bullet")}><List className="h-3.5 w-3.5" /></button>
      <button type="button" className={`note-tool ${editingKind === "ordered" ? "is-on" : ""}`} title="编号列表"
        aria-label="插入编号列表" onMouseDown={event => event.preventDefault()} onClick={() => applyKind("ordered")}><ListOrdered className="h-3.5 w-3.5" /></button>
      <button type="button" className={`note-tool note-tool-wide ${editingKind === "task" ? "is-on" : ""}`} title="插入勾选清单：点击方框即可勾选"
        aria-label="插入勾选清单" onMouseDown={event => event.preventDefault()} onClick={() => applyKind("task")}>
        <ListChecks className="h-3.5 w-3.5" /><span className="note-tool-text">清单</span>
      </button>
      <span className="note-tool-divider" aria-hidden="true" />
      <button type="button" className={`note-tool ${editingKind === "heading" ? "is-on" : ""}`} title="标题"
        aria-label="设为标题" onMouseDown={event => event.preventDefault()} onClick={() => applyKind("heading")}><Heading2 className="h-3.5 w-3.5" /></button>
      <button type="button" className="note-tool" title="加粗" aria-label="加粗"
        onMouseDown={event => event.preventDefault()} onClick={() => wrapInline("**")}><Bold className="h-3.5 w-3.5" /></button>
      <button type="button" className="note-tool" title="斜体" aria-label="斜体"
        onMouseDown={event => event.preventDefault()} onClick={() => wrapInline("*")}><Italic className="h-3.5 w-3.5" /></button>
      <button type="button" className="note-tool" title="插入图片" aria-label="插入图片"
        onMouseDown={event => event.preventDefault()} onClick={() => track(pickImage())}><ImageIcon className="h-3.5 w-3.5" /></button>
      <span className="note-tool-divider" aria-hidden="true" />
      <button type="button" className="note-tool" title="撤销（勾选、插入、回车等操作）" aria-label="撤销"
        onMouseDown={event => event.preventDefault()} onClick={undo}><Undo2 className="h-3.5 w-3.5" /></button>
      <button type="button" className="note-tool" title="重做" aria-label="重做"
        onMouseDown={event => event.preventDefault()} onClick={redo}><Redo2 className="h-3.5 w-3.5" /></button>
    </div>}
    <div ref={bodyRef} tabIndex={-1}
      onClick={e => { if (e.target === e.currentTarget) focusEnd() }}
      onContextMenu={e => { if (e.target === e.currentTarget) openMenu(e, blocks[blocks.length - 1]) }}
      onPaste={e => onPaste(e, blocks[targetIndex()])} className={`note-body min-h-0 flex-1 overflow-y-auto ${floating ? "note-body-floating" : ""}`}>
      {blocks.map((block, index) => <div key={block.id}
        className={`note-block note-block-${block.kind} ${block.checked ? "is-checked" : ""} ${selected.has(block.id) ? "is-selected" : ""}`}
        data-kind={block.kind}
        onContextMenu={event => openMenu(event, block)}
        onClick={event => {
          if (block.kind === "image") return
          const target = event.target as HTMLElement
          if (target.tagName === "TEXTAREA" || target.tagName === "INPUT") return
          if (event.ctrlKey || event.metaKey || event.shiftKey) { selectRow(event, block); return }
          if (selectedRef.current.size) { setSelected(new Set()); anchorRef.current = null }
          if (!window.getSelection()?.isCollapsed && window.getSelection()?.containsNode(event.currentTarget, true)) return
          if (editingId !== block.id) {
            const point = document.caretRangeFromPoint(event.clientX, event.clientY)
            const raw = target.closest(".note-block-text")
            if (raw && raw.textContent === block.text && point && raw.contains(point.startContainer)) {
              const prefix = document.createRange()
              prefix.selectNodeContents(raw)
              prefix.setEnd(point.startContainer, point.startOffset)
              startEdit(block.id, prefix.toString().length)
            } else startEdit(block.id, "end")
          }
        }}>
        {block.kind === "task" && <input type="checkbox" className="note-check" checked={block.checked}
          aria-label={block.checked ? "标记为未完成" : "标记为已完成"}
          onChange={() => toggleTask(block)} onClick={event => event.stopPropagation()} />}
        {block.kind === "bullet" && <span className="note-glyph" aria-hidden="true">•</span>}
        {block.kind === "ordered" && <span className="note-glyph" aria-hidden="true">{block.number}{block.delimiter}</span>}
        {block.kind === "image"
          ? <img title="点击全屏查看原图" onClick={() => void viewOriginal({ data: block.src || "" }).catch(e => onError(String(e)))} className="note-image" src={block.src} alt={block.alt || "便签图片"} draggable={false} />
          : editingId === block.id
            ? <textarea className="note-block-input" value={block.text} rows={1} data-block-id={block.id}
                aria-label="便签内容" placeholder={placeholderFor(block)}
                onChange={event => updateText(block.id, event.target.value)}
                onKeyDown={event => onKeyDown(event, block, index)}
                onFocus={event => { if (activeInputRef) activeInputRef.current = event.currentTarget }}
                onBlur={event => {
                  if (event.relatedTarget && menuRef.current?.contains(event.relatedTarget as Node)) return
                  if (activeInputRef) activeInputRef.current = null
                  setEditingId(current => current === block.id ? null : current)
                }} />
            : <span className="note-block-text" data-placeholder={placeholderFor(block)}>{renderInline(block.text)}</span>}
      </div>)}
    </div>
    {notice && <div className="note-notice" role="status">
      <span className="min-w-0 flex-1 truncate">{notice.text}</span>
      {notice.taskId && <button type="button" className="note-notice-action" onClick={() => void openNoteTask(notice.taskId as string)}>在主界面查看待办</button>}
      <button type="button" className="note-notice-close" aria-label="关闭提示" onClick={() => setNotice(null)}><X className="h-3 w-3" /></button>
    </div>}
    {menu && menuBlock && <ViewportMenu menuRef={menuRef} x={menu.x} y={menu.y} className="note-menu" role="menu" onKeyDown={event => {
      const buttons = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)'))
      const index = buttons.indexOf(document.activeElement as HTMLButtonElement)
      if (["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key) && buttons.length) {
        event.preventDefault()
        const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1
          : (index + (event.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length
        buttons[next].focus()
      }
      if (event.key === "ArrowRight" && document.activeElement?.getAttribute("aria-haspopup") === "menu") {
        event.preventDefault(); setAiOpen(true)
      }
      if (event.key === "ArrowLeft" && aiOpen) { event.preventDefault(); setAiOpen(false) }
    }}
      style={{
        width: 202,
        ["--note-menu-bg" as string]: menuTheme?.paper,
        ["--note-menu-ink" as string]: menuTheme?.ink,
      }}>
      {menu.image
        ? <>
            <button type="button" role="menuitem" className="note-menu-item"
              onClick={() => { void copyImage(menuBlock); setMenu(null) }}>复制图片</button>
            <button type="button" role="menuitem" className="note-menu-item is-danger" onClick={() => removeBlock(menuBlock)}>删除图片引用</button>
          </>
        : <>
            <div className="note-menu-tools">
              <button role="menuitem" type="button" onClick={() => runAction("copy")}>复制</button>
              <button role="menuitem" type="button" disabled={menu.range.start === menu.range.end} onClick={() => { setMenu(null); void copyText(menu, true) }}>剪切</button>
              <button role="menuitem" type="button" onClick={() => runAction("paste")}>粘贴</button>
              <button role="menuitem" type="button" onClick={() => runAction("selectAll")}>全选</button>
            </div>
            <div className="note-menu-grid">
            {buildNoteMenu(menu.state).filter(entry => entry.kind === "item" && !["copy", "paste", "selectAll"].includes(entry.action || "")).map((entry, index) => {
              if (entry.kind === "header") return <div key={index} className="note-menu-header">{entry.label}</div>
              if (entry.kind === "separator") return <div key={index} className="note-menu-sep" role="separator" />
              return <button key={index} type="button" role="menuitem" className={`note-menu-item ${entry.dynamic ? "is-dynamic" : ""}`}
                onClick={() => runAction(entry.action as NoteMenuAction)}>{entry.label}</button>
            })}
            </div>
            {onHideNote && <>
              <div className="note-menu-sep" role="separator" />
              <button type="button" role="menuitem" className="note-menu-item"
                onClick={() => { setMenu(null); onHideNote() }}>临时隐藏此便签</button>
            </>}
            <div className="note-menu-sep" role="separator" />
            <button type="button" role="menuitem" aria-haspopup="menu" aria-expanded={aiOpen}
              className="note-menu-item note-menu-sub"
              onClick={() => setAiOpen(open => !open)}>AI 处理<span className="note-menu-caret">{aiOpen ? "▾" : "›"}</span></button>
            {aiOpen && <>
              <button type="button" role="menuitem" className="note-menu-item note-menu-child"
                onClick={() => runNoteAi("note_key_points", menuBlock)}>要点总结</button>
              <button type="button" role="menuitem" className="note-menu-item note-menu-child"
                onClick={() => runNoteAi("note_actions", menuBlock)}>行动建议</button>
            </>}
          </>}
    </ViewportMenu>}
    {batch && <NoteBatchDialog items={batchItems} floating={floating}
      onCancel={() => setBatch(null)}
      onSubmit={submitBatch}
      onOpenTask={taskId => { void openNoteTask(taskId).catch(error => onError(errorText(error))) }}
      onCreated={count => {
        setBatch(null)
        setSelected(new Set())
        setNotice({ text: `已加入 ${count} 条待办提醒` })
      }} />}
  </div>
}

function placeholderFor(block: NoteBlock): string {
  if (block.kind === "task") return "清单项"
  if (block.kind === "bullet") return "列表项"
  if (block.kind === "ordered") return "编号项"
  if (block.kind === "heading") return "标题"
  return "在这里记下内容…"
}

function renderInline(text: string) {
  if (!text) return null
  return parseInline(text).map((token, index) => {
    if (token.kind === "bold") return <strong key={index}>{token.text}</strong>
    if (token.kind === "italic") return <em key={index}>{token.text}</em>
    if (token.kind === "strike") return <s key={index}>{token.text}</s>
    if (token.kind === "code") return <code key={index} className="note-code">{token.text}</code>
    if (token.kind === "link") {
      if (!/^https?:\/\//i.test(token.href)) return <span key={index}>{token.text}</span>
      return <a key={index} href={token.href} className="note-link"
        onClick={event => { event.preventDefault(); event.stopPropagation(); void openUrl(token.href).catch(() => {}) }}>{token.text}</a>
    }
    return <span key={index}>{token.text}</span>
  })
}
