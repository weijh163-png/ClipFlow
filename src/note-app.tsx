import { useEffect, useRef, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { listen } from "@tauri-apps/api/event"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { GripHorizontal, Pin, PinOff, Plus, Settings2, StickyNote, X } from "lucide-react"
import { NoteEditor } from "@/components/note-editor"
import { NOTE_COLORS, createNote, getNote, noteColor, openNoteWindow, setNoteColor, setNoteOpacity, setNoteOptions, type Note } from "@/lib/notes"
import { noteDisplayTitle } from "@/lib/note-title"
import "./note.css"

const id = new URLSearchParams(window.location.search).get("id") || ""

export default function NoteApp() {
  const [note, setNote] = useState<Note | null>(null)
  const [error, setError] = useState("")
  const [closeRequested, setCloseRequested] = useState(0)
  const [settingsOpen, setSettingsOpen] = useState(false)
  const [collapsed, setCollapsed] = useState(false)
  const [opacityDraft, setOpacityDraft] = useState(1)
  const opacityQueue = useRef<Promise<void>>(Promise.resolve())
  const hoverQueue = useRef<Promise<void>>(Promise.resolve())
  const hoverTimer = useRef<number | undefined>(undefined)
  const collapsedRef = useRef(false)
  const insideRef = useRef(false)
  const draggingRef = useRef(false)
  const autoHideRef = useRef(false)
  autoHideRef.current = note?.auto_hide ?? false

  const setHoverCollapsed = (wanted: boolean) => {
    hoverQueue.current = hoverQueue.current.catch(() => {}).then(async () => {
      if (collapsedRef.current === wanted) return
      const actual = await invoke<boolean>("notes_set_hover_collapsed", { id, collapsed: wanted })
      collapsedRef.current = actual
      setCollapsed(actual)
      if (actual) setSettingsOpen(false)
    }).catch(e => setError(String(e)))
  }

  const scheduleCollapse = () => {
    window.clearTimeout(hoverTimer.current)
    if (!autoHideRef.current || draggingRef.current) return
    hoverTimer.current = window.setTimeout(() => {
      if (!insideRef.current && autoHideRef.current && !draggingRef.current) setHoverCollapsed(true)
    }, 220)
  }

  useEffect(() => {
    const win = getCurrentWindow()
    let disposed = false
    const cleanups: Array<() => void> = []
    if (!id) { setError("便签标识缺失"); return }
    void getNote(id).then(value => { if (!disposed) setNote(value) }).catch(e => setError(String(e)))
    void listen<string>("notes-changed", event => {
      if (event.payload === id || event.payload === "*") void getNote(id).then(value => { if (!disposed) setNote(value) }).catch(e => setError(String(e)))
    }).then(off => { if (disposed) off(); else cleanups.push(off) })
    void listen<{ id: string; collapsed: boolean }>("note-hover-state", event => {
      if (event.payload.id !== id || disposed) return
      collapsedRef.current = event.payload.collapsed
      setCollapsed(event.payload.collapsed)
    }).then(off => { if (disposed) off(); else cleanups.push(off) })
    void win.onCloseRequested(event => { event.preventDefault(); setCloseRequested(v => v + 1) })
      .then(off => { if (disposed) off(); else cleanups.push(off) })
    let timer: number | undefined
    const saveGeometry = () => {
      window.clearTimeout(timer)
      timer = window.setTimeout(() => { void invoke("notes_save_geometry", { id }).catch(() => {}) }, 450)
    }
    void win.onMoved(saveGeometry).then(off => { if (disposed) off(); else cleanups.push(off) })
    void win.onResized(saveGeometry).then(off => { if (disposed) off(); else cleanups.push(off) })
    return () => { disposed = true; window.clearTimeout(timer); window.clearTimeout(hoverTimer.current); cleanups.forEach(off => off()) }
  }, [])

  useEffect(() => {
    if (!note?.auto_hide) {
      window.clearTimeout(hoverTimer.current)
      if (collapsedRef.current) setHoverCollapsed(false)
    }
  }, [note?.auto_hide])

  useEffect(() => {
    if (!note) return
    setOpacityDraft(note.opacity)
    // Wait for the WebView to paint before making its HWND layered.
    let second = 0
    const first = requestAnimationFrame(() => {
      second = requestAnimationFrame(() => { void invoke("notes_apply_opacity", { id: note.id }).catch(e => setError(String(e))) })
    })
    return () => { cancelAnimationFrame(first); cancelAnimationFrame(second) }
  }, [note?.id])

  const close = async () => { await invoke("notes_close_window", { id }) }
  const requestClose = () => { if (note) setCloseRequested(v => v + 1); else void close().catch(e => setError(String(e))) }
  const theme = noteColor(note?.color ?? "yellow")
  const changeOpacity = (value: number) => {
    if (!note) return
    setOpacityDraft(value)
    opacityQueue.current = opacityQueue.current.catch(() => {}).then(async () => {
      const saved = await setNoteOpacity(note.id, value)
      setNote(saved)
    }).catch(e => setError(String(e)))
  }

  return <div className="note-window relative flex h-screen flex-col overflow-hidden border border-black/10 shadow-lg"
    onMouseEnter={() => { insideRef.current = true; window.clearTimeout(hoverTimer.current); setHoverCollapsed(false) }}
    onMouseLeave={() => { insideRef.current = false; scheduleCollapse() }}
    style={{ backgroundColor: theme.paper, color: theme.ink }}>
    {collapsed && <button type="button" className="note-hover-tab flex h-full w-full flex-col items-center justify-center gap-0.5"
      title="移入展开便签" aria-label="展开便签" onClick={() => setHoverCollapsed(false)}>
      <StickyNote className="h-4 w-4" aria-hidden="true" /><span>便签</span>
    </button>}
    {!collapsed && <header className="note-window-header flex h-8 shrink-0 items-center gap-1 px-2">
      <div className="flex min-w-0 flex-1 cursor-move items-center gap-1 self-stretch select-none"
        title={`${note ? noteDisplayTitle(note) : "便签"} · 按住此处拖动`}
        onMouseDown={event => {
          if (event.button === 0) {
            draggingRef.current = true
            void getCurrentWindow().startDragging().catch(e => setError(String(e)))
              .finally(() => { draggingRef.current = false; if (!insideRef.current) scheduleCollapse() })
          }
        }}>
        <GripHorizontal className="h-3.5 w-3.5 opacity-35" aria-hidden="true" />
      </div>
      <div className="note-window-controls flex shrink-0 items-center gap-0.5">
        {(Object.entries(NOTE_COLORS) as Array<[keyof typeof NOTE_COLORS, (typeof NOTE_COLORS)[keyof typeof NOTE_COLORS]]>).map(([color, choice]) =>
          <button key={color} type="button" title={choice.label} aria-label={choice.label} aria-pressed={note?.color === color}
            className={`mx-0.5 h-3.5 w-3.5 rounded-full border border-black/15 ${note?.color === color ? "ring-1 ring-current ring-offset-1" : ""}`}
            style={{ backgroundColor: choice.dot }}
            onClick={() => { if (note) void setNoteColor(note.id, color).then(setNote).catch(e => setError(String(e))) }} />)}
        <button className="note-window-action" title="新建便签" aria-label="新建便签"
          onClick={() => void createNote().then(created => openNoteWindow(created.id, id)).catch(e => setError(String(e)))}><Plus className="h-3.5 w-3.5" /></button>
        <button className="note-window-action" title={note?.pinned ? "取消置顶" : "置顶便签"} aria-label={note?.pinned ? "取消置顶" : "置顶便签"}
          onClick={() => { if (note) void setNoteOptions(note.id, !note.pinned, note.auto_hide).then(setNote).catch(e => setError(String(e))) }}>
          {note?.pinned ? <Pin className="h-3.5 w-3.5" /> : <PinOff className="h-3.5 w-3.5" />}</button>
        <button className="note-window-action" title="透明度与鼠标移开收起" aria-label="便签设置" aria-expanded={settingsOpen}
          onClick={() => setSettingsOpen(open => !open)}><Settings2 className="h-3.5 w-3.5" /></button>
        <button className="note-window-action" title="收起便签（内容保留）" aria-label="收起便签" onClick={requestClose}><X className="h-3.5 w-3.5" /></button>
      </div>
    </header>}
    {!collapsed && settingsOpen && note && <div className="note-settings-panel absolute right-2 top-8 z-10 w-56 rounded-lg border border-black/15 p-3 text-xs shadow-lg"
      style={{ backgroundColor: theme.paper, color: theme.ink }}>
      <label className="mb-2 flex items-center justify-between gap-2" htmlFor="note-opacity"><span>透明度</span><span>{Math.round(opacityDraft * 100)}%</span></label>
      <input id="note-opacity" aria-label="便签透明度" type="range" min="40" max="100" step="5"
        value={Math.round(opacityDraft * 100)} onChange={event => changeOpacity(Number(event.target.value) / 100)}
        className="w-full cursor-pointer" style={{ accentColor: theme.ink }} />
      <label className="mt-3 flex cursor-pointer items-center gap-2">
        <input type="checkbox" checked={note.auto_hide}
          onChange={event => void setNoteOptions(note.id, note.pinned, event.target.checked).then(setNote).catch(e => setError(String(e)))} />
        鼠标移开收起
      </label>
      <p className="mt-1 leading-4 opacity-65">鼠标移开便签时收成小边签，移回边签即展开。可与置顶同时使用。</p>
      <button type="button" className="mt-2 underline underline-offset-2" onClick={() => setSettingsOpen(false)}>完成</button>
    </div>}
    <main className={collapsed ? "hidden" : "flex min-h-0 flex-1 flex-col"}>
      {note
        ? <NoteEditor note={note} floating onSaved={setNote} closeRequested={closeRequested} onCloseWindow={close} />
        : <p className="p-3 text-xs opacity-60">正在读取便签…</p>}
    </main>
    {!collapsed && error && <p role="alert" className="absolute inset-x-2 bottom-4 z-20 rounded bg-white/95 p-2 text-xs text-red-700 shadow">{error}</p>}
    {!collapsed && <button type="button" aria-label="拖动调整便签大小" title="拖动调整大小"
      className="note-window-resize absolute bottom-0 right-0 h-4 w-4 cursor-se-resize"
      onMouseDown={event => {
        if (event.button !== 0) return
        event.preventDefault()
        draggingRef.current = true
        void getCurrentWindow().startResizeDragging("SouthEast").catch(e => setError(String(e)))
          .finally(() => { draggingRef.current = false; if (!insideRef.current) scheduleCollapse() })
      }} />}
  </div>
}
