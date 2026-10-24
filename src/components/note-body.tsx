import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react"
import { open as openDialog } from "@tauri-apps/plugin-dialog"
import { readFile } from "@tauri-apps/plugin-fs"
import { open as openUrl } from "@tauri-apps/plugin-shell"
import { Bold, Heading2, Image as ImageIcon, Italic, List, ListChecks, ListOrdered, Redo2, Undo2, X } from "lucide-react"
import { NoteTaskDialog } from "@/components/note-task-dialog"
import { createNoteTask, errorText, loadNoteTaskLinks, openNoteTask } from "@/lib/note-todo"
import type { NoteTaskLink } from "@/lib/notes"
import {
  blockTitle, continuationOf, createBlock, formatReminderLabel,
  itemKeysIn, isListItem, newItemKey, nextOrderedNumber, parseInline, parseNote, serializeNote,
  type BlockKind, type NoteBlock,
} from "@/lib/note-markdown"

type FocusTarget = { id: string; caret: number | "end" }

interface MenuState { blockId: string; x: number; y: number }
interface DialogState { blockId: string; existing?: NoteTaskLink }

/**
 * 便签正文编辑区：按行渲染 Markdown 块，勾选清单直接点击、回车续行，
 * 右键清单项可加入现有待办提醒。正文仍以 Markdown 文本保存。
 */
