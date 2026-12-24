import { copyNoteContent } from "@/lib/note-clipboard"
import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { listen } from "@tauri-apps/api/event"
import { invoke } from "@tauri-apps/api/core"
import { Copy, ExternalLink, Eye, EyeOff, Trash2, Search, Pin, PinOff, MoreHorizontal, Sparkles, Pencil } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { NoteEditor } from "@/components/note-editor"
import { deleteNote, listNotes, newNoteDraft, noteColor, openNoteWindow, privacyStatus, setNoteOptions, setNotePrivacy, togglePrivacyAll, type Note, type PrivacyStatus } from "@/lib/notes"
import { ContextMenu, ContextMenuTrigger, ContextMenuContent, ContextMenuItem, ContextMenuSeparator, ContextMenuSub, ContextMenuSubTrigger, ContextMenuSubContent, ContextMenuPortal } from "@/components/ui/context-menu"
import { DropdownMenu, DropdownMenuTrigger, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuSub, DropdownMenuSubTrigger, DropdownMenuSubContent, DropdownMenuPortal } from "@/components/ui/dropdown-menu"
import { noteDisplayTitle, noteTextOnly } from "@/lib/note-title"

function noteTime(timestamp: number): string {
  if (!timestamp) return ""
  const date = new Date(timestamp)
  if (Number.isNaN(date.getTime())) return ""
  const now = new Date()
  const time = date.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit", hour12: false })
  return date.toDateString() === now.toDateString() ? `今天 ${time}` : `${date.getMonth() + 1}月${date.getDate()}日 ${time}`
}

function highlight(text: string, query: string) {
  const needle = query.trim().toLocaleLowerCase()
  if (!needle) return text
  const index = text.toLocaleLowerCase().indexOf(needle)
  return index < 0 ? text : <>{text.slice(0, index)}<mark className="note-search-match">{text.slice(index, index + needle.length)}</mark>{text.slice(index + needle.length)}</>
}

