import { memo, useEffect, useRef, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { open } from "@tauri-apps/plugin-dialog"
import { FileText, FolderOpen, X } from "lucide-react"
import { useQuickAccessItems, type QuickAccessItem, type QuickAccessKind } from "@/lib/quick-access"
import { QuickAccessRecentFiles, RecentFilesToggle, type RecentQuickAccessFile } from "./quick-access-recent-files"

function pathName(path: string): string {
  return path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path
}


export const QuickAccessPopover = memo(function QuickAccessPopover() {
  const [quickAccessOpen, setQuickAccessOpen] = useState(false)
  const [quickAccessItems, setQuickAccessItems] = useQuickAccessItems()
  const [quickAccessError, setQuickAccessError] = useState("")
  const [recentFolder, setRecentFolder] = useState<string | null>(null)
  const quickAccessRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (!quickAccessOpen) return
    const closeOutside = (event: PointerEvent) => { if (!quickAccessRef.current?.contains(event.target as Node)) setQuickAccessOpen(false) }
    const closeEscape = (event: KeyboardEvent) => { if (event.key === "Escape") setQuickAccessOpen(false) }
    document.addEventListener("pointerdown", closeOutside)
    document.addEventListener("keydown", closeEscape)
    return () => { document.removeEventListener("pointerdown", closeOutside); document.removeEventListener("keydown", closeEscape) }
  }, [quickAccessOpen])

  const addQuickAccess = (paths: string[], kind: QuickAccessKind) => {
    setQuickAccessError("")
    const additions = paths.filter(path => !quickAccessItems.some(item => item.path.toLowerCase() === path.toLowerCase()))
      .map(path => ({ id: crypto.randomUUID(), path, name: pathName(path), kind, addedAt: Date.now(), lastOpenedAt: 0 }))
    if (additions.length !== paths.length) setQuickAccessError("已添加过的项目已跳过。")
    if (additions.length) setQuickAccessItems(items => [...items, ...additions])
  }

  const addQuickAccessFiles = async () => {
    try {
      const selected = await open({ multiple: true, title: "添加常用文件" })
      const paths = Array.isArray(selected) ? selected : selected ? [selected] : []
      if (paths.length) addQuickAccess(paths, "file")
    } catch (error) { setQuickAccessError(`选择文件失败：${String(error)}`) }
  }

  const addQuickAccessFolder = async () => {
    try {
      const selected = await open({ directory: true, title: "添加常用文件夹" })
      if (typeof selected === "string") addQuickAccess([selected], "folder")
    } catch (error) { setQuickAccessError(`选择文件夹失败：${String(error)}`) }
  }

  const openQuickAccessItem = async (item: QuickAccessItem, file?: RecentQuickAccessFile) => {
    const target = file ?? item
    setQuickAccessError("")
    try {
      await invoke("open_quick_access_path", { path: target.path, kind: file ? "file" : item.kind })
      const openedAt = Date.now()
      setQuickAccessItems(items => items.map(entry => entry.id === item.id ? { ...entry, lastOpenedAt: openedAt } : entry))
      setQuickAccessOpen(false)
    } catch (error) { setQuickAccessError(`无法打开“${target.name}”：${String(error)}`) }
  }

  const orderedQuickAccessItems = quickAccessOpen
    ? [...quickAccessItems].sort((a, b) => b.lastOpenedAt - a.lastOpenedAt || b.addedAt - a.addedAt)
    : []

  return <div ref={quickAccessRef} className="relative">
    <button type="button" aria-label="打开常用文件入口" aria-haspopup="dialog" aria-expanded={quickAccessOpen} aria-controls="quick-access-popover"
      onClick={() => { setQuickAccessError(""); setRecentFolder(null); setQuickAccessOpen(open => !open) }}
      className={`h-7 w-7 rounded-full flex items-center justify-center transition-colors duration-150 ${quickAccessOpen ? "bg-accent/10 text-accent" : "text-foreground/35 hover:text-foreground/60"}`}
      title="常用文件和文件夹">
      <FolderOpen className="h-3.5 w-3.5" />
    </button>
    {quickAccessOpen && <div id="quick-access-popover" role="dialog" aria-label="常用入口"
      className="absolute right-0 top-full z-[80] mt-1.5 w-60 max-w-[calc(100vw-16px)] overflow-hidden rounded-xl border border-border/70 bg-popover text-popover-foreground shadow-lg">
      <div className="border-b border-border/50 px-3 py-2">
        <p className="text-xs font-medium">常用入口</p>
        <p className="mt-0.5 text-[10px] text-muted-foreground">只显示你添加的项目，按从此处打开时间排序</p>
      </div>
      {orderedQuickAccessItems.length ? <div data-quick-access-list className="max-h-64 overflow-y-auto p-1.5">
        {orderedQuickAccessItems.map(item => {
          const expanded = item.kind === "folder" && recentFolder === item.id
          const panelId = `main-recent-files-${item.id}`
          return <div key={item.id}>
            <div className="group flex items-center gap-1 rounded-lg px-1 hover:bg-secondary/60 focus-within:bg-secondary/60">
              <button type="button" onClick={() => void openQuickAccessItem(item)} title={item.path}
                className="flex min-w-0 flex-1 items-center gap-2 rounded-md px-1.5 py-2 text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring">
                {item.kind === "folder" ? <FolderOpen className="h-4 w-4 shrink-0 text-muted-foreground" /> : <FileText className="h-4 w-4 shrink-0 text-muted-foreground" />}
                <span className="min-w-0 flex-1 truncate text-xs">{item.name}</span>
                <span className="shrink-0 text-[9px] text-muted-foreground/70">{item.kind === "folder" ? "文件夹" : "文件"}</span>
              </button>
              {item.kind === "folder" && <RecentFilesToggle name={item.name} panelId={panelId} expanded={expanded}
                onToggle={() => setRecentFolder(expanded ? null : item.id)} />}
              <button type="button" aria-label={`从常用入口移除${item.name}`} title="从列表移除"
                onClick={() => setQuickAccessItems(items => items.filter(entry => entry.id !== item.id))}
                className="grid h-7 w-7 shrink-0 place-items-center rounded-md text-muted-foreground/40 opacity-60 transition-colors hover:bg-destructive/10 hover:text-destructive focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring group-hover:opacity-100">
                <X className="h-3 w-3" />
              </button>
            </div>
            {expanded && <QuickAccessRecentFiles key={item.path} panelId={panelId} path={item.path}
              onOpen={file => void openQuickAccessItem(item, file)} />}
          </div>
        })}
      </div> : <div className="px-3 py-5 text-center">
        <FolderOpen className="mx-auto mb-2 h-5 w-5 text-muted-foreground/50" />
        <p className="text-xs text-muted-foreground">还没有添加常用文件或文件夹</p>
      </div>}
      {quickAccessError && <p role="alert" className="mx-2 mb-2 rounded-md bg-destructive/10 px-2 py-1.5 text-[10px] text-destructive">{quickAccessError}</p>}
      <div className="flex gap-1.5 border-t border-border/50 p-2">
        <button type="button" onClick={() => void addQuickAccessFiles()} className="flex flex-1 items-center justify-center gap-1 rounded-md px-2 py-1.5 text-[10px] text-muted-foreground transition-colors hover:bg-secondary hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring">
          <FileText className="h-3 w-3" />添加文件
        </button>
        <button type="button" onClick={() => void addQuickAccessFolder()} className="flex flex-1 items-center justify-center gap-1 rounded-md px-2 py-1.5 text-[10px] text-muted-foreground transition-colors hover:bg-secondary hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring">
          <FolderOpen className="h-3 w-3" />添加文件夹
        </button>
      </div>
    </div>}
  </div>
})
