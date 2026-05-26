import { useState, useEffect, useCallback, useMemo } from "react"
import { invoke } from "@tauri-apps/api/core"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { listen } from "@tauri-apps/api/event"
import { loadClipboard, saveClipboardItem } from "@/lib/db"

interface ClipItem {
  id: string; content: string; type: string; timestamp: number; pinned: boolean
  fileName?: string; fileSize?: number; smartForm?: string
}

function formatTime(date: Date): string {
  const m = Math.floor((Date.now() - date.getTime()) / 60000)
  if (m < 1) return "刚刚"; if (m < 60) return `${m}分`; const h = Math.floor(m / 60)
  if (h < 24) return `${h}时`; return date.toLocaleDateString("zh-CN")
}

export default function ClipboardPopup() {
  const [items, setItems] = useState<ClipItem[]>([])
  const [hoverIdx, setHoverIdx] = useState(0)

  const persist = useCallback((item: ClipItem) => {
    saveClipboardItem({ id: item.id, content: item.content, type: item.type, timestamp: item.timestamp, pinned: item.pinned, filePath: (item as any).filePath, fileName: (item as any).fileName, fileSize: (item as any).fileSize, smartForm: (item as any).smartForm }).catch(() => {})
  }, [])

  useEffect(() => { loadClipboard().then(rows => { if (rows.length > 0) setItems(rows.slice(0, 20)) }) }, [])

  const addItem = useCallback((content: string, type: string) => {
    if (!content.trim()) return
    const id = Date.now().toString() + Math.random().toString(36).slice(2, 7)
    const item: ClipItem = { id, content, type, timestamp: Date.now(), pinned: false }
    setItems(prev => [item, ...prev].slice(0, 50))
    persist(item)
  }, [persist])

  useEffect(() => {
    const unlisten = listen<{ type: string; content: string }>("clipboard-change", e => addItem(e.payload.content, e.payload.type))
    return () => { unlisten.then(f => f()) }
  }, [addItem])

  const handleClick = async (item: ClipItem) => {
    if (item.type === "image") {
      const r = await fetch(item.content); const blob = await r.blob()
      await navigator.clipboard.write([new ClipboardItem({ [blob.type]: blob })])
      try { await invoke("paste_snippet", { content: "" }) } catch (_) {}
    } else {
      try { await invoke("paste_snippet", { content: item.content }) } catch (_) {}
    }
    getCurrentWindow().hide()
  }

  // 鼠标离开浮窗 → 自动隐藏
  const hidePopup = useCallback(() => { getCurrentWindow().hide() }, [])

  // 失焦即隐（点击其他应用）
  useEffect(() => {
    const unlisten = getCurrentWindow().onFocusChanged(({ payload: focused }) => {
      if (!focused) setTimeout(() => getCurrentWindow().hide(), 100)
    })
    return () => { unlisten.then((f: () => void) => f()) }
  }, [])

  // 键盘导航
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.key === "ArrowDown") { e.preventDefault(); setHoverIdx(i => Math.min(i + 1, items.length - 1)) }
      else if (e.key === "ArrowUp") { e.preventDefault(); setHoverIdx(i => Math.max(i - 1, 0)) }
      else if (e.key === "Enter" && items[hoverIdx]) { handleClick(items[hoverIdx]) }
      else if (e.key === "Escape") { getCurrentWindow().hide() }
    }
    window.addEventListener("keydown", h)
    return () => window.removeEventListener("keydown", h)
  }, [items, hoverIdx])

  const visibleItems = useMemo(() => items.filter(i => i.type === "text" || i.type === "image" || i.type === "file").slice(0, 20), [items])

  return (
    <div className="h-full flex flex-col bg-card/95 backdrop-blur-md border border-border/30 rounded-xl shadow-2xl overflow-hidden"
      onMouseLeave={hidePopup}>
      <div data-tauri-drag-region className="flex items-center justify-between px-3 py-1.5 border-b border-border/20 shrink-0 cursor-move">
        <span className="text-[10px] text-muted-foreground/60 tracking-wider">剪切板 · {items.length}条</span>
        <button onClick={() => getCurrentWindow().hide()} className="text-muted-foreground/30 hover:text-muted-foreground text-xs px-1">✕</button>
      </div>
      <div className="flex-1 overflow-y-auto min-h-0">
        {visibleItems.map((item, i) => (
          <div key={item.id}
            onClick={() => handleClick(item)}
            onMouseEnter={() => setHoverIdx(i)}
            className={`px-3 py-2 cursor-pointer border-b border-border/10 transition-colors text-xs leading-relaxed
              ${i === hoverIdx ? "bg-primary/10" : "hover:bg-secondary/30"}`}>
            <div className="flex items-center gap-1.5 mb-0.5">
              <span className="text-[9px] text-muted-foreground/40 shrink-0">
                {item.type === "image" ? "🖼" : item.type === "file" ? "📄" : "📝"}
              </span>
              <span className="text-[10px] text-muted-foreground/50 truncate flex-1">
                {item.type === "image" ? "图片" : item.type === "file" ? item.fileName : item.content.slice(0, 80).replace(/\n/g, " ")}
              </span>
              <span className="text-[9px] text-muted-foreground/30 shrink-0">{formatTime(new Date(item.timestamp))}</span>
            </div>
          </div>
        ))}
        {visibleItems.length === 0 && <div className="p-8 text-center text-[10px] text-muted-foreground/30">暂无记录</div>}
      </div>
    </div>
  )
}
