import { useCallback, useEffect, useRef, useState } from "react"
import { Copy, Pin, PinOff, Sparkles } from "lucide-react"
import { Button } from "@/components/ui/button"
import { NoteBody } from "@/components/note-body"
import { NOTE_COLORS, type Note, type NoteAiAction, discardBlankNote, openNoteWindow, setNoteColor, setNoteOptions, transformNote, updateNote } from "@/lib/notes"
import { suggestNoteTitle } from "@/lib/note-title"
import "@/note.css"

type Draft = Pick<Note, "title" | "content" | "category">
type Preview = { action: NoteAiAction; output: string; model: string; fullSource: string; start: number; end: number }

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
  const [draft, setDraft] = useState<Draft>({ title: note.title === "未命名便签" ? "" : note.title, content: note.content, category: note.category })
  const [dirty, setDirty] = useState(false)
  const [error, setError] = useState("")
  const [busy, setBusy] = useState(false)
  const [preview, setPreview] = useState<Preview | null>(null)
  const [pinned, setPinned] = useState(note.pinned)
  const [autoHide, setAutoHide] = useState(note.auto_hide)
  const [undo, setUndo] = useState<{ before: string; after: string } | null>(null)
  const [savedOnce, setSavedOnce] = useState(note.updated_at > 0)
  const textRef = useRef<HTMLTextAreaElement | null>(null)
  const draftRef = useRef(draft)
  const versionRef = useRef(note.updated_at)
  const createdAsDraftRef = useRef(note.updated_at === 0)
  const dirtyRef = useRef(false)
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

  /** 编辑区改动：普通输入交给 300 毫秒防抖，勾选等操作立即落盘。 */
  const changeContent = (content: string, immediate?: boolean) => {
    if (content === draftRef.current.content) return
    edit({ content })
    if (immediate) void save().catch(() => {})
  }

  const flushSave = async () => {
    await save()
    if (dirtyRef.current) await save()
  }

  useEffect(() => {
    const flush = () => { if (dirtyRef.current) void save().catch(() => {}) }
    window.addEventListener("blur", flush)
    return () => { window.removeEventListener("blur", flush); flush() }
  }, [save])

  useEffect(() => {
    if (!closeRequested || closeRequested === lastCloseRequest.current) return
    lastCloseRequest.current = closeRequested
    void save().then(async () => {
      if (dirtyRef.current) await save()
      await onCloseWindowRef.current?.()
    }).catch(e => setError(String(e)))
  }, [closeRequested, save])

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
      await save()
      if (dirtyRef.current) await save()
      if (createdAsDraftRef.current && !draftRef.current.title.trim() && !draftRef.current.content.trim()) await discardBlankNote(note.id)
      onBack?.()
    } catch { /* keep editor open with unsaved text */ }
  }

  const noteTitle = draft.title.trim() || suggestNoteTitle(draft.content)
  const body = <NoteBody content={draft.content} onChange={changeContent} noteId={note.id} noteTitle={noteTitle}
    floating={floating} ensureSaved={flushSave} onError={setError} activeInputRef={textRef}
    showToolbar={showToolbar} onHideNote={onHideNote} menuTheme={theme} />

  if (floating) return <div className="relative flex h-full min-h-0 flex-col">
    {body}
    {error && <p role="alert" className="absolute inset-x-2 bottom-2 rounded bg-white/90 p-2 text-xs text-red-700 shadow">{error}</p>}
  </div>

  return <div className="flex h-full min-h-0 flex-col gap-2 text-foreground">
    <div className="flex items-center gap-1">
      {!floating && <Button variant="ghost" size="sm" className="h-7 px-2 text-xs" onClick={() => void leave()}>← 列表</Button>}
      <span className="flex-1 truncate text-[11px] text-muted-foreground" aria-live="polite">{error ? "保存失败" : dirty ? "保存中…" : !savedOnce ? "草稿未保存" : "已保存"}</span>
      <button title={pinned ? "取消置顶" : "置顶悬浮便签"} aria-label={pinned ? "取消置顶" : "置顶"}
        className="rounded-md p-1.5 hover:bg-secondary" onClick={() => void changeOptions(!pinned, autoHide)}>
        {pinned ? <Pin className="h-3.5 w-3.5 text-primary" /> : <PinOff className="h-3.5 w-3.5" />}
      </button>
      {!floating && <Button variant="outline" size="sm" className="h-7 px-2 text-xs"
        disabled={!draft.title.trim() && !draft.content.trim()}
        onClick={() => void save().then(() => openNoteWindow(note.id)).then(() => onBack?.()).catch(e => setError(String(e)))}>贴到桌面</Button>}
    </div>
    <div className="flex items-center gap-1.5" aria-label="便签纸颜色">
      <span className="mr-1 text-[11px] text-muted-foreground">便签纸</span>
      {(Object.entries(NOTE_COLORS) as Array<[keyof typeof NOTE_COLORS, (typeof NOTE_COLORS)[keyof typeof NOTE_COLORS]]>).map(([color, theme]) =>
        <button key={color} type="button" title={theme.label} aria-label={theme.label} aria-pressed={note.color === color}
          className={`h-5 w-5 rounded-full border border-black/10 ${note.color === color ? "ring-2 ring-primary ring-offset-1" : ""}`}
          style={{ backgroundColor: theme.dot }}
          disabled={!floating && !draft.title.trim() && !draft.content.trim()}
          onClick={() => void save().then(() => setNoteColor(note.id, color)).then(onSavedRef.current).catch(e => setError(String(e)))} />)}
    </div>
    <div className="flex items-center gap-1">
      <input aria-label="便签标题" value={draft.title || suggestNoteTitle(draft.content)} onChange={e => edit({ title: e.target.value })}
        className="h-9 min-w-0 flex-1 bg-transparent text-base font-semibold outline-none placeholder:text-muted-foreground" placeholder="输入正文后自动生成标题" />
      {draft.title && <button type="button" className="shrink-0 text-[11px] text-muted-foreground hover:text-foreground"
        title="改回根据正文自动生成标题" onClick={() => edit({ title: "" })}>自动标题</button>}
    </div>
    <input aria-label="便签分类" value={draft.category || ""} onChange={e => edit({ category: e.target.value })}
      className="h-6 w-full bg-transparent text-[11px] text-muted-foreground outline-none placeholder:text-muted-foreground/70" placeholder="分类（可选）" />
    <div className="note-editor-body min-h-0 flex-1">
      {body}
    </div>
    <div className="flex items-center gap-2">
      <label className="flex items-center gap-1 text-[11px] text-muted-foreground" title="鼠标移开后收成小边签，移回后展开；置顶仍可同时使用">
        <input type="checkbox" checked={autoHide} onChange={e => void changeOptions(pinned, e.target.checked)} />鼠标移开收起
      </label>
      <span className="flex-1" />
      <button className="flex items-center gap-1 text-[11px] text-muted-foreground hover:text-foreground" onClick={() => void navigator.clipboard.writeText(draft.content).catch(e => setError(String(e)))}><Copy className="h-3 w-3" />复制</button>
    </div>
    <div className="flex flex-wrap items-center gap-1 border-t border-border/60 pt-2">
      <Sparkles className="mr-1 h-3.5 w-3.5 text-primary" />
      {([ ["note_tidy", "整理文字"], ["note_summary", "提炼要点"], ["note_checklist", "整理为清单"] ] as const).map(([action, label]) =>
        <Button key={action} variant="outline" size="sm" disabled={busy} className="h-7 px-2 text-[11px]"
          onMouseDown={event => event.preventDefault()} onClick={() => void runAi(action)}>{label}</Button>)}
      {undo && draft.content === undo.after && <button className="text-[11px] text-primary" onMouseDown={event => event.preventDefault()} onClick={() => { edit({ content: undo.before }); setUndo(null) }}>撤回 AI 修改</button>}
    </div>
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