export function NoteBody({ content, onChange, noteId, noteTitle, floating, ensureSaved, onError, activeInputRef }: {
  content: string
  onChange: (content: string, immediate?: boolean) => void
  noteId: string
  noteTitle: string
  floating?: boolean
  ensureSaved: () => Promise<void>
  onError: (message: string) => void
  activeInputRef?: { current: HTMLTextAreaElement | null }
}) {
  const [blocks, setBlocks] = useState<NoteBlock[]>(() => parseNote(content))
  const [editingId, setEditingId] = useState<string | null>(null)
  const [menu, setMenu] = useState<MenuState | null>(null)
  const [dialog, setDialog] = useState<DialogState | null>(null)
  const [links, setLinks] = useState<Map<string, NoteTaskLink>>(new Map())
  const [notice, setNotice] = useState<{ text: string; taskId: string } | null>(null)

  const serializedRef = useRef(content)
  const blocksRef = useRef(blocks)
  blocksRef.current = blocks
  const editingIdRef = useRef<string | null>(null)
  editingIdRef.current = editingId
  const textRefs = useRef(new Map<string, HTMLTextAreaElement>())
  const refCallbacks = useRef(new Map<string, (element: HTMLTextAreaElement | null) => void>())
  const pendingFocus = useRef<FocusTarget | null>(null)
  const historyRef = useRef<string[]>([])
  const futureRef = useRef<string[]>([])
  const menuRef = useRef<HTMLDivElement | null>(null)

  // 外部改动（AI 采用、另一窗口编辑、撤销恢复）才重新解析；自身输入不回灌。
  useEffect(() => {
    if (content === serializedRef.current) return
    serializedRef.current = content
    setBlocks(parseNote(content))
  }, [content])

  const commit = useCallback((next: NoteBlock[], immediate = false) => {
    const serialized = serializeNote(next)
    serializedRef.current = serialized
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

  const undoRef = useRef(undo)
  undoRef.current = undo
  const redoRef = useRef(redo)
  redoRef.current = redo

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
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
    const onPointer = (event: MouseEvent) => {
      if (menuRef.current?.contains(event.target as Node)) return
      setMenu(null)
    }
    const onKey = (event: KeyboardEvent) => { if (event.key === "Escape") setMenu(null) }
    window.addEventListener("mousedown", onPointer)
    window.addEventListener("keydown", onKey)
    return () => { window.removeEventListener("mousedown", onPointer); window.removeEventListener("keydown", onKey) }
  }, [menu])

  const textRef = (id: string) => {
    const cached = refCallbacks.current.get(id)
    if (cached) return cached
    const callback = (element: HTMLTextAreaElement | null) => {
      if (element) textRefs.current.set(id, element)
      else textRefs.current.delete(id)
    }
    refCallbacks.current.set(id, callback)
    return callback
  }

  useLayoutEffect(() => {
    textRefs.current.forEach(element => {
      element.style.height = "0px"
      element.style.height = `${element.scrollHeight}px`
    })
    const pending = pendingFocus.current
    if (!pending) return
    const element = textRefs.current.get(pending.id)
    if (!element) return
    pendingFocus.current = null
    element.focus()
    const caret = pending.caret === "end" ? element.value.length : Math.max(0, Math.min(pending.caret, element.value.length))
    element.setSelectionRange(caret, caret)
  }, [blocks, editingId])

  const startEdit = (id: string, caret: number | "end" = "end") => {
    if (editingIdRef.current === id) {
      const element = textRefs.current.get(id)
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
    commit(blocksRef.current.map(block => block.id === id ? { ...block, text } : block))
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
      const before = block.text.slice(0, start) + block.text.slice(end)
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

  const applyKind = (kind: BlockKind) => {
    const list = blocksRef.current
    const id = editingIdRef.current
    const found = id ? list.findIndex(block => block.id === id) : -1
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

  const wrapInline = (marker: string) => {
    const id = editingIdRef.current
    if (!id) return
    const element = textRefs.current.get(id)
    const block = blocksRef.current.find(item => item.id === id)
    if (!element || !block) return
    const start = element.selectionStart
    const end = element.selectionEnd
    const selected = block.text.slice(start, end)
    const wrapped = selected.length > marker.length * 2 && selected.startsWith(marker) && selected.endsWith(marker)
    const text = wrapped
      ? `${block.text.slice(0, start)}${selected.slice(marker.length, selected.length - marker.length)}${block.text.slice(end)}`
      : `${block.text.slice(0, start)}${marker}${selected}${marker}${block.text.slice(end)}`
    snapshot()
    commit(blocksRef.current.map(item => item.id === id ? { ...item, text } : item))
    startEdit(id, wrapped ? start : start + marker.length + selected.length)
  }

  const insertImage = useCallback((src: string, alt: string) => {
    const list = blocksRef.current
    const index = targetIndex()
    snapshot()
    const image = { ...createBlock("image"), src, alt }
    const paragraph = createBlock("paragraph")
    const next = [...list.slice(0, index + 1), image, paragraph, ...list.slice(index + 1)]
    commit(next, true)
    pendingFocus.current = { id: paragraph.id, caret: 0 }
    setEditingId(paragraph.id)
  }, [commit, snapshot])

  const pickImage = async () => {
    try {
      const path = await openDialog({ multiple: false, filters: [{ name: "图片", extensions: ["png", "jpg", "jpeg", "webp", "gif", "bmp"] }] })
      if (!path || typeof path !== "string") return
      const bytes = await readFile(path)
      const dataUrl = await imageToDataUrl(new Blob([bytes as unknown as BlobPart]))
      insertImage(dataUrl, path.split(/[\\/]/).pop() || "图片")
    } catch (error) {
      onError(errorText(error))
    }
  }

  const onPaste = async (event: React.ClipboardEvent<HTMLTextAreaElement>, index: number) => {
    const items = Array.from(event.clipboardData?.items ?? [])
    const imageItem = items.find(item => item.type.startsWith("image/"))
    if (imageItem) {
      const file = imageItem.getAsFile()
      if (file) {
        event.preventDefault()
        try {
          insertImage(await imageToDataUrl(file), "粘贴的图片")
        } catch (error) {
          onError(errorText(error))
        }
        return
      }
    }
    const text = event.clipboardData?.getData("text/plain") ?? ""
    if (!text.includes("\n")) return
    event.preventDefault()
    const pasted = parseNote(text.replace(/\r\n/g, "\n"))
    const next = [...blocksRef.current]
    next.splice(index + 1, 0, ...pasted)
    snapshot()
    commit(next, true)
  }
  const openMenu = (event: React.MouseEvent, block: NoteBlock) => {
    if (block.kind === "blank") return
    event.preventDefault()
    const width = 200
    const height = 132
    setMenu({
      blockId: block.id,
      x: Math.max(4, Math.min(event.clientX, window.innerWidth - width)),
      y: Math.max(4, Math.min(event.clientY, window.innerHeight - height)),
    })
    if (block.kind !== "image") void refreshLinks()
  }

  const removeBlock = (block: NoteBlock) => {
    const list = blocksRef.current
    snapshot()
    const next = list.length <= 1 ? [createBlock("paragraph")] : list.filter(item => item.id !== block.id)
    commit(next, true)
    setMenu(null)
  }

  const openTaskDialog = (block: NoteBlock, existing?: NoteTaskLink) => {
    setMenu(null)
    setDialog({ blockId: block.id, existing })
  }

  const submitTask = async (title: string, time: Date, allowDuplicate: boolean) => {
    const state = dialog
    const block = state ? blocksRef.current.find(item => item.id === state.blockId) : undefined
    if (!block) throw new Error("清单项已不存在，请重新选择")
    let marker = block.marker
    if (!marker) {
      marker = newItemKey()
      snapshot()
      commit(blocksRef.current.map(item => item.id === block.id ? { ...item, marker } : item), true)
    }
    await ensureSaved()
    const task = await createNoteTask({ noteId, noteTitle, itemKey: marker, title, time, allowDuplicate })
    setLinks(previous => new Map(previous).set(marker as string, {
      note_id: noteId, item_key: marker as string, task_id: task.id, title: task.title, created_at: Date.now(),
    }))
    setNotice({ text: `已加入待办：${task.title} · ${formatReminderLabel(time)}`, taskId: task.id })
    setDialog(null)
  }

  const menuBlock = menu ? blocks.find(block => block.id === menu.blockId) : null
  const menuLink = menuBlock?.marker ? links.get(menuBlock.marker) : undefined
  const dialogBlock = dialog ? blocks.find(block => block.id === dialog.blockId) : null
  const activeBlock = editingId ? blocks.find(block => block.id === editingId) : undefined

  return <div className="note-body-wrap flex min-h-0 flex-1 flex-col">
    <div className="note-toolbar" role="toolbar" aria-label="插入与格式">
      <button type="button" className={`note-tool ${activeBlock?.kind === "bullet" ? "is-on" : ""}`} title="项目列表"
        aria-label="插入项目列表" aria-pressed={activeBlock?.kind === "bullet"}
        onMouseDown={event => event.preventDefault()} onClick={() => applyKind("bullet")}><List className="h-3.5 w-3.5" /></button>
      <button type="button" className={`note-tool ${activeBlock?.kind === "ordered" ? "is-on" : ""}`} title="编号列表"
        aria-label="插入编号列表" aria-pressed={activeBlock?.kind === "ordered"}
        onMouseDown={event => event.preventDefault()} onClick={() => applyKind("ordered")}><ListOrdered className="h-3.5 w-3.5" /></button>
      <button type="button" className={`note-tool note-tool-wide ${activeBlock?.kind === "task" ? "is-on" : ""}`} title="插入勾选清单：点击方框即可勾选"
        aria-label="插入勾选清单" aria-pressed={activeBlock?.kind === "task"}
        onMouseDown={event => event.preventDefault()} onClick={() => applyKind("task")}>
        <ListChecks className="h-3.5 w-3.5" /><span className="note-tool-text">清单</span>
      </button>
      <span className="note-tool-divider" aria-hidden="true" />
      <button type="button" className={`note-tool ${activeBlock?.kind === "heading" ? "is-on" : ""}`} title="标题"
        aria-label="设为标题" aria-pressed={activeBlock?.kind === "heading"}
        onMouseDown={event => event.preventDefault()} onClick={() => applyKind("heading")}><Heading2 className="h-3.5 w-3.5" /></button>
      <button type="button" className="note-tool" title="加粗" aria-label="加粗"
        onMouseDown={event => event.preventDefault()} onClick={() => wrapInline("**")}><Bold className="h-3.5 w-3.5" /></button>
      <button type="button" className="note-tool" title="斜体" aria-label="斜体"
        onMouseDown={event => event.preventDefault()} onClick={() => wrapInline("*")}><Italic className="h-3.5 w-3.5" /></button>
      <button type="button" className="note-tool" title="插入图片" aria-label="插入图片"
        onMouseDown={event => event.preventDefault()} onClick={() => void pickImage()}><ImageIcon className="h-3.5 w-3.5" /></button>
      <span className="note-tool-divider" aria-hidden="true" />
      <button type="button" className="note-tool" title="撤销（勾选、插入、回车等操作）" aria-label="撤销"
        onMouseDown={event => event.preventDefault()} onClick={undo}><Undo2 className="h-3.5 w-3.5" /></button>
      <button type="button" className="note-tool" title="重做" aria-label="重做"
        onMouseDown={event => event.preventDefault()} onClick={redo}><Redo2 className="h-3.5 w-3.5" /></button>
    </div>
    <div className={`note-body min-h-0 flex-1 overflow-y-auto ${floating ? "note-body-floating" : ""}`}>
      {blocks.map((block, index) => <div key={block.id}
        className={`note-block note-block-${block.kind} ${block.checked ? "is-checked" : ""}`}
        data-kind={block.kind}
        onContextMenu={event => openMenu(event, block)}
        onClick={() => { if (block.kind !== "image" && editingId !== block.id) startEdit(block.id, "end") }}>
        {block.kind === "task" && <input type="checkbox" className="note-check" checked={block.checked}
          aria-label={block.checked ? "标记为未完成" : "标记为已完成"}
          onChange={() => toggleTask(block)} onClick={event => event.stopPropagation()} />}
        {block.kind === "bullet" && <span className="note-glyph" aria-hidden="true">•</span>}
        {block.kind === "ordered" && <span className="note-glyph" aria-hidden="true">{block.number}{block.delimiter}</span>}
        {block.kind === "image"
          ? <img className="note-image" src={block.src} alt={block.alt || "便签图片"} draggable={false} />
          : editingId === block.id
            ? <textarea ref={textRef(block.id)} className="note-block-input" value={block.text} rows={1}
                aria-label="便签内容" placeholder={placeholderFor(block)}
                onChange={event => updateText(block.id, event.target.value)}
                onKeyDown={event => onKeyDown(event, block, index)}
                onPaste={event => void onPaste(event, index)}
                onFocus={event => { if (activeInputRef) activeInputRef.current = event.currentTarget }}
                onBlur={() => {
                  if (activeInputRef) activeInputRef.current = null
                  setEditingId(current => current === block.id ? null : current)
                }} />
            : <span className="note-block-text" data-placeholder={placeholderFor(block)}>{renderInline(block.text)}</span>}
      </div>)}
    </div>
    {notice && <div className="note-notice" role="status">
      <span className="min-w-0 flex-1 truncate">{notice.text}</span>
      <button type="button" className="note-notice-action" onClick={() => void openNoteTask(notice.taskId)}>查看</button>
      <button type="button" className="note-notice-close" aria-label="关闭提示" onClick={() => setNotice(null)}><X className="h-3 w-3" /></button>
    </div>}
    {menu && menuBlock && <div ref={menuRef} className="note-menu" role="menu" style={{ left: menu.x, top: menu.y }}>
      {menuBlock.kind === "image"
        ? <button type="button" role="menuitem" className="note-menu-item" onClick={() => removeBlock(menuBlock)}>删除图片</button>
        : menuLink
          ? <>
              <button type="button" role="menuitem" className="note-menu-item"
                onClick={() => { void openNoteTask(menuLink.task_id).catch(error => onError(errorText(error))); setMenu(null) }}>查看关联待办</button>
              <button type="button" role="menuitem" className="note-menu-item"
                onClick={() => openTaskDialog(menuBlock, menuLink)}>再次添加待办提醒</button>
              <p className="note-menu-hint">已添加过提醒</p>
            </>
          : <button type="button" role="menuitem" className="note-menu-item"
              onClick={() => openTaskDialog(menuBlock)}>加入财务小秘书待办提醒</button>}
    </div>}
    {dialog && dialogBlock && <NoteTaskDialog
      defaultTitle={blockTitle(dialogBlock)}
      existingTitle={dialog.existing?.title}
      floating={floating}
      onCancel={() => setDialog(null)}
      onSubmit={submitTask} />}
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
    if (token.kind === "code") return <code key={index} className="note-code">{token.text}</code>
    if (token.kind === "link") {
      if (!/^https?:\/\//i.test(token.href)) return <span key={index}>{token.text}</span>
      return <a key={index} href={token.href} className="note-link"
        onClick={event => { event.preventDefault(); event.stopPropagation(); void openUrl(token.href).catch(() => {}) }}>{token.text}</a>
    }
    return <span key={index}>{token.text}</span>
  })
}

/** 便签图片统一压到 1280 像素内，避免正文被大图撑爆。 */
async function imageToDataUrl(file: Blob): Promise<string> {
  const bitmap = await createImageBitmap(file)
  const max = 1280
  const scale = Math.min(1, max / Math.max(bitmap.width, bitmap.height))
  const width = Math.max(1, Math.round(bitmap.width * scale))
  const height = Math.max(1, Math.round(bitmap.height * scale))
  const canvas = document.createElement("canvas")
  canvas.width = width
  canvas.height = height
  const context = canvas.getContext("2d")
  if (!context) throw new Error("无法读取图片")
  context.drawImage(bitmap, 0, 0, width, height)
  const png = canvas.toDataURL("image/png")
  return png.length > 900_000 ? canvas.toDataURL("image/jpeg", 0.82) : png
}
