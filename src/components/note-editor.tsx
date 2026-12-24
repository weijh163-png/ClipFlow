import { copyNoteContent } from "@/lib/note-clipboard"
import { invoke } from "@tauri-apps/api/core"
import { listen } from "@tauri-apps/api/event"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { useCallback, useEffect, useRef, useState } from "react"
import { useTheme } from "@/lib/theme-context"
import { Copy, PanelRightClose, Pin, PinOff, Sparkles } from "lucide-react"
import { Button } from "@/components/ui/button"
import { ActionAdviceView } from "@/components/action-advice"
import { normalizeActionAdvice, type ActionAdvice } from "@/lib/action-advice"
import { NoteBody } from "@/components/note-body"
import { NOTE_COLORS, type Note, type NoteAiAction, discardBlankNote, openNoteWindow, setNoteColor, setNoteOptions, transformNote, updateNote } from "@/lib/notes"
import { noteTextOnly, suggestNoteTitle } from "@/lib/note-title"
import "@/note.css"

type Draft = Pick<Note, "title" | "content" | "category">
type Preview = { action: NoteAiAction; output: string; model: string; fullSource: string; start: number; end: number }
type MagicResult = { action: "note_key_points" | "note_actions"; output: string; model: string; advice: ActionAdvice | null }

