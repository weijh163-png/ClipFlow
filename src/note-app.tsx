import { useEffect, useRef, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { listen } from "@tauri-apps/api/event"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { EyeOff, GripHorizontal, Pin, PinOff, Plus, Settings2, StickyNote, X } from "lucide-react"
import { NoteEditor } from "@/components/note-editor"
import {
  NOTE_COLORS, createNote, getNote, noteColor, openNoteWindow, privacyStatus, setNoteColor,
  setNoteDisplay, setNoteFullEditor, setNoteHoverPct, setNoteOpacity, setNoteOptions, setNotePrivacy,
  setNoteWindowAlpha, type Note, type PrivacyStatus,
} from "@/lib/notes"
import {
  canEdgeCollapse, clampHoverPct, inactiveAlpha, shouldFadeOnLeave,
  DISPLAY_MODE_LABELS, HOVER_PCT_MAX, HOVER_PCT_MIN, type NoteDisplayMode,
} from "@/lib/note-display"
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
  const [hoverPctDraft, setHoverPctDraft] = useState(3)
  const [privacy, setPrivacy] = useState<PrivacyStatus | null>(null)
  const opacityQueue = useRef<Promise<void>>(Promise.resolve())
  const hoverQueue = useRef<Promise<void>>(Promise.resolve())
  const hoverTimer = useRef<number | undefined>(undefined)
  const enterTimer = useRef<number | undefined>(undefined)
  const fadeTimer = useRef<number | undefined>(undefined)
  const leaveTimer = useRef<number | undefined>(undefined)
  const alphaRef = useRef(1)
  const collapsedRef = useRef(false)
  const insideRef = useRef(false)
  const draggingRef = useRef(false)
  const autoHideRef = useRef(false)
  const modeRef = useRef<NoteDisplayMode>("normal")
  const panelRef = useRef<HTMLDivElement | null>(null)
  const triggerRef = useRef<HTMLButtonElement | null>(null)
  const settingsOpenRef = useRef(false)
  autoHideRef.current = note?.auto_hide ?? false
  modeRef.current = note?.display_mode ?? "normal"
  settingsOpenRef.current = settingsOpen

  const setHoverCollapsed = (wanted: boolean) => {
    hoverQueue.current = hoverQueue.current.catch(() => {}).then(async () => {
      if (collapsedRef.current === wanted) return
      const actual = await invoke<boolean>("notes_set_hover_collapsed", { id, collapsed: wanted })
      collapsedRef.current = actual
      setCollapsed(actual)
      if (actual) {
        // 收起时取消待执行的感应淡出，收起态由贴边状态机控制
        window.clearTimeout(leaveTimer.current)
        setSettingsOpen(false)
      }
    }).catch(e => setError(String(e)))
  }

  const scheduleCollapse = () => {
    window.clearTimeout(hoverTimer.current)
    if (!autoHideRef.current || draggingRef.current) return
    hoverTimer.current = window.setTimeout(() => {
      if (insideRef.current || draggingRef.current) return
      if (!canEdgeCollapse(autoHideRef.current, modeRef.current)) return
      // 编辑、选中文字、开面板时不收起
      if (document.activeElement instanceof HTMLTextAreaElement) return
      if (window.getSelection()?.toString()) return
      if (settingsOpenRef.current) return
      setHoverCollapsed(true)
    }, 220)
  }

  /** 鼠标感应的淡入淡出：只改窗口原生透明度，不写用户设置。 */
  const fadeTo = (target: number, duration: number) => {
    window.clearInterval(fadeTimer.current)
    const start = alphaRef.current
    const startedAt = performance.now()
    alphaRef.current = target
    fadeTimer.current = window.setInterval(() => {
      const progress = Math.min(1, (performance.now() - startedAt) / Math.max(1, duration))
      const value = start + (target - start) * progress
      void setNoteWindowAlpha(id, value).catch(() => {})
      if (progress >= 1) window.clearInterval(fadeTimer.current)
    }, 40)
  }

  const currentInactiveAlpha = () =>
    inactiveAlpha(modeRef.current, note?.opacity ?? 1, note?.hover_inactive_pct ?? 3)

  useEffect(() => {
    const win = getCurrentWindow()
    let disposed = false
    const cleanups: Array<() => void> = []
    if (!id) { setError("便签标识缺失"); return }
    void getNote(id).then(value => {
      if (disposed) return
      autoHideRef.current = value.auto_hide
      modeRef.current = value.display_mode
      setNote(value)
      // A window opened under a stationary pointer may not receive an initial mouse-leave event.
      if (canEdgeCollapse(value.auto_hide, value.display_mode)) {
        hoverTimer.current = window.setTimeout(() => scheduleCollapse(), 650)
      }
    }).catch(e => setError(String(e)))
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
    // 点击其他应用/桌面时窗口失焦 → 关闭设置弹层
    const closeSettings = () => setSettingsOpen(false)
    window.addEventListener("blur", closeSettings)
    cleanups.push(() => window.removeEventListener("blur", closeSettings))
    return () => {
      disposed = true
      window.clearTimeout(timer); window.clearTimeout(hoverTimer.current)
      window.clearTimeout(enterTimer.current); window.clearTimeout(leaveTimer.current)
      window.clearInterval(fadeTimer.current)
      cleanups.forEach(off => off())
    }
  }, [])

  // 贴边开关关闭、或切到“贴在桌面”时，若正处于收起态立即恢复原尺寸与位置
  useEffect(() => {
    if (!note) return
    if (!canEdgeCollapse(note.auto_hide, note.display_mode)) {
      window.clearTimeout(hoverTimer.current)
      if (collapsedRef.current) setHoverCollapsed(false)
    }
  }, [note?.auto_hide, note?.display_mode])

  useEffect(() => {
    if (!note) return
    setOpacityDraft(note.opacity)
    setHoverPctDraft(note.hover_inactive_pct)
    alphaRef.current = note.opacity
    // Wait for the WebView to paint before making its HWND layered.
    let second = 0
    const first = requestAnimationFrame(() => {
      second = requestAnimationFrame(() => { void invoke("notes_apply_opacity", { id }).catch(e => setError(String(e))) })
    })
    return () => { cancelAnimationFrame(first); cancelAnimationFrame(second) }
  }, [note?.id])

  useEffect(() => {
    if (!settingsOpen) return
    void privacyStatus().then(setPrivacy).catch(() => {})
  }, [settingsOpen])

  const close = async () => { await invoke("notes_close_window", { id }) }
  const requestClose = () => { if (note) setCloseRequested(v => v + 1); else void close().catch(e => setError(String(e))) }
  const theme = noteColor(note?.color ?? "yellow")
  const changeOpacity = (value: number) => {
    if (!note) return
    setOpacityDraft(value)
    opacityQueue.current = opacityQueue.current.catch(() => {}).then(async () => {
      const saved = await setNoteOpacity(note.id, value)
      setNote(saved)
      alphaRef.current = saved.opacity
      if (insideRef.current || saved.display_mode !== "hover") await setNoteWindowAlpha(note.id, saved.opacity)
    }).catch(e => setError(String(e)))
  }

  const changeMode = (mode: NoteDisplayMode) => {
    if (!note) return
    setNoteDisplay(note.id, mode).then(saved => {
      setNote(saved)
      modeRef.current = saved.display_mode
      if (saved.display_mode === "hover" && !insideRef.current) {
        fadeTo(inactiveAlpha(saved.display_mode, saved.opacity, saved.hover_inactive_pct), 150)
      } else if (saved.display_mode !== "hover") {
        window.clearTimeout(enterTimer.current)
        fadeTo(saved.opacity, 120)
      }
    }).catch(e => setError(String(e)))
  }

  const changeHoverPct = (value: number) => {
    if (!note) return
    const pct = clampHoverPct(value)
    setHoverPctDraft(pct)
    setNoteHoverPct(note.id, pct).then(saved => {
      setNote(saved)
      if (saved.display_mode === "hover" && !insideRef.current) {
        fadeTo(inactiveAlpha(saved.display_mode, saved.opacity, pct), 120)
      }
    }).catch(e => setError(String(e)))
  }

  const hideThisNote = () => { void setNotePrivacy(id, true).catch(e => setError(String(e))) }

  return <div className="note-window relative flex h-screen flex-col overflow-hidden border border-black/10 shadow-lg"
    onMouseEnter={() => {
      insideRef.current = true
      window.clearTimeout(hoverTimer.current)
      window.clearTimeout(enterTimer.current)
      window.clearTimeout(leaveTimer.current)
      setHoverCollapsed(false)
      if (settingsOpenRef.current) return
      if (modeRef.current === "hover" && !collapsedRef.current) {
        enterTimer.current = window.setTimeout(() => {
          if (insideRef.current) fadeTo(note?.opacity ?? 1, 150)
        }, 100)
      }
    }}
    onMouseLeave={() => {
      insideRef.current = false
      window.clearTimeout(enterTimer.current)
      if (modeRef.current === "hover" && !settingsOpenRef.current) {
        const fadeAllowed = shouldFadeOnLeave({
          mode: modeRef.current,
          collapsed: collapsedRef.current,
          settingsOpen: settingsOpenRef.current,
          editing: document.activeElement instanceof HTMLTextAreaElement,
          selecting: Boolean(window.getSelection()?.toString()),
          dragging: draggingRef.current,
        })
        window.clearTimeout(leaveTimer.current)
        if (fadeAllowed) {
          leaveTimer.current = window.setTimeout(() => {
            // 若期间已贴边收起，则交给贴边状态机，避免和淡出动画互相打架
            if (!insideRef.current && modeRef.current === "hover" && !collapsedRef.current) fadeTo(currentInactiveAlpha(), 300)
          }, 500)
        }
      }
      scheduleCollapse()
    }}
    onMouseDown={event => {
      if (!settingsOpen) return
      const target = event.target as Node
      if (panelRef.current?.contains(target) || triggerRef.current?.contains(target)) return
      setSettingsOpen(false)
    }}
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
        <button className="note-window-action" title="临时隐藏此便签" aria-label="临时隐藏此便签" onClick={hideThisNote}><EyeOff className="h-3.5 w-3.5" /></button>
        <button ref={triggerRef} className="note-window-action" title="便签设置" aria-label="便签设置"
          aria-expanded={settingsOpen} aria-haspopup="dialog"
          onClick={() => setSettingsOpen(open => !open)}><Settings2 className="h-3.5 w-3.5" /></button>
        <button className="note-window-action" title="收起便签（内容保留）" aria-label="收起便签" onClick={requestClose}><X className="h-3.5 w-3.5" /></button>
      </div>
    </header>}
    {!collapsed && settingsOpen && note && <div ref={panelRef} className="note-settings-panel absolute right-2 top-8 z-10 w-64 rounded-lg border border-black/15 p-3 text-xs shadow-lg"
      role="dialog" aria-label="便签设置"
      style={{ backgroundColor: theme.paper, color: theme.ink }}>
      <div className="mb-1 text-[11px] font-medium opacity-70">显示方式</div>
      <div className="note-mode-group" role="radiogroup" aria-label="显示方式">
        {(Object.keys(DISPLAY_MODE_LABELS) as NoteDisplayMode[]).map(mode =>
          <button key={mode} type="button" role="radio" aria-checked={note.display_mode === mode}
            className={`note-mode-option ${note.display_mode === mode ? "is-on" : ""}`}
            onClick={() => changeMode(mode)}>{DISPLAY_MODE_LABELS[mode]}</button>)}
      </div>
      <p className="mt-1 leading-4 opacity-60">
        {note.display_mode === "normal" && "普通窗口：保持设定透明度，鼠标进出不改变。"}
        {note.display_mode === "desktop" && "贴在桌面：固定透明度；不等于始终置顶。"}
        {note.display_mode === "hover" && "鼠标感应：移开淡出到下方比例，移入恢复清晰。"}
      </p>

      {note.display_mode === "hover" && <div className="mt-3">
        <label className="mb-1 flex items-center justify-between gap-2" htmlFor="note-hover-pct">
          <span>移开后不透明度</span><span>{hoverPctDraft}%</span>
        </label>
        <input id="note-hover-pct" aria-label="鼠标移开后的不透明度百分比" type="range"
          min={HOVER_PCT_MIN} max={HOVER_PCT_MAX} step={1}
          value={hoverPctDraft} onChange={event => changeHoverPct(Number(event.target.value))}
          className="w-full cursor-pointer" style={{ accentColor: theme.ink }} />
        <div className="flex justify-between text-[10px] opacity-50"><span>{HOVER_PCT_MIN}%</span><span>{HOVER_PCT_MAX}%</span></div>
      </div>}

      <div className="mt-3">
        <label className="mb-1 flex items-center justify-between gap-2" htmlFor="note-opacity"><span>整体透明度</span><span>{Math.round(opacityDraft * 100)}%</span></label>
        <input id="note-opacity" aria-label="便签透明度" type="range" min="40" max="100" step="5"
          value={Math.round(opacityDraft * 100)} onChange={event => changeOpacity(Number(event.target.value) / 100)}
          className="w-full cursor-pointer" style={{ accentColor: theme.ink }} />
      </div>

      <label className="mt-3 flex cursor-pointer items-center gap-2">
        <input type="checkbox" checked={note.full_editor}
          onChange={event => void setNoteFullEditor(note.id, event.target.checked).then(setNote).catch(e => setError(String(e)))} />
        显示完整编辑栏
      </label>
      <p className="mt-1 leading-4 opacity-60">勾选后在这张桌面便签上显示列表、加粗、图片等工具条；默认隐藏。</p>

      <label className="mt-3 flex cursor-pointer items-center gap-2">
        <input type="checkbox" checked={note.auto_hide}
          onChange={event => void setNoteOptions(note.id, note.pinned, event.target.checked).then(setNote).catch(e => setError(String(e)))} />
        贴边自动收起
      </label>
      <p className="mt-1 leading-4 opacity-60">普通或鼠标感应模式下，移开鼠标会收成小边签；“贴在桌面”模式固定显示。</p>

      <div className="mt-3 border-t border-black/10 pt-2 text-[10px] leading-4 opacity-60">
        隐私隐藏：Ctrl+Alt+H 隐藏 / 恢复全部便签
        {privacy && !privacy.shortcut_ok && <span className="ml-1 text-red-700">（快捷键不可用：{privacy.shortcut_error ?? "被占用"}）</span>}
      </div>
      <button type="button" className="mt-2 underline underline-offset-2" onClick={() => setSettingsOpen(false)}>完成</button>
    </div>}
    <main className={collapsed ? "hidden" : "flex min-h-0 flex-1 flex-col"}>
      {note
        ? <NoteEditor note={note} floating onSaved={setNote} closeRequested={closeRequested} onCloseWindow={close}
            showToolbar={note.full_editor} onHideNote={hideThisNote} theme={theme} />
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
