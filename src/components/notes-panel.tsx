import { useCallback, useEffect, useMemo, useState } from "react"
import { listen } from "@tauri-apps/api/event"
import { Copy, ExternalLink, Trash2 } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { NoteEditor } from "@/components/note-editor"
import { deleteNote, listNotes, newNoteDraft, noteColor, openNoteWindow, type Note } from "@/lib/notes"
import { noteDisplayTitle } from "@/lib/note-title"

export function NotesPanel() {
  const [notes, setNotes] = useState<Note[]>([])
  const [draftNote, setDraftNote] = useState<Note | null>(null)
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [search, setSearch] = useState("")
  const [category, setCategory] = useState("")
  const [error, setError] = useState("")

  const refresh = useCallback(() => { void listNotes().then(setNotes).catch(e => setError(String(e))) }, [])
  useEffect(() => {
    refresh()
    let disposed = false
    let off: (() => void) | undefined
    void listen("notes-changed", refresh).then(unlisten => { if (disposed) unlisten(); else off = unlisten })
    return () => { disposed = true; off?.() }
  }, [refresh])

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

  if (selected) return <NoteEditor key={selected.id} note={selected}
    onSaved={saved => {
      if (draftNote?.id === saved.id) setDraftNote(saved)
      else setNotes(previous => previous.map(n => n.id === saved.id ? saved : n))
    }}
    onBack={() => { setDraftNote(null); setSelectedId(null); refresh() }} />

  return <div className="flex h-full min-h-0 flex-col gap-2">
    <div className="flex gap-1.5">
      <Input aria-label="搜索便签" placeholder="搜索便签…" value={search} onChange={e => setSearch(e.target.value)}
        className="h-8 flex-1 border-border/60 bg-card text-xs" />
      <Button size="sm" className="h-8 px-2.5 text-xs" onClick={create}>+ 新建</Button>
    </div>
    {categories.length > 0 && <div className="flex gap-1 overflow-x-auto pb-0.5">
      {["", ...categories].map(c => <button key={c || "all"} onClick={() => setCategory(c)}
        className={`shrink-0 rounded-full px-2 py-0.5 text-[11px] ${category === c ? "bg-primary text-primary-foreground" : "bg-secondary text-muted-foreground"}`}>
        {c || "全部"}</button>)}
    </div>}
    {error && <p role="alert" className="text-xs text-destructive">{error}</p>}
    <div className="min-h-0 flex-1 space-y-2 overflow-y-auto">
      {filtered.map(note => <div key={note.id} className="group rounded-xl border border-border/65 bg-card p-2.5 hover:border-primary/35"
        style={{ borderLeftWidth: 4, borderLeftColor: noteColor(note.color).dot }}>
        <button className="block w-full text-left" onClick={() => {
          if (note.detached) void openNoteWindow(note.id).catch(() => setSelectedId(note.id))
          else setSelectedId(note.id)
        }}>
          <div className="flex items-center gap-2">
            <span className="flex-1 truncate text-sm font-medium">{noteDisplayTitle(note)}</span>
            {note.pinned && <span className="text-[10px] text-primary">置顶</span>}
          </div>
          <p className="mt-1 line-clamp-2 whitespace-pre-wrap text-xs leading-5 text-muted-foreground">{note.content || "空白便签"}</p>
        </button>
        <div className="mt-2 flex items-center justify-end gap-1 border-t border-border/50 pt-1">
          <button className="rounded p-1 text-muted-foreground hover:bg-secondary hover:text-foreground" title="复制内容" aria-label={`复制${noteDisplayTitle(note)}`}
            onClick={() => void navigator.clipboard.writeText(note.content).catch(e => setError(String(e)))}><Copy className="h-3.5 w-3.5" /></button>
          <button className="rounded p-1 text-muted-foreground hover:bg-secondary hover:text-foreground" title="贴到桌面" aria-label={`悬浮${noteDisplayTitle(note)}`}
            onClick={() => void openNoteWindow(note.id).catch(e => setError(String(e)))}><ExternalLink className="h-3.5 w-3.5" /></button>
          <button className="rounded p-1 text-muted-foreground hover:bg-destructive/10 hover:text-destructive" title="删除便签" aria-label={`删除${noteDisplayTitle(note)}`}
            onClick={() => void remove(note)}><Trash2 className="h-3.5 w-3.5" /></button>
        </div>
      </div>)}
      {filtered.length === 0 && <p className="py-10 text-center text-xs text-muted-foreground">{notes.length ? "没有找到便签" : "暂无便签，点“新建”开始记录"}</p>}
    </div>
  </div>
}
