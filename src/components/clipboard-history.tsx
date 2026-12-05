import { useState, useEffect, useCallback, useMemo, useRef } from "react"
import { Copy, FileText, Image as ImageIcon, Trash2, Pin, Clock, Search, MoreHorizontal, X, FileIcon, Sparkles, ExternalLink } from "lucide-react"
import { listen, emit } from "@tauri-apps/api/event"
import { invoke } from "@tauri-apps/api/core"
import { loadClipboard, loadClipboardIds, saveClipboardItem, deleteClipboardItem, deleteClipboardItems, clearClipboardHistory, toggleClipboardPins, createTaskFromClipboard, loadOpenTaskSourceKeys, deleteTaskFromDb, findOpenTaskForClipboard } from "@/lib/db"
import { suggestClipboardTask, clipboardTaskKey } from "@/lib/clipboard-task"
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { AlertDialog, AlertDialogAction, AlertDialogCancel, AlertDialogContent, AlertDialogDescription, AlertDialogFooter, AlertDialogHeader, AlertDialogTitle } from "@/components/ui/alert-dialog"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Badge } from "@/components/ui/badge"
import { Checkbox } from "@/components/ui/checkbox"
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu"
import { toast } from "sonner"
import { useSettings } from "@/lib/settings-context"
import { ClipboardAiDialog, clipboardAiLabels, type ClipboardAiAction } from "@/components/clipboard-ai-dialog"
import { formatFileSize, formatTimeAgo } from "@/lib/utils"

// ─── 类型 ──────────────────────────────────────────

interface SmartFormData {
  taskType: string; deadline: number | null
  dateOnly?: boolean
  relatedUrls: Array<{ title: string; url: string }>
  description: string; requirements: string[]
  completed: boolean; createdAt: number; rawText: string
}

interface ClipboardItem {
  id: string; content: string; type: "text" | "image" | "file" | "form"
  timestamp: Date; pinned: boolean
  filePath?: string; fileName?: string; fileSize?: number
  smartForm?: SmartFormData
}

interface ClipboardPayload {
  type: "text" | "image" | "files"
}

type FilterType = "all" | "text" | "image" | "file" | "form"

// ─── 智能表单引擎 ────────────────────────────────

function processSmartForm(item: ClipboardItem): SmartFormData {
  const timestamp = item.timestamp.getTime()
  const suggestion = suggestClipboardTask({ ...item, timestamp })
  return { taskType: suggestion.title, deadline: suggestion.deadline?.getTime() ?? null, dateOnly: suggestion.dateOnly, relatedUrls: suggestion.links, description: item.content, requirements: [], completed: false, createdAt: timestamp, rawText: item.content }
}

const filterLabels: Record<FilterType, string> = { all: "全部", text: "文本", image: "图片", file: "文件", form: "待办建议" }

async function copyImageToClipboard(dataUrl: string) {
  const r = await fetch(dataUrl); const blob = await r.blob()
  await navigator.clipboard.write([new ClipboardItem({ [blob.type]: blob })])
}

// ─── 智能表单弹窗 ─────────────────────────────────