export function NotesPanel() {
  const [notes, setNotes] = useState<Note[]>([])
  const [draftNote, setDraftNote] = useState<Note | null>(null)
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [search, setSearch] = useState("")
  const [category, setCategory] = useState("")
  const [error, setError] = useState("")
  const [copiedId, setCopiedId] = useState<string | null>(null)
  const [privacy, setPrivacy] = useState<PrivacyStatus | null>(null)
  const detachedClickTimers = useRef(new Map<string, number>())

  const refresh = useCallback(() => {
    void listNotes().then(setNotes).catch(e => setError(String(e)))
    void privacyStatus().then(setPrivacy).catch(() => {})
  }, [])
  useEffect(() => {
    refresh()
    let disposed = false
    let off: (() => void) | undefined
    void listen("notes-changed", refresh).then(unlisten => { if (disposed) unlisten(); else off = unlisten })
    return () => { disposed = true; off?.() }
  }, [refresh])
  useEffect(() => {
    if (!copiedId) return
    const timer = window.setTimeout(() => setCopiedId(null), 1600)
    return () => window.clearTimeout(timer)
  }, [copiedId])
  useEffect(() => () => {
    for (const timer of detachedClickTimers.current.values()) window.clearTimeout(timer)
    detachedClickTimers.current.clear()
  }, [])

  const selected = draftNote?.id === selectedId ? draftNote : notes.find(n => n.id === selectedId)
  const categories = useMemo(() => [...new Set(notes.map(n => n.category).filter((v): v is string => !!v))], [notes])
  const filtered = notes.filter(n => (!category || n.category === category) &&
    (!search || `${n.title}\n${n.content}\n${n.category || ""}`.toLowerCase().includes(search.toLowerCase())))

  const create = () => {
    const note = newNoteDraft()
    setDraftNote(note)
    setSelectedId(note.id)
    setError("")
  }

  const remove = async (note: Note) => {
    if (!window.confirm(`删除便签“${noteDisplayTitle(note)}”？此操作不会删除旧短语备份。`)) return
    try { await deleteNote(note.id); setNotes(previous => previous.filter(n => n.id !== note.id)) }
    catch (e) { setError(String(e)) }
  }

  const copyNote = (note: Note) => void copyNoteContent(note.content)
    .then(() => { setError(""); setCopiedId(note.id) }).catch(e => setError(`复制失败：${String(e)}`))
  const pinNote = (note: Note) => void setNoteOptions(note.id, !note.pinned, note.auto_hide)
    .then(refresh).catch(e => setError(String(e)))
  const runAi = (note: Note, action: "note_key_points" | "note_actions") => {
    const text = noteTextOnly(note.content)
    if (!text) { setError("便签没有可处理的文字"); return }
    void invoke("open_ai_reply_window", { text, source: "note", noteId: note.id, action, noteSnapshot: note.content })
      .catch(e => setError(String(e)))
  }

  if (selected) return <NoteEditor key={selected.id} note={selected}
    onSaved={saved => {
      if (draftNote?.id === saved.id) setDraftNote(saved)
      else setNotes(previous => previous.map(n => n.id === saved.id ? saved : n))
    }}
    onBack={() => { setDraftNote(null); setSelectedId(null); refresh() }} />

  return <div className="flex h-full min-h-0 flex-col gap-2">
    <div className="flex gap-2">
      <div className="relative min-w-0 flex-1"><Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground" />
        <Input aria-label="搜索便签" placeholder="搜索便签…" value={search} onChange={e => setSearch(e.target.value)}
          className="h-9 w-full rounded-xl border-border/60 bg-card pl-9 text-xs" /></div>
      <Button size="sm" className="h-9 rounded-xl px-3 text-xs" onClick={create}>+ 新建</Button>
    </div>
    {categories.length > 0 && <div className="flex gap-1 overflow-x-auto pb-0.5">
      {["", ...categories].map(c => <button key={c || "all"} onClick={() => setCategory(c)}
        className={`shrink-0 rounded-full px-2 py-0.5 text-[11px] ${category === c ? "bg-primary text-primary-foreground" : "bg-secondary text-muted-foreground"}`}>
        {c || "全部"}</button>)}
    </div>}
    {error && <p role="alert" className="text-xs text-destructive">{error}</p>}
    {(privacy?.all_hidden || (privacy?.local_hidden.length ?? 0) > 0) && <div className="rounded-lg border border-primary/25 bg-accent/40 px-2 py-1.5 text-[11px] text-foreground">
      <div className="flex items-center gap-2">
        <EyeOff className="h-3.5 w-3.5 shrink-0 text-primary" />
        <span className="flex-1">
          {privacy?.all_hidden ? "全部便签已临时隐藏" : `${privacy?.local_hidden.length} 张便签处于隐私隐藏`}
        </span>
        <button type="button" className="shrink-0 rounded bg-primary px-2 py-0.5 text-[11px] text-primary-foreground"
          onClick={() => {
            if (privacy?.all_hidden) void togglePrivacyAll().then(() => refresh()).catch(e => setError(String(e)))
            else void Promise.all((privacy?.local_hidden ?? []).map(noteId => setNotePrivacy(noteId, false)))
              .then(() => refresh()).catch(e => setError(String(e)))
          }}>恢复显示</button>
      </div>
      <p className="mt-0.5 pl-5 opacity-60">隐藏只影响窗口显示，内容、位置和颜色都不会改变。</p>
    </div>}
    <div className="min-h-0 flex-1 space-y-1.5 overflow-y-auto">
      {filtered.map(note => <ContextMenu key={note.id}><ContextMenuTrigger asChild><article className="note-list-card group" style={{ borderLeftColor: noteColor(note.color).dot }}>
        <button className="note-card-content focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          onClick={event => {
            if (!note.detached) { setSelectedId(note.id); return }
            const pending = detachedClickTimers.current.get(note.id)
            if (event.detail > 1) {
              if (pending) window.clearTimeout(pending)
              detachedClickTimers.current.delete(note.id)
              setSelectedId(note.id)
            } else if (event.detail === 0) {
              void openNoteWindow(note.id).catch(() => setSelectedId(note.id))
            } else {
              const timer = window.setTimeout(() => {
                detachedClickTimers.current.delete(note.id)
                void openNoteWindow(note.id).catch(() => setSelectedId(note.id))
              }, 450)
              detachedClickTimers.current.set(note.id, timer)
            }
          }}
          onDoubleClick={event => {
            event.preventDefault()
            const pending = detachedClickTimers.current.get(note.id)
            if (pending) window.clearTimeout(pending)
            detachedClickTimers.current.delete(note.id)
            setSelectedId(note.id)
          }}>
          <div className="flex items-center gap-2">
            <span className="note-card-dot" style={{ backgroundColor: noteColor(note.color).dot }} />
            <span className="min-w-0 flex-1 truncate text-sm font-semibold">{highlight(noteDisplayTitle(note), search)}</span>
            {note.privacy_local && <span className="text-[10px] text-muted-foreground">已隐藏</span>}
            {note.pinned && <Pin className="h-3.5 w-3.5 shrink-0 text-primary" aria-label="窗口已置顶" />}
          </div>
          <p className="note-card-preview">{highlight(noteTextOnly(note.content) || (note.content ? "图片便签" : "空白便签"), search)}</p>
        </button>
        {note.category && <span className="note-card-category">{note.category}</span>}
        <div className="note-card-footer">
          <span className="note-card-time">{copiedId === note.id ? <span role="status">已复制</span> : noteTime(note.updated_at)}</span>
          <button className="note-card-action" title="复制内容" aria-label={`复制${noteDisplayTitle(note)}`} onClick={() => copyNote(note)}><Copy size={15} /></button>
          {!note.privacy_local && <button className="note-card-action" title="把文字副本挂到截图晾衣架" aria-label="挂到晾衣架"
            onClick={() => void invoke("shot_line",{action:"paper",text:[note.title,note.content].filter(Boolean).join("\n")}).catch(e=>setError(String(e)))}>挂</button>}
          {note.privacy_local
            ? <button className="note-card-action" title="恢复显示" aria-label={`恢复${noteDisplayTitle(note)}`} onClick={() => void setNotePrivacy(note.id, false).then(refresh).catch(e => setError(String(e)))}><Eye size={15} /></button>
            : <button className="note-card-action" title="贴到桌面" aria-label={`悬浮${noteDisplayTitle(note)}`} onClick={() => void openNoteWindow(note.id).catch(e => setError(String(e)))}><ExternalLink size={15} /></button>}
          <button className="note-card-action" title="删除便签" aria-label={`删除${noteDisplayTitle(note)}`} onClick={() => void remove(note)}><Trash2 size={15} /></button>
          <DropdownMenu><DropdownMenuTrigger asChild><button className="note-card-action" title="更多操作" aria-label={`${noteDisplayTitle(note)}更多操作`}><MoreHorizontal size={16} /></button></DropdownMenuTrigger>
            <DropdownMenuContent align="end"><DropdownMenuItem onSelect={() => setSelectedId(note.id)}><Pencil />编辑</DropdownMenuItem>
              <DropdownMenuItem onSelect={() => pinNote(note)}>{note.pinned ? <PinOff /> : <Pin />}{note.pinned ? "取消窗口置顶" : "窗口置顶"}</DropdownMenuItem>
              <DropdownMenuSeparator /><DropdownMenuSub><DropdownMenuSubTrigger><Sparkles className="mr-2 h-4 w-4" />AI 处理</DropdownMenuSubTrigger>
                <DropdownMenuPortal><DropdownMenuSubContent><DropdownMenuItem onSelect={() => runAi(note, "note_key_points")}>要点总结</DropdownMenuItem><DropdownMenuItem onSelect={() => runAi(note, "note_actions")}>行动建议</DropdownMenuItem></DropdownMenuSubContent></DropdownMenuPortal>
              </DropdownMenuSub></DropdownMenuContent></DropdownMenu>
        </div>
      </article></ContextMenuTrigger><ContextMenuContent collisionPadding={6} className="max-w-[calc(100vw-12px)] overflow-y-auto"><ContextMenuItem onSelect={() => setSelectedId(note.id)}><Pencil />编辑</ContextMenuItem>
        <ContextMenuItem onSelect={() => copyNote(note)}><Copy />复制</ContextMenuItem><ContextMenuItem onSelect={() => pinNote(note)}>{note.pinned ? <PinOff /> : <Pin />}{note.pinned ? "取消窗口置顶" : "窗口置顶"}</ContextMenuItem>
        <ContextMenuItem onSelect={() => void openNoteWindow(note.id).catch(e => setError(String(e)))}><ExternalLink />贴到桌面</ContextMenuItem>
        <ContextMenuSeparator /><ContextMenuSub><ContextMenuSubTrigger><Sparkles className="mr-2 h-4 w-4" />AI 处理</ContextMenuSubTrigger><ContextMenuPortal><ContextMenuSubContent collisionPadding={6} className="max-h-[calc(100vh-12px)] max-w-[calc(100vw-12px)] overflow-y-auto">
          <ContextMenuItem onSelect={() => runAi(note, "note_key_points")}>要点总结</ContextMenuItem><ContextMenuItem onSelect={() => runAi(note, "note_actions")}>行动建议</ContextMenuItem>
        </ContextMenuSubContent></ContextMenuPortal></ContextMenuSub><ContextMenuSeparator /><ContextMenuItem variant="destructive" onSelect={() => void remove(note)}><Trash2 />删除</ContextMenuItem>
      </ContextMenuContent></ContextMenu>)}
      {filtered.length === 0 && <p className="py-10 text-center text-xs text-muted-foreground">{notes.length ? "没有找到便签" : "暂无便签，点“新建”开始记录"}</p>}
    </div>
  </div>
}
