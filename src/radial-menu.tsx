import { useEffect, useRef, useState, useCallback } from "react"
import { listen } from "@tauri-apps/api/event"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { invoke } from "@tauri-apps/api/core"

// ─── 类型 ──────────────────────────────────────────────

interface ClipItem {
  id: string; content: string; type: string; timestamp: number; pinned: boolean
  fileName?: string; fileSize?: number; smartForm?: string
}
interface SnippetItem {
  id: string; title: string; content: string; category?: string; createdAt: number
}

type TabKey = "clipboard" | "snippets"

const MAX_ITEMS = 500

// ─── 工具 ──────────────────────────────────────────────

function formatTime(date: Date): string {
  const m = Math.floor((Date.now() - date.getTime()) / 60000)
  if (m < 1) return "刚刚"; if (m < 60) return `${m}分`; const h = Math.floor(m / 60)
  if (h < 24) return `${h}时`; return date.toLocaleDateString("zh-CN")
}

// ─── 组件 ──────────────────────────────────────────────

export default function RadialMenu() {
  const [activeTab, setActiveTab] = useState<TabKey>("clipboard")
  const [selectedIdx, setSelectedIdx] = useState(0)
  const [clipboardItems, setClipboardItems] = useState<ClipItem[]>([])
  const [snippets, setSnippets] = useState<SnippetItem[]>([])
  const [searchQuery, setSearchQuery] = useState("")
  const searchRef = useRef<HTMLInputElement>(null)
  const listRef = useRef<HTMLDivElement>(null)
  const isRightDownRef = useRef(false)
  const activeTabRef = useRef(activeTab)
  activeTabRef.current = activeTab

  // ─── 数据加载（invoke Rust 命令，多窗口安全） ──────

  const refreshClipboard = useCallback(async () => {
    try {
      const rows: any[] = await invoke("get_clipboard_records", { limit: 200 })
      setClipboardItems((rows || []).map((r: any) => ({
        id: String(r.id), content: String(r.content || ""), type: String(r.type || "text"),
        timestamp: Number(r.timestamp || r.created_at || Date.now()), pinned: !!r.pinned,
        fileName: r.file_name || r.fileName, fileSize: r.file_size || r.fileSize,
      })))
    } catch (e) { console.error("[RadialMenu] clipboard load failed:", e) }
  }, [])

  const refreshSnippets = useCallback(async () => {
    try {
      const rows: any[] = await invoke("get_all_snippets")
      setSnippets((rows || []).map((r: any) => ({
        id: String(r.id), title: String(r.title || ""), content: String(r.content || ""),
        category: r.category, createdAt: Number(r.created_at || Date.now()),
      })))
    } catch (e) { console.error("[RadialMenu] snippets load failed:", e) }
  }, [])

  // mount 时加载数据
  useEffect(() => {
    console.log("[RadialMenu] mounted")
    refreshClipboard()
    refreshSnippets()
    const interval = setInterval(() => { refreshClipboard(); refreshSnippets() }, 5000)
    return () => clearInterval(interval)
  }, [refreshClipboard, refreshSnippets])

  // ─── 事件监听（坐标更新 + 粘贴确认） ──────────

  useEffect(() => {
    const unDown = listen("radial-menu-down", () => {
      isRightDownRef.current = true
      refreshClipboard()
      refreshSnippets()
      setTimeout(() => searchRef.current?.focus(), 50)
    })

    const unMove = listen<{ x: number; y: number }>("radial-menu-move", (e) => {
      if (!isRightDownRef.current) return
      const el = document.elementFromPoint(e.payload.x, e.payload.y)
      if (!el) return
      const itemEl = (el as HTMLElement).closest("[data-idx]")
      if (itemEl) setSelectedIdx(Number(itemEl.getAttribute("data-idx")))
    })

    const unUp = listen("radial-menu-up", async () => {
      if (!isRightDownRef.current) return
      isRightDownRef.current = false
      const item = currentItems[selectedIdxRef.current]
      if (item) {
        const text = activeTabRef.current === "clipboard" ? (item as ClipItem).content : (item as SnippetItem).content
        try { await invoke("paste_snippet", { content: text }) } catch {}
      }
      getCurrentWindow().hide()
    })

    const ctxHandler = (e: Event) => e.preventDefault()
    document.addEventListener("contextmenu", ctxHandler, true)

    const blurHandler = () => {
      if (isRightDownRef.current) { getCurrentWindow().hide(); isRightDownRef.current = false }
    }
    window.addEventListener("blur", blurHandler)

    return () => {
      unDown.then(f => f()); unMove.then(f => f()); unUp.then(f => f())
      document.removeEventListener("contextmenu", ctxHandler, true)
      window.removeEventListener("blur", blurHandler)
    }
  }, [clipboardItems, snippets, selectedIdx])

  // ─── 搜索 + 过滤 ──────────────────────────────

  const filteredClips = searchQuery
    ? clipboardItems.filter(i => (i.content || "").toLowerCase().includes(searchQuery.toLowerCase()))
    : clipboardItems
  const filteredSnippets = searchQuery
    ? snippets.filter(i => (i.title || "").toLowerCase().includes(searchQuery.toLowerCase()) || (i.content || "").toLowerCase().includes(searchQuery.toLowerCase()))
    : snippets

  const currentItems = activeTab === "clipboard" ? filteredClips : filteredSnippets

  // 键盘导航
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.key === "ArrowDown") { e.preventDefault(); setSelectedIdx(i => Math.min(i + 1, currentItems.length - 1)) }
      else if (e.key === "ArrowUp") { e.preventDefault(); setSelectedIdx(i => Math.max(i - 1, 0)) }
      else if (e.key === "Enter") {
        const item = currentItems[selectedIdx]
        if (item) {
          const text = activeTab === "clipboard" ? (item as ClipItem).content : (item as SnippetItem).content
          invoke("paste_snippet", { content: text }).then(() => getCurrentWindow().hide()).catch(() => {})
        }
      }
      else if (e.key === "Escape") getCurrentWindow().hide()
    }
    window.addEventListener("keydown", h)
    return () => window.removeEventListener("keydown", h)
  }, [clipboardItems, snippets, selectedIdx, activeTab, searchQuery])

  // ─── 渲染（始终可见，无 hidden 类） ──────

  return (
    <div className="radial-menu-overlay">
      <div className="radial-menu-popup">
        {/* 标签导航 */}
        <div className="radial-menu-nav">
          {(["clipboard", "snippets"] as TabKey[]).map(tab => (
            <button key={tab} className={`radial-menu-nav-tab ${activeTab === tab ? "active" : ""}`}
              onClick={() => { setActiveTab(tab); setSelectedIdx(0) }}>
              {tab === "clipboard" ? `📋 剪贴板 (${filteredClips.length})` : `📝 短语 (${filteredSnippets.length})`}
            </button>
          ))}
        </div>

        {/* 搜索框 */}
        <div className="radial-menu-search">
          <input ref={searchRef} type="text" placeholder="搜索..." value={searchQuery}
            onChange={e => { setSearchQuery(e.target.value); setSelectedIdx(0) }}
            className="radial-menu-search-input" />
        </div>

        {/* 列表 */}
        <div className="radial-menu-list" ref={listRef}>
          {currentItems.length === 0 ? (
            <div className="radial-menu-empty">
              {searchQuery ? "无匹配结果" : activeTab === "clipboard" ? "剪贴板为空" : "暂无短语"}
            </div>
          ) : (
            currentItems.slice(0, MAX_ITEMS).map((item, i) => (
              <div key={item.id} data-idx={i}
                className={`radial-menu-item ${selectedIdx === i ? "selected" : ""}`}
                onClick={async () => {
                  const text = activeTab === "clipboard" ? (item as ClipItem).content : (item as SnippetItem).content
                  try { await invoke("paste_snippet", { content: text }) } catch {}
                  getCurrentWindow().hide()
                }}
                onMouseEnter={() => setSelectedIdx(i)}>
                {activeTab === "clipboard" ? (
                  <>
                    {(item as ClipItem).type === "image" ? (
                      <div className="radial-menu-item-text">[图片]</div>
                    ) : (item as ClipItem).type === "file" ? (
                      <div className="radial-menu-item-text">📄 {(item as ClipItem).fileName || "文件"}</div>
                    ) : (
                      <div className="radial-menu-item-text">
                        {(item.content || "").length > 300 ? (item.content || "").slice(0, 300) + "…" : (item.content || "")}
                      </div>
                    )}
                    <span className="radial-menu-item-time">{formatTime(new Date((item as ClipItem).timestamp))}</span>
                  </>
                ) : (
                  <>
                    <div className="radial-menu-item-text">{(item as SnippetItem).title || (item.content || "").slice(0, 50)}</div>
                    <span className="radial-menu-item-time">{(item as SnippetItem).category || "未分类"}</span>
                  </>
                )}
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  )
}