function SmartFormDialog({ open, onClose, smartForm, onConfirm }: { open: boolean; onClose: () => void; smartForm: SmartFormData; onConfirm: (d: SmartFormData) => void }) {
  const [deadline, setDeadline] = useState<number | null>(smartForm.deadline)
  const [title, setTitle] = useState(smartForm.taskType)
  const [checkedUrls, setCheckedUrls] = useState<Set<string>>(new Set(smartForm.relatedUrls.map(u=>u.url)))
  const quickTimes: [string, () => number][] = [
    ["1小时后", () => Date.now()+3600000], ["4小时后", () => Date.now()+14400000],
    ["明天上午", () => { const d=new Date(); d.setDate(d.getDate()+1); d.setHours(9,0,0,0); return d.getTime() }],
    ["本周五", () => { const d=new Date(); d.setDate(d.getDate()+((5-d.getDay()+7)%7||7)); d.setHours(18,0,0,0); return d.getTime() }],
    ["不设置", () => 0],
  ]
  return (
    <Dialog open={open} onOpenChange={onClose}>
      <DialogContent className="max-w-sm"><DialogHeader><DialogTitle className="flex items-center gap-2"><Sparkles className="h-4 w-4 text-primary" />创建待办</DialogTitle></DialogHeader>
        <div className="space-y-3">
          <div><label className="text-xs font-medium text-foreground">任务标题</label><Input value={title} onChange={e => setTitle(e.target.value)} className="mt-1 h-8 text-sm" /></div>
          <div><label className="text-xs font-medium text-foreground">截止时间</label>
            <div className="flex flex-wrap gap-1.5 mt-1">{quickTimes.map(([l,fn])=>(<Button key={l} variant="outline" size="sm" className="h-7 text-xs px-2" onClick={()=>setDeadline(fn()||null)}>{l}</Button>))}</div>
            {deadline ? <p className="text-xs text-muted-foreground mt-1">{smartForm.dateOnly && deadline === smartForm.deadline ? `${new Date(deadline).toLocaleDateString("zh-CN")}（全天）` : new Date(deadline).toLocaleString("zh-CN")}</p> : <p className="text-xs text-muted-foreground mt-1">未设期限</p>}
          </div>
          {smartForm.relatedUrls.length>0 && <div><label className="text-xs font-medium text-foreground">关联表格</label>
            <div className="space-y-1.5 mt-1">{smartForm.relatedUrls.map((u,i)=>(<div key={i} className="flex items-center gap-2"><Checkbox checked={checkedUrls.has(u.url)} onCheckedChange={c=>{const n=new Set(checkedUrls); c?n.add(u.url):n.delete(u.url); setCheckedUrls(n)}} /><span className="text-xs flex-1 truncate">{u.title}</span><ExternalLink className="h-3.5 w-3.5 text-muted-foreground cursor-pointer hover:text-primary shrink-0" onClick={()=>{import('@tauri-apps/plugin-shell').then(m=>m.open(u.url))}} /></div>))}</div></div>}
          {smartForm.requirements.length>0 && <div><label className="text-xs font-medium text-foreground">填报要求</label><div className="text-xs text-muted-foreground mt-1 space-y-0.5">{smartForm.requirements.map((r,i)=><p key={i}>· {r}</p>)}</div></div>}
          <div><label className="text-xs font-medium text-foreground">原始消息</label><div className="text-xs text-muted-foreground mt-1 bg-secondary/30 rounded-lg p-2 max-h-24 overflow-y-auto whitespace-pre-wrap break-all">{smartForm.rawText}</div></div>
          <div className="flex gap-2 justify-end pt-1"><Button variant="outline" size="sm" onClick={onClose}>取消</Button><Button size="sm" disabled={!title.trim()} onClick={()=>onConfirm({...smartForm,taskType:title.trim(),deadline,relatedUrls:smartForm.relatedUrls.filter(u=>checkedUrls.has(u.url))})}>创建待办</Button></div>
        </div>
      </DialogContent>
    </Dialog>
  )
}

// ─── 剪贴板界面通知；后台录制由 Rust 线程完成 ──────────────

function persistItem(item: ClipboardItem) {
  saveClipboardItem({
    id: item.id, content: item.content, type: item.type,
    timestamp: item.timestamp.getTime(), pinned: item.pinned,
    filePath: item.filePath, fileName: item.fileName, fileSize: item.fileSize,
    smartForm: item.smartForm ? JSON.stringify(item.smartForm) : undefined,
  }).catch(() => {})
}

export function useClipboardRecorder() {
  useEffect(() => {
    const unlisten = listen<ClipboardPayload>("clipboard-change", e => {
      const label = e.payload.type === "image" ? "图片" : e.payload.type === "files" ? "文件" : "文本"
      toast(`新${label}已记录`, { duration: 1200, className: "text-xs" })
    })
    return () => { unlisten.then(f => f()) }
  }, [])
}

// ─── 主组件 ───────────────────────────────────────