export function NoteEditor({ note, floating, onSaved, onBack, closeRequested = 0, onCloseWindow, showToolbar, onHideNote, theme }: {
  note: Note
  floating?: boolean
  onSaved: (note: Note) => void
  onBack?: () => void
  closeRequested?: number
  onCloseWindow?: () => Promise<void>
  /** 桌面纸片是否显示完整编辑栏（主界面始终显示） */
  showToolbar?: boolean
  onHideNote?: () => void
  theme?: { paper: string; ink: string }
}) {
  const { theme: appTheme } = useTheme()
  const [draft, setDraft] = useState<Draft>({ title: note.title === "未命名便签" ? "" : note.title, content: note.content, category: note.category })
  const [dirty, setDirty] = useState(false)
  const [error, setError] = useState("")
  const [busy, setBusy] = useState(false)
  const [preview, setPreview] = useState<Preview | null>(null)
  const [magicResult, setMagicResult] = useState<MagicResult | null>(null)
  const [pinned, setPinned] = useState(note.pinned)
  const [autoHide, setAutoHide] = useState(note.auto_hide)
  const [undo, setUndo] = useState<{ before: string; after: string } | null>(null)
  const [savedOnce, setSavedOnce] = useState(note.updated_at > 0)
  const textRef = useRef<HTMLTextAreaElement | null>(null)
  const draftRef = useRef(draft)
  const versionRef = useRef(note.updated_at)
  const createdAsDraftRef = useRef(note.updated_at === 0)
  const dirtyRef = useRef(false)
  const pendingEdits = useRef(new Set<Promise<void>>())
  const [feedback, setFeedback] = useState("")
  const savingRef = useRef<Promise<void> | null>(null)
  const onSavedRef = useRef(onSaved)
  const onCloseWindowRef = useRef(onCloseWindow)
  const lastCloseRequest = useRef(0)

  useEffect(() => {
    onSavedRef.current = onSaved
    onCloseWindowRef.current = onCloseWindow
  })

  useEffect(() => {
    if (!dirtyRef.current && note.updated_at > versionRef.current) {
      const fresh = { title: note.title === "未命名便签" ? "" : note.title, content: note.content, category: note.category }
      versionRef.current = note.updated_at
      draftRef.current = fresh
      setDraft(fresh)
      setUndo(null)
    }
    setPinned(note.pinned)
    setAutoHide(note.auto_hide)
  }, [note])

  const edit = (change: Partial<Draft>) => {
    const next = { ...draftRef.current, ...change }
    draftRef.current = next
    dirtyRef.current = true
    setDraft(next)
    setDirty(true)
    setError("")
  }

  const save = useCallback(async (): Promise<void> => {
    while (pendingEdits.current.size) await Promise.all([...pendingEdits.current])
    if (savingRef.current) return savingRef.current
    const work = (async () => {
      while (dirtyRef.current) {
        const snapshot = { ...draftRef.current }
        if (versionRef.current === 0 && !snapshot.title.trim() && !snapshot.content.trim()) {
          dirtyRef.current = false
          setDirty(false)
          break
        }
        const saved = await updateNote({
          id: note.id, title: snapshot.title.trim(), content: snapshot.content,
          category: snapshot.category?.trim() || null, updated_at: versionRef.current,
        })
        versionRef.current = saved.updated_at
        setSavedOnce(true)
        onSavedRef.current(saved)
        if (snapshot.title === draftRef.current.title && snapshot.content === draftRef.current.content && snapshot.category === draftRef.current.category) {
          dirtyRef.current = false
          setDirty(false)
        }
      }
      setError("")
    })()
    savingRef.current = work
    try { await work } catch (e) { setError(String(e)); throw e } finally { savingRef.current = null }
  }, [note.id])

  useEffect(() => {
    if (!dirty) return
    const timer = window.setTimeout(() => { void save().catch(() => {}) }, 300)
    return () => window.clearTimeout(timer)
  }, [draft, dirty, save])

  // Even during continuous typing, checkpoint without waiting indefinitely for a pause.
  useEffect(() => {
    if (!dirty) return
    const timer = window.setTimeout(() => { void save().catch(() => {}) }, 1800)
    return () => window.clearTimeout(timer)
  }, [dirty, save])

  /** 编辑区改动：普通输入交给 300 毫秒防抖，勾选等操作立即落盘。 */
  const changeContent = (content: string, immediate?: boolean) => {
    if (content === draftRef.current.content) return
    edit({ content })
    if (magicResult) closeMagicResult()
    if (immediate) void save().catch(() => {})
  }

  const flushSave = useCallback(async () => {
    do { await save() } while (dirtyRef.current || pendingEdits.current.size)
  }, [save])

  useEffect(() => {
    if (!feedback) return
    const timer = window.setTimeout(() => setFeedback(""), 1300)
    return () => clearTimeout(timer)
  }, [feedback])

  const saveNow = useCallback(() => {
    void flushSave().then(() => {
      if (versionRef.current > 0) setFeedback("已保存")
    }).catch(e => setError(String(e)))
  }, [flushSave])

  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s" && !e.isComposing) {
        e.preventDefault()
        saveNow()
      }
    }
    window.addEventListener("keydown", handler)
    return () => window.removeEventListener("keydown", handler)
  }, [saveNow])

  const copy = async () => {
    try {
      const element = textRef.current
      const value = element?.value.slice(element.selectionStart, element.selectionEnd)
      if (value) await navigator.clipboard.writeText(value)
      else await copyNoteContent(draftRef.current.content)
      setFeedback(value ? "已复制选中内容" : "已复制")
    } catch (e) { setError(String(e)) }
  }

  const closeMagicResult = () => {
    setMagicResult(null)
  }

  const presentPendingAction = useCallback(async () => {
    const appWindow = getCurrentWindow()
    if (!await appWindow.isFocused()) return
    const pending = await invoke<{ text: string; snapshot: string; output: string; model: string; advice?: unknown } | null>("take_note_action_result", { noteId: note.id })
    if (!pending) return
    await invoke("show_note_action_result", { text: pending.text, noteId: note.id, noteSnapshot: pending.snapshot,
      output: pending.output, model: pending.model, advice: pending.advice ?? null })
  }, [note.id])

  useEffect(() => {
    let disposed = false
    let unlistenReady: (() => void) | undefined
    let unlistenFocus: (() => void) | undefined
    const check = () => { if (!disposed) void presentPendingAction().catch(cause => setError(String(cause).replace(/^Error:\s*/, ""))) }
    void listen<string>("note-action-result-ready", event => { if (event.payload === note.id) check() })
      .then(unlisten => { if (disposed) unlisten(); else unlistenReady = unlisten })
      .catch(() => {})
    void getCurrentWindow().onFocusChanged(({ payload: focused }) => { if (focused) check() })
      .then(unlisten => { if (disposed) unlisten(); else unlistenFocus = unlisten })
      .catch(() => {})
    check()
    return () => { disposed = true; unlistenReady?.(); unlistenFocus?.() }
  }, [note.id, presentPendingAction])

  useEffect(() => {
    const flush = () => { if (dirtyRef.current || pendingEdits.current.size) void save().catch(() => {}) }
    window.addEventListener("blur", flush)
    return () => { window.removeEventListener("blur", flush); flush() }
  }, [save])

  useEffect(() => {
    if (!closeRequested || closeRequested === lastCloseRequest.current) return
    lastCloseRequest.current = closeRequested
    void flushSave().then(async () => {
      await onCloseWindowRef.current?.()
    }).catch(e => setError(String(e)))
  }, [closeRequested, flushSave])

  const runAi = async (action: NoteAiAction) => {
    const current = draftRef.current.content
    const box = textRef.current
    const start = box?.selectionStart ?? 0
    const end = box?.selectionEnd ?? 0
    const selected = end > start ? current.slice(start, end) : current
    if (!selected.trim()) { setError("请先输入便签内容"); return }
    setBusy(true); setError(""); setPreview(null)
    try {
      const result = await transformNote(action, selected)
      if (draftRef.current.content !== current) { setError("生成期间便签内容已改变，请重新操作"); return }
      setPreview({ action, output: result.output, model: result.model, fullSource: current, start, end })
    } catch (e) { setError(String(e)) } finally { setBusy(false) }
  }

  const runMagic = async (action: "note_key_points" | "note_actions") => {
    setBusy(true); setError(""); setPreview(null); setMagicResult(null)
    try {
      await flushSave()
      const snapshot = draftRef.current.content
      const text = noteTextOnly(snapshot)
      if (!text) { setError("请先输入便签内容"); return }
      if (action === "note_actions") {
        let consent = false
        try { consent = localStorage.getItem("ai-reply-consent") === "1" } catch { /* 使用独立确认窗口 */ }
        if (!consent) {
          await invoke("open_ai_reply_window", { text, source: "note", noteId: note.id, action, noteSnapshot: snapshot })
          return
        }
        const value = await invoke<{ output: string; model: string; advice?: unknown }>("note_ai_transform", { action, text, requestId: null })
        if (!value || typeof value.output !== "string" || !value.output.trim()) throw new Error("AI 未返回可用结果")
        await invoke("queue_note_action_result", { noteId: note.id, text, snapshot, output: value.output, model: value.model, advice: value.advice ?? null })
        return
      }
      const value = await invoke<{ output: string; model: string; advice?: unknown }>("note_ai_transform", { action, text, requestId: null })
      if (draftRef.current.content !== snapshot) { setError("生成期间便签内容已改变，请重新操作"); return }
      if (!value || typeof value.output !== "string" || !value.output.trim()) throw new Error("AI 未返回可用结果")
      setMagicResult({ action, output: value.output, model: value.model, advice: normalizeActionAdvice(value.advice) })
    } catch (cause) { setError(String(cause).replace(/^Error:\s*/, "")) }
    finally { setBusy(false) }
  }

  const applyAi = (mode: "replace" | "append") => {
    if (!preview) return
    if (draftRef.current.content !== preview.fullSource) { setError("便签内容已改变，请重新生成"); setPreview(null); return }
    const before = draftRef.current.content
    const after = mode === "append"
      ? `${before}${before.trim() ? "\n\n" : ""}${preview.output}`
      : preview.end > preview.start
        ? `${before.slice(0, preview.start)}${preview.output}${before.slice(preview.end)}`
        : preview.output
    setUndo({ before, after })
    edit({ content: after })
    setPreview(null)
  }

  const changeOptions = async (nextPinned: boolean, nextAutoHide: boolean) => {
    try {
      await save()
      if (versionRef.current === 0) { setError("请先输入便签内容或标题"); return }
      const saved = await setNoteOptions(note.id, nextPinned, nextAutoHide)
      setPinned(saved.pinned); setAutoHide(saved.auto_hide); onSavedRef.current(saved)
    } catch (e) { setError(String(e)) }
  }

  const leave = async () => {
    try {
      await flushSave()
      if (createdAsDraftRef.current && !draftRef.current.title.trim() && !draftRef.current.content.trim()) await discardBlankNote(note.id)
      onBack?.()
    } catch { /* keep editor open with unsaved text */ }
  }

  const noteTitle = draft.title.trim() || suggestNoteTitle(draft.content)
  const body = <NoteBody pendingEdits={pendingEdits} content={draft.content} onChange={changeContent} noteId={note.id} noteTitle={noteTitle}
    floating={floating} ensureSaved={flushSave} onError={setError} activeInputRef={textRef}
    showToolbar={showToolbar} onHideNote={onHideNote} menuTheme={theme} />

  if (floating) return <div className="relative flex h-full min-h-0 flex-col">
    {body}
    {feedback && !dirty && <span className="note-save-feedback" role="status">{feedback}</span>}
    {error && <p role="alert" className="absolute inset-x-2 bottom-2 rounded bg-white/95 p-2 text-xs text-red-700 shadow">{error}
      {dirty && <button type="button" className="ml-2 underline" onClick={saveNow}>重试保存</button>}
      <button type="button" className="ml-2 underline" onClick={() => void copy()}>复制</button>
      <button type="button" className="ml-2" onClick={() => setError("")}>关闭</button></p>}
  </div>

  return <div className={`note-editor-screen note-editor-skin-${appTheme === "light" ? "jade" : "apple"} flex h-full min-h-0 flex-col gap-2 text-foreground`}>
    <div className="flex items-center gap-1">
      {!floating && <Button variant="ghost" size="sm" className="h-7 px-2 text-xs" onClick={() => void leave()}>← 列表</Button>}
      <button type="button" onClick={saveNow} title="立即保存 (Ctrl+S)" className="flex-1 truncate text-left text-[11px] text-muted-foreground hover:text-primary" aria-live="polite">{dirty && error ? "保存失败 · 重试" : dirty ? "保存中…" : feedback || (!savedOnce ? "输入后自动保存" : "已保存")}</button>
      <button title={pinned ? "取消置顶" : "置顶悬浮便签"} aria-label={pinned ? "取消置顶" : "置顶"}
        className="rounded-md p-1.5 hover:bg-secondary" onClick={() => void changeOptions(!pinned, autoHide)}>
        {pinned ? <Pin className="h-3.5 w-3.5 text-primary" /> : <PinOff className="h-3.5 w-3.5" />}
      </button>
      <button type="button" aria-pressed={autoHide}
        title={`鼠标移开收起：${autoHide ? "已开启" : "已关闭"}；贴到桌面后生效`}
        aria-label={`鼠标移开收起，${autoHide ? "已开启" : "已关闭"}；贴到桌面后生效`}
        className={`flex h-7 w-7 items-center justify-center rounded-md transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring ${autoHide ? "bg-primary/10 text-primary" : "text-muted-foreground hover:bg-secondary hover:text-foreground"}`}
        onClick={() => void changeOptions(pinned, !autoHide)}>
        <PanelRightClose className="h-3.5 w-3.5" />
      </button>
      {!floating && <Button variant="outline" size="sm" className="h-7 px-2 text-xs"
        disabled={!draft.title.trim() && !draft.content.trim()}
        onClick={() => void save().then(() => openNoteWindow(note.id)).then(() => onBack?.()).catch(e => setError(String(e)))}>贴到桌面</Button>}
    </div>
    <details className="note-editor-settings"><summary>便签设置</summary>
    <div className="mt-2 flex items-center gap-1.5" aria-label="便签纸颜色">
      <span className="mr-1 text-[11px] text-muted-foreground">便签纸</span>
      {(Object.entries(NOTE_COLORS) as Array<[keyof typeof NOTE_COLORS, (typeof NOTE_COLORS)[keyof typeof NOTE_COLORS]]>).map(([color, theme]) =>
        <button key={color} type="button" title={theme.label} aria-label={theme.label} aria-pressed={note.color === color}
          className={`h-5 w-5 rounded-full border border-black/10 ${note.color === color ? "ring-2 ring-primary ring-offset-1" : ""}`}
          style={{ backgroundColor: theme.dot }}
          disabled={!floating && !draft.title.trim() && !draft.content.trim()}
          onClick={() => void save().then(() => setNoteColor(note.id, color)).then(onSavedRef.current).catch(e => setError(String(e)))} />)}
    </div>
    <input aria-label="便签分类" value={draft.category || ""} onChange={e => edit({ category: e.target.value })}
      className="mt-2 h-7 w-full rounded-md border border-border/60 bg-background px-2 text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring" placeholder="分类（可选）" />
    </details>
    <div className="note-editor-paper">
    <div className="flex items-center gap-1">
      <input aria-label="便签标题" value={draft.title || suggestNoteTitle(draft.content)} onChange={e => edit({ title: e.target.value })}
        className="h-10 min-w-0 flex-1 bg-transparent text-base font-semibold outline-none placeholder:text-muted-foreground" placeholder="输入正文后自动生成标题" />
      {draft.title && <button type="button" className="shrink-0 text-[11px] text-muted-foreground hover:text-foreground"
        title="改回根据正文自动生成标题" onClick={() => edit({ title: "" })}>自动标题</button>}
    </div>
    <div className="note-editor-body min-h-0 flex-1">
      {body}
    </div>
    </div>
    <div className="note-editor-quick-actions">
      <button type="button" className="note-quick-action note-quick-action-advice" disabled={busy}
        onClick={() => void runMagic("note_actions")}><Sparkles className="h-3.5 w-3.5" />行动建议</button>
      <button type="button" className="note-quick-action note-quick-action-copy"
        onMouseDown={e => e.preventDefault()} onClick={() => void copy()}><Copy className="h-3.5 w-3.5" />复制</button>
    </div>
    <details className="note-magic-menu">
      <summary><Sparkles className="h-4 w-4 text-primary" />魔法处理</summary>
      <div className="flex flex-wrap gap-1 pt-2">
        {([["note_key_points", "要点总结"]] as const).map(([action, label]) =>
          <Button key={action} variant="outline" size="sm" disabled={busy} className="h-7 px-2 text-xs" onClick={() => void runMagic(action)}>{label}</Button>)}
        {([["note_tidy", "整理文字"], ["note_summary", "提炼要点"], ["note_checklist", "整理为清单"]] as const).map(([action, label]) =>
          <Button key={action} variant="outline" size="sm" disabled={busy} className="h-7 px-2 text-xs"
            onMouseDown={event => event.preventDefault()} onClick={() => void runAi(action)}>{label}</Button>)}
      </div>
    </details>
    {magicResult && <section className="note-magic-result" aria-label={magicResult.action === "note_actions" ? "行动建议结果" : "要点总结结果"}>
      <div className="note-magic-result-head"><strong>{magicResult.action === "note_actions" ? "行动建议" : "要点总结"}</strong><span>模型：{magicResult.model}</span>
        <button type="button" aria-label="关闭结果并恢复窗口" title="关闭结果并恢复窗口" onClick={closeMagicResult}>×</button></div>
      <div className="note-magic-result-body">{magicResult.action === "note_actions" && magicResult.advice
        ? <ActionAdviceView advice={magicResult.advice} mode="note" onCopy={value => void navigator.clipboard.writeText(value).catch(e => setError(String(e)))} />
        : <p className="whitespace-pre-wrap break-words text-sm leading-6">{magicResult.output}</p>}</div>
      {magicResult.action === "note_actions" && !magicResult.advice && <p className="mt-2 whitespace-pre-wrap break-words text-xs leading-5">模型未按结构返回建议，以下为原文：{magicResult.output}</p>}
      <p className="mt-1 text-[10px] text-muted-foreground">仅在本窗口显示，不会改写便签或自动创建待办。</p>
    </section>}
    {undo && draft.content === undo.after && <button className="text-left text-xs text-primary" onMouseDown={event => event.preventDefault()} onClick={() => { edit({ content: undo.before }); setUndo(null) }}>撤回 AI 修改</button>}
    {busy && <p className="text-[11px] text-muted-foreground">正在整理当前便签…</p>}
    {error && <p role="alert" className="text-[11px] text-destructive break-words">{error}</p>}
    {preview && <div className="max-h-44 overflow-auto rounded-lg border border-primary/25 bg-accent/30 p-2 text-xs">
      <div className="mb-1 text-muted-foreground">AI 建议 · {preview.model}</div>
      <pre className="whitespace-pre-wrap break-words font-sans leading-5">{preview.output}</pre>
      <div className="mt-2 flex gap-2">
        <Button size="sm" className="h-7 text-[11px]" onClick={() => applyAi("replace")}>{preview.end > preview.start ? "替换选中" : "替换正文"}</Button>
        <Button variant="outline" size="sm" className="h-7 text-[11px]" onClick={() => applyAi("append")}>追加</Button>
        <Button variant="ghost" size="sm" className="h-7 text-[11px]" onClick={() => setPreview(null)}>放弃</Button>
      </div>
    </div>}
  </div>
}