export function ClipboardHistory() {
  const [items, setItems] = useState<ClipboardItem[]>([])
  const [aiEntryEnabled, setAiEntryEnabled] = useState(() => localStorage.getItem("clipboard-ai-entry") !== "0")
  useEffect(() => { const sync = () => setAiEntryEnabled(localStorage.getItem("clipboard-ai-entry") !== "0"); window.addEventListener("clipboard-ai-entry-changed", sync); return () => window.removeEventListener("clipboard-ai-entry-changed", sync) }, [])
  const [searchQuery, setSearchQuery] = useState("")
  const [filter, setFilter] = useState<FilterType>("all")
  const [dbLoaded, setDbLoaded] = useState(false)
  const [previewImage, setPreviewImage] = useState<string | null>(null)
  const [formDialog, setFormDialog] = useState<{ open: boolean; smartForm: SmartFormData; itemId: string }>({ open: false, smartForm: null as unknown as SmartFormData, itemId: "" })
  const [creatingId, setCreatingId] = useState<string | null>(null)
  const [createdIds, setCreatedIds] = useState<Set<string>>(new Set())
  const [editItem, setEditItem] = useState<ClipboardItem | null>(null)
  const [editText, setEditText] = useState("")
  const [imgZoom, setImgZoom] = useState(1)
  const [imgPan, setImgPan] = useState({ x: 0, y: 0 })
  const [imgDragging, setImgDragging] = useState(false)
  const [dragStart, setDragStart] = useState({ x: 0, y: 0 })
  const [useRegex, setUseRegex] = useState(false)
  const [contextMenu, setContextMenu] = useState<{ x: number; y: number; item: ClipboardItem } | null>(null)
  const [batchMode, setBatchMode] = useState(false)
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set())
  const [deleteRequest, setDeleteRequest] = useState<{ ids: string[]; all: boolean } | null>(null)
  const [deleting, setDeleting] = useState(false)
  const refreshVersion = useRef(0)
  const clearingHistory = useRef(false)
  const [aiSelection, setAiSelection] = useState<{ action: ClipboardAiAction; source: string } | null>(null)
  const { showCategoryCount, clipboardMaxItems, aiClipboardEnabled, aiClipboardVisible, setAiClipboardVisible } = useSettings()
  const maxItems = clipboardMaxItems || 100

  const refresh = useCallback(() => {
    if (clearingHistory.current) return
    const version = ++refreshVersion.current
    Promise.all([loadClipboard(), loadOpenTaskSourceKeys()]).then(async ([rows, keys]) => {
      const mapped: ClipboardItem[] = rows.map(r=>({ id: r.id, content: r.content, type: (r.type==="text"||r.type==="image"||r.type==="file"||r.type==="form") ? r.type as ClipboardItem["type"] : "text", timestamp: new Date(r.timestamp), pinned: r.pinned, filePath: r.filePath, fileName: r.fileName, fileSize: r.fileSize, smartForm: r.smartForm?JSON.parse(r.smartForm):undefined }))
      const linked = await Promise.all(mapped.map(async item => ({ id: item.id, key: await clipboardTaskKey({ ...item, timestamp: item.timestamp.getTime() }) })))
      if (clearingHistory.current || version !== refreshVersion.current) return
      setItems(mapped)
      setCreatedIds(new Set(linked.filter(item => keys.has(item.key)).map(item => item.id)))
      setDbLoaded(true)
    }).catch(e => { if (version === refreshVersion.current) { console.error("Clipboard load failed:", e); setDbLoaded(true) } })
  }, [])

  useEffect(() => { refresh() }, [refresh])
  useEffect(() => { const unlisten = listen("clipboard-recorded", () => refresh()); return () => { unlisten.then(f => f()) } }, [refresh])
  useEffect(() => { const unlisten = listen("tasks-changed", () => refresh()); return () => { unlisten.then(f => f()) } }, [refresh])

  const persist = useCallback((item: ClipboardItem) => { saveClipboardItem({ id: item.id, content: item.content, type: item.type, timestamp: item.timestamp.getTime(), pinned: item.pinned, filePath: item.filePath, fileName: item.fileName, fileSize: item.fileSize, smartForm: item.smartForm?JSON.stringify(item.smartForm):undefined }).catch(()=>{}) }, [])


  // DB实时清理：超出maxItems的非置顶条目从数据库删除
  useEffect(() => {
    if (items.length <= maxItems) return
    const excess = items.slice(maxItems).filter(i => !i.pinned)
    for (const item of excess) { deleteClipboardItem(item.id).catch(() => {}) }
  }, [items.length, maxItems])

  const handleDelete = (id: string) => { setItems(prev => prev.filter(i => i.id !== id)); deleteClipboardItem(id).catch(() => {}) }
  const handleTogglePin = (id: string) => { setItems(prev => prev.map(i => { if (i.id !== id) return i; const u = { ...i, pinned: !i.pinned }; persist(u); return u })) }
  const handleCopy = async (item: ClipboardItem) => {
    if (item.type === "image") {
      await copyImageToClipboard(item.content)
      try { await invoke("paste_snippet", { content: "" }) } catch (_) {}
    } else {
      try { await invoke("paste_snippet", { content: item.content }) } catch (_) {}
    }
  }

  const createFromItem = async (item: ClipboardItem, data?: SmartFormData, allowDuplicate = false) => {
    if (creatingId) return
    setCreatingId(item.id)
    try {
      const result = await createTaskFromClipboard({ ...item, timestamp: item.timestamp.getTime() }, { ...(data ? { title: data.taskType, deadline: data.deadline ? new Date(data.deadline) : null, dateOnly: !!data.dateOnly && data.deadline === suggestClipboardTask({ ...item, timestamp: item.timestamp.getTime() }).deadline?.getTime(), links: data.relatedUrls } : {}), allowDuplicate })
      setCreatedIds(prev => new Set(prev).add(item.id))
      toast.success(result.created ? "待办已创建" : "已关联现有待办", { action: result.created ? { label: "撤销", onClick: () => { deleteTaskFromDb(result.task.id).then(refresh).catch(error => toast.error(`撤销失败：${String(error)}`)) } } : { label: "查看", onClick: () => { void emit("view-todo-task", result.task.id) } } })
      setFormDialog({ open: false, smartForm: null as unknown as SmartFormData, itemId: "" })
    } catch (error) { toast.error(`创建失败：${String(error)}`) }
    finally { setCreatingId(null) }
  }
  const handleSmartFormConfirm = (data: SmartFormData) => {
    const item = items.find(i => i.id === formDialog.itemId)
    if (item) void createFromItem(item, data)
  }

  const filteredItems = useMemo(() => items.filter(item => {
    if (searchQuery) {
      if (useRegex) {
        try { if (!new RegExp(searchQuery, 'i').test(item.content)) return false } catch (_) { return false }
      } else {
        if (!item.content.toLowerCase().includes(searchQuery.toLowerCase())) return false
      }
    }
    if (filter === "all") return true; if (filter === "form") return suggestClipboardTask({ ...item, timestamp: item.timestamp.getTime() }).suggested; if (filter === "text") return item.type === "text" || item.type === "form"; return item.type === filter
  }).sort((a, b) => { if (a.pinned !== b.pinned) return a.pinned ? -1 : 1; return b.timestamp.getTime() - a.timestamp.getTime() }), [items, searchQuery, filter, useRegex])

  const counts = useMemo(() => items.reduce((c, i) => { c.all++; if (suggestClipboardTask({ ...i, timestamp: i.timestamp.getTime() }).suggested) c.form++; if (i.type === "image") c.image++; else if (i.type === "file") c.file++; else c.text++; return c }, { all: 0, text: 0, image: 0, file: 0, form: 0 }), [items])

  const selectAll = useCallback(() => {
    void loadClipboardIds().then(ids => {
      setBatchMode(true)
      setSelectedIds(new Set(ids))
    }).catch(error => toast.error(`全选失败：${String(error)}`))
  }, [])

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!event.ctrlKey || event.altKey || event.key.toLowerCase() !== "a") return
      if (event.target instanceof HTMLElement && event.target.closest('input, textarea, [contenteditable], [role="textbox"]')) return
      if (document.querySelector('[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"]')) return
      event.preventDefault()
      selectAll()
    }
    document.addEventListener("keydown", onKeyDown)
    return () => document.removeEventListener("keydown", onKeyDown)
  }, [selectAll])

  const requestClearAll = () => {
    void loadClipboardIds().then(ids => {
      if (ids.length) setDeleteRequest({ ids, all: true })
    }).catch(error => toast.error(`读取剪切板失败：${String(error)}`))
  }

  const confirmDelete = async () => {
    if (!deleteRequest || deleting) return
    clearingHistory.current = true
    refreshVersion.current++
    setDeleting(true)
    try {
      if (deleteRequest.all) await clearClipboardHistory()
      else await deleteClipboardItems(deleteRequest.ids)
      const removed = new Set(deleteRequest.ids)
      setItems(previous => deleteRequest.all ? [] : previous.filter(item => !removed.has(item.id)))
      setSelectedIds(new Set())
      setBatchMode(false)
      setDeleteRequest(null)
      toast.success(deleteRequest.all ? "剪切板历史已清空" : `已删除 ${deleteRequest.ids.length} 条记录`)
    } catch (error) {
      toast.error(`删除失败：${String(error)}`)
    } finally {
      clearingHistory.current = false
      refresh()
      setDeleting(false)
    }
  }

  return (
    <div className="flex h-full flex-col">
      <div className="mb-2 flex gap-1 items-center">
        <div className="relative flex-1"><Search className="absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground" /><Input placeholder={useRegex ? "正则搜索..." : "搜索剪切板..."} value={searchQuery} onChange={e => setSearchQuery(e.target.value)} className="pl-9 pr-12 bg-secondary/50 border-0 focus-visible:ring-1" /></div>
        <button onClick={() => setUseRegex(!useRegex)} className={`text-[10px] shrink-0 px-1.5 py-0.5 rounded ${useRegex ? "bg-primary/15 text-primary font-medium" : "text-muted-foreground/50 hover:text-muted-foreground"}`}>.*</button>
      </div>
      <div className="flex gap-1.5 mb-2 flex-wrap items-center">{(Object.keys(filterLabels) as FilterType[]).map(ft => (<Button key={ft} variant={filter===ft?"default":"ghost"} size="sm" onClick={()=>setFilter(ft)} className="h-7 text-xs px-2.5">{filterLabels[ft]}{showCategoryCount&&<Badge variant="secondary" className="h-4 text-[10px] px-1 ml-1">{counts[ft]}</Badge>}</Button>))}<div className="flex-1"/>{aiClipboardEnabled && <Button variant="ghost" size="sm" onClick={() => setAiClipboardVisible(!aiClipboardVisible)} className="h-7 text-[10px] px-2">{aiClipboardVisible ? "隐藏额外 AI" : "显示额外 AI"}</Button>}<Button variant="ghost" size="sm" onClick={() => { setBatchMode(!batchMode); setSelectedIds(new Set()) }} className="h-7 text-[10px] px-2">{batchMode ? "取消" : "批量"}</Button></div>
      {batchMode && (
        <div className="flex gap-1 mb-2 flex-wrap items-center">
          <span className="text-[10px] text-muted-foreground">已选{selectedIds.size}项</span>
          <Button variant="outline" size="sm" className="h-6 text-[10px]" onClick={selectAll}>全选 Ctrl+A</Button>
          <Button variant="destructive" size="sm" className="h-6 text-[10px]" disabled={!selectedIds.size} onClick={() => setDeleteRequest({ ids: [...selectedIds], all: false })}>删除所选</Button>
          <div className="flex w-full items-center gap-1">
            <Button variant="outline" size="sm" className="h-6 text-[10px]" disabled={!selectedIds.size} onClick={() => { void toggleClipboardPins([...selectedIds]).then(() => { setSelectedIds(new Set()); refresh() }).catch(error => toast.error(`切换置顶失败：${String(error)}`)) }}>切换置顶</Button>
            <Button variant="ghost" size="sm" className="h-6 text-[10px]" onClick={() => setSelectedIds(new Set())}>清空选择</Button>
            <div className="flex-1" />
            <Button variant="ghost" size="sm" className="h-6 text-[10px] text-destructive" onClick={requestClearAll}>全部清空</Button>
          </div>
        </div>
      )}
      <div className="flex-1 w-full overflow-y-auto min-h-0 -mx-1 px-1">
          {filteredItems.map(item => (
            <div key={item.id} className="group mb-2">
              <div className="flex items-start gap-1">
                {batchMode && <div className="pt-2.5 shrink-0"><Checkbox checked={selectedIds.has(item.id)} onCheckedChange={c => { const n = new Set(selectedIds); c ? n.add(item.id) : n.delete(item.id); setSelectedIds(n) }} className="scale-75" /></div>}
                <div className="flex-1 min-w-0" onClick={() => batchMode ? (selectedIds.has(item.id) ? (setSelectedIds(prev => { const n = new Set(prev); n.delete(item.id); return n })) : (setSelectedIds(prev => new Set(prev).add(item.id)))) : handleCopy(item)} onDoubleClick={() => { if (item.type !== "image") { setEditItem(item); setEditText(item.content) } }} onContextMenu={e => { e.preventDefault(); if (!batchMode) setContextMenu({ x: e.clientX, y: e.clientY, item }) }}>
              <div className={`relative rounded-xl p-2.5 transition-all cursor-pointer ${item.pinned ? "bg-primary/5 border border-primary/20" : "bg-card hover:bg-secondary/50 border border-transparent hover:border-border"}`}>
                {item.pinned && <div className="absolute -top-1 -right-1"><div className="h-2 w-2 rounded-full bg-primary" /></div>}
                <div className="mb-1.5 flex items-center justify-between">
                  <div className="flex items-center gap-1.5">
                    <div className="flex h-5 w-5 items-center justify-center rounded-md bg-secondary text-muted-foreground">{item.type==="image"?<ImageIcon className="h-3.5 w-3.5"/>:item.type==="file"?<FileIcon className="h-3.5 w-3.5"/>:<FileText className="h-3.5 w-3.5"/>}</div>
                    {suggestClipboardTask({ ...item, timestamp: item.timestamp.getTime() }).suggested && <Badge className="h-4 text-[10px] gap-0.5"><Sparkles className="h-2.5 w-2.5"/>可创建待办</Badge>}
                  </div>
                  <div className="flex items-center gap-0.5">
                    {(item.type === "text" || item.type === "form") && (aiEntryEnabled || (aiClipboardVisible && aiClipboardEnabled)) && <DropdownMenu><DropdownMenuTrigger asChild onClick={e => e.stopPropagation()}><Button variant="ghost" size="sm" className="h-6 px-1.5 text-[10px] text-primary" aria-label="AI 处理"><Sparkles className="mr-0.5 h-3 w-3" />AI 处理</Button></DropdownMenuTrigger><DropdownMenuContent align="end">{aiEntryEnabled && <><DropdownMenuItem onClick={e => { e.stopPropagation(); void invoke("open_ai_reply_window", { text: item.content, source: "clipboard", noteId: null, action: "clipboard_incoming", noteSnapshot: null }).catch(error => toast.error(String(error))) }}>回复对方</DropdownMenuItem><DropdownMenuItem onClick={e => { e.stopPropagation(); void invoke("open_ai_reply_window", { text: item.content, source: "clipboard", noteId: null, action: "clipboard_polish", noteSnapshot: null }).catch(error => toast.error(String(error))) }}>润色草稿</DropdownMenuItem><DropdownMenuItem onClick={e => { e.stopPropagation(); void invoke("open_ai_reply_window", { text: item.content, source: "clipboard", noteId: null, action: "clipboard_actions", noteSnapshot: null }).catch(error => toast.error(String(error))) }}>一键研判</DropdownMenuItem></>}{aiClipboardVisible && aiClipboardEnabled && (["table", "extract", "redact"] as ClipboardAiAction[]).map(action => <DropdownMenuItem key={action} onClick={e => { e.stopPropagation(); setAiSelection({ action, source: item.content }) }}>{clipboardAiLabels[action]}</DropdownMenuItem>)}</DropdownMenuContent></DropdownMenu>}
                    <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 transition-opacity">
                    {item.type !== "image" && <Button variant="ghost" size="sm" className="h-6 text-[10px]" disabled={creatingId === item.id} onClick={e=>{e.stopPropagation();if (createdIds.has(item.id)) { void findOpenTaskForClipboard({ ...item, timestamp: item.timestamp.getTime() }).then(task => task ? emit("view-todo-task", task.id) : refresh()).catch(error => toast.error(String(error))) } else void createFromItem(item)}}>{creatingId === item.id ? "创建中" : createdIds.has(item.id) ? "查看待办" : "创建待办"}</Button>}
                    <Button variant="ghost" size="icon" className="h-6 w-6" onClick={e=>{e.stopPropagation();handleTogglePin(item.id)}}><Pin className={`h-3 w-3 ${item.pinned?"fill-primary text-primary":""}`}/></Button>
                    <Button variant="ghost" size="icon" className="h-6 w-6" onClick={e=>{e.stopPropagation();handleCopy(item)}}><Copy className="h-3 w-3"/></Button>
                    <DropdownMenu><DropdownMenuTrigger asChild onClick={e=>e.stopPropagation()}><Button variant="ghost" size="icon" className="h-6 w-6"><MoreHorizontal className="h-3 w-3"/></Button></DropdownMenuTrigger><DropdownMenuContent align="end">{item.type !== "image" && <DropdownMenuItem onClick={()=>setFormDialog({open:true,smartForm:processSmartForm(item),itemId:item.id})}>编辑后创建待办</DropdownMenuItem>}{item.type !== "image" && createdIds.has(item.id) && <DropdownMenuItem onClick={()=>void createFromItem(item, undefined, true)}>另建一项</DropdownMenuItem>}<DropdownMenuItem onClick={()=>handleDelete(item.id)}><Trash2 className="mr-2 h-3.5 w-3.5 text-destructive"/>删除</DropdownMenuItem></DropdownMenuContent></DropdownMenu>
                    </div>
                  </div>
                </div>
                {item.type==="image" ? <div className="rounded-lg overflow-hidden border border-border/50 cursor-pointer hover:opacity-80" onClick={e=>{e.stopPropagation();setPreviewImage(item.content)}} onContextMenu={e=>e.preventDefault()}><img src={item.content} alt="" className="w-full h-28 object-cover" loading="lazy" onContextMenu={e=>e.preventDefault()}/></div>
                : item.type==="file" ? <div className="flex items-center gap-2.5 text-sm"><FileIcon className="h-5 w-5 text-muted-foreground shrink-0"/><div className="min-w-0"><p className="truncate text-foreground/80">{item.fileName}</p><div className="flex gap-1.5 mt-0.5">{item.fileSize ? <span className="text-[10px] text-muted-foreground">{formatFileSize(item.fileSize)}</span> : null}{item.filePath ? <span className="text-[10px] text-muted-foreground/50 truncate">{item.filePath}</span> : null}</div></div></div>
                : <p className="text-sm leading-relaxed line-clamp-2 text-foreground/80">{item.content.slice(0,150)}</p>}
                <div className="mt-1.5 flex items-center gap-1 text-[10px] text-muted-foreground"><Clock className="h-3 w-3"/> {formatTimeAgo(item.timestamp)}</div>
                {suggestClipboardTask({ ...item, timestamp: item.timestamp.getTime() }).suggested && <div className="mt-1 text-[10px] text-primary" onClick={e=>e.stopPropagation()}>建议：{suggestClipboardTask({ ...item, timestamp: item.timestamp.getTime() }).title} · {suggestClipboardTask({ ...item, timestamp: item.timestamp.getTime() }).dateOnly ? suggestClipboardTask({ ...item, timestamp: item.timestamp.getTime() }).deadline?.toLocaleDateString("zh-CN") : suggestClipboardTask({ ...item, timestamp: item.timestamp.getTime() }).deadline?.toLocaleString("zh-CN")} <button className="underline ml-1" onClick={()=>setFormDialog({open:true,smartForm:processSmartForm(item),itemId:item.id})}>编辑后创建</button></div>}
              </div>
              </div>
              </div>
            </div>
          ))}
        {filteredItems.length===0 && <div className="flex flex-col items-center justify-center py-12 text-muted-foreground"><Copy className="mb-3 h-10 w-10 opacity-30"/><p className="text-sm">暂无剪切板记录</p></div>}
      </div>
      <div className="flex justify-between items-center pt-2 border-t border-border/30 text-[10px] text-muted-foreground/50 shrink-0">
        <span>共 {items.length} 条 · {filteredItems.length} 条可见</span>
        {items.length > 0 && <span>{items.filter(i => i.type === "image").length} 图 · {items.filter(i => i.pinned).length} 置顶</span>}
      </div>
      {previewImage && <div className="fixed inset-0 z-[9999] bg-black/90 flex items-center justify-center overflow-hidden"
        onClick={() => { setPreviewImage(null); setImgZoom(1); setImgPan({ x: 0, y: 0 }) }}
        onContextMenu={e => e.preventDefault()}>
        <Button variant="ghost" size="icon" className="absolute top-4 right-4 z-10 bg-white/10 hover:bg-white/20 text-white rounded-full h-10 w-10" onClick={() => { setPreviewImage(null); setImgZoom(1); setImgPan({ x: 0, y: 0 }) }}><X className="h-5 w-5"/></Button>
        <span className="absolute bottom-4 left-1/2 -translate-x-1/2 text-white/50 text-xs z-10">{Math.round(imgZoom * 100)}%</span>
        <img src={previewImage} alt="" className="select-none"
          style={{ transform: `scale(${imgZoom}) translate(${imgPan.x / imgZoom}px, ${imgPan.y / imgZoom}px)`, maxWidth: '95vw', maxHeight: '95vh', objectFit: 'contain', cursor: imgDragging ? 'grabbing' : 'grab' }}
          onContextMenu={e => e.preventDefault()}
          onClick={e => e.stopPropagation()}
          onDoubleClick={() => { setImgZoom(1); setImgPan({ x: 0, y: 0 }) }}
          onWheel={e => { e.preventDefault(); e.stopPropagation(); setImgZoom(z => Math.min(5, Math.max(0.5, z - e.deltaY * 0.001))) }}
          onMouseDown={e => { e.preventDefault(); setImgDragging(true); setDragStart({ x: e.clientX - imgPan.x, y: e.clientY - imgPan.y }) }}
          onMouseMove={e => { if (imgDragging) { setImgPan({ x: e.clientX - dragStart.x, y: e.clientY - dragStart.y }) } }}
          onMouseUp={() => setImgDragging(false)}
          onMouseLeave={() => setImgDragging(false)}
        /></div>}
      <Dialog open={!!previewImage} onOpenChange={()=>setPreviewImage(null)}><DialogContent className="max-w-4xl max-h-[90vh] p-0 overflow-hidden bg-black/80"><Button variant="ghost" size="icon" className="absolute top-2 right-2 z-10 bg-black/50 hover:bg-black/70 text-white" onClick={()=>setPreviewImage(null)}><X className="h-4 w-4"/></Button>{previewImage&&<img src={previewImage} alt="" className="w-full h-auto max-h-[85vh] object-contain"/>}</DialogContent></Dialog>
      {contextMenu && (
        <div className="fixed inset-0 z-[9998]" onClick={() => setContextMenu(null)} onContextMenu={e => { e.preventDefault(); setContextMenu(null) }}>
          <div className="absolute bg-card border border-border rounded-lg shadow-lg py-1 min-w-[100px]" style={{ left: Math.min(contextMenu.x, window.innerWidth - 110), top: Math.min(contextMenu.y, window.innerHeight - 160) }}>
            <button className="w-full text-left px-3 py-1.5 text-xs hover:bg-secondary/50" onClick={() => { handleCopy(contextMenu.item); setContextMenu(null) }}>复制</button>
            <button className="w-full text-left px-3 py-1.5 text-xs hover:bg-secondary/50" onClick={() => { handleTogglePin(contextMenu.item.id); setContextMenu(null) }}>{contextMenu.item.pinned ? "取消置顶" : "置顶"}</button>
            {contextMenu.item.type !== "image" && <button className="w-full text-left px-3 py-1.5 text-xs hover:bg-secondary/50" onClick={() => { void createFromItem(contextMenu.item); setContextMenu(null) }}>创建待办</button>}
            {contextMenu.item.type !== "image" && <button className="w-full text-left px-3 py-1.5 text-xs hover:bg-secondary/50" onClick={() => { setEditItem(contextMenu.item); setEditText(contextMenu.item.content); setContextMenu(null) }}>编辑文本</button>}
            {contextMenu.item.type === "image" && <button className="w-full text-left px-3 py-1.5 text-xs hover:bg-secondary/50" onClick={() => { setPreviewImage(contextMenu.item.content); setContextMenu(null) }}>预览大图</button>}
            <button className="w-full text-left px-3 py-1.5 text-xs hover:bg-secondary/50 text-destructive" onClick={() => { handleDelete(contextMenu.item.id); setContextMenu(null) }}>删除</button>
          </div>
        </div>
      )}
      {formDialog.open && formDialog.smartForm && <SmartFormDialog open={formDialog.open} onClose={()=>setFormDialog({open:false,smartForm:null as unknown as SmartFormData,itemId:""})} smartForm={formDialog.smartForm} onConfirm={handleSmartFormConfirm}/>}
      <ClipboardAiDialog action={aiSelection?.action ?? null} source={aiSelection?.source ?? ""} onClose={() => setAiSelection(null)} />
      <Dialog open={!!editItem} onOpenChange={() => setEditItem(null)}>
        <DialogContent className="max-w-sm"><DialogHeader><DialogTitle className="text-sm">编辑文本</DialogTitle></DialogHeader>
          <textarea value={editText} onChange={e => setEditText(e.target.value)} className="w-full bg-secondary/30 rounded-lg p-2 text-sm resize-none h-32 border border-border/50 focus:outline-none focus:ring-1 focus:ring-primary/50" />
          <div className="flex justify-end gap-2 pt-2">
            <Button variant="outline" size="sm" onClick={() => setEditItem(null)}>取消</Button>
            <Button size="sm" onClick={() => { if (editItem) { const updated = { ...editItem, content: editText }; setItems(prev => prev.map(i => i.id === editItem.id ? updated : i)); persist(updated); setEditItem(null); } }}>保存并复制</Button>
          </div>
        </DialogContent>
      </Dialog>
      <AlertDialog open={!!deleteRequest} onOpenChange={open => { if (!open && !deleting) setDeleteRequest(null) }}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{deleteRequest?.all ? "清空全部剪切板历史？" : "删除所选剪切板记录？"}</AlertDialogTitle>
            <AlertDialogDescription>将永久删除 {deleteRequest?.ids.length ?? 0} 条记录{deleteRequest?.all ? "，包括置顶和当前筛选外的记录" : ""}，此操作不可撤销。</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={deleting}>取消</AlertDialogCancel>
            <AlertDialogAction disabled={deleting} onClick={event => { event.preventDefault(); void confirmDelete() }} className="bg-destructive text-white hover:bg-destructive/90">确认删除</AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  )
}
