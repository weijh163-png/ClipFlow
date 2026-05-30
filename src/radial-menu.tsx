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

const HOVER_DELAY = 500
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
  const [selectedItemId, setSelectedItemId] = useState<string | null>(null)
  const [clipboardItems, setClipboardItems] = useState<ClipItem[]>([])
  const [snippets, setSnippets] = useState<SnippetItem[]>([])
  const [searchQuery, setSearchQuery] = useState("")

  const isRightDownRef = useRef(false)
  const showTimestampRef = useRef(0)
  const selectedItemIdRef = useRef<string | null>(null)
  const searchRef = useRef<HTMLInputElement>(null)

  useEffect(() => { selectedItemIdRef.current = selectedItemId }, [selectedItemId])

  // ─── 数据加载（通过 invoke 读 Rust 后端） ──────────

  const refreshClipboard = useCallback(async () => {
    try {
      const rows: any[] = await invoke("get_clipboard_records", { limit: 200 })
      const items: ClipItem[] = (rows || []).map((r: any) => ({
        id: r.id, content: r.content || "", type: r.type || "text",
        timestamp: r.created_at || Date.now(), pinned: !!r.pinned,
        fileName: r.file_name, fileSize: r.file_size, smartForm: r.smart_form,
      }))
      console.log("[RadialMenu] clipboard count:", items.length)
      setClipboardItems(items)
    } catch (e) {
      console.error("[RadialMenu] clipboard load failed:", e)
    }
  }, [])

  const refreshSnippets = useCallback(async () => {
    try {
      const rows: any[] = await invoke("get_phrases", { groupId: null })
      const items: SnippetItem[] = (rows || []).map((r: any) => ({
        id: r.id, title: r.title || "", content: r.content || "",
        category: r.category, createdAt: r.created_at || Date.now(),
      }))
      console.log("[RadialMenu] snippets count:", items.length)
      setSnippets(items)
    } catch (e) {
      console.error("[RadialMenu] snippets load failed:", e)
    }
  }, [])

  // mount 时立即加载数据 + 设置轮询
  useEffect(() => {
    console.log("[RadialMenu] mounted, window:", getCurrentWindow().label)
    refreshClipboard()
    refreshSnippets()
    const interval = setInterval(() => {
      refreshClipboard()
      refreshSnippets()
    }, 5000)
    return () => clearInterval(interval)
  }, [refreshClipboard, refreshSnippets])

  // ─── 事件监听（只用于坐标更新和数据刷新，不控制 visible） ──────

  useEffect(() => {
    const unDown = listen<{ x: number; y: number; theme: string }>("radial-menu-down", (e) => {
      console.log("[RadialMenu] down event:", e.payload)
      isRightDownRef.current = true
      showTimestampRef.current = Date.now()
      refreshClipboard()
      refreshSnippets()
      setTimeout(() => { searchRef.current?.focus() }, 100)
    })

    const unMove = listen<{ x: number; y: number }>("radial-menu-move", (e) => {
      if (!isRightDownRef.current) return
      const el = document.elementFromPoint(e.payload.x, e.payload.y)
      if (!el) { selectedItemIdRef.current = null; setSelectedItemId(null); return }
      const itemEl = (el as HTMLElement).closest("[data-radial-item-id]")
      if (itemEl) {
        const id = itemEl.getAttribute("data-radial-item-id")
        selectedItemIdRef.current = id
        setSelectedItemId(id)
      } else {
        selectedItemIdRef.current = null
        setSelectedItemId(null)
      }
    })

    const unUp = listen("radial-menu-up", async () => {
      console.log("[RadialMenu] up event, selected:", selectedItemIdRef.current)
      if (isRightDownRef.current) {
        if (selectedItemIdRef.current) {
          const itemId = selectedItemIdRef.current
          const record = clipboardItems.find((r) => r.id === itemId)
          const snip = snippets.find((s) => s.id === itemId)
          const text = record?.content || snip?.content || ""
          if (text) {
            try { await invoke("paste_text", { text }) }
            catch (e) { console.error("[RadialMenu] paste failed:", e) }
          }
        }
        // 隐藏窗口
        getCurrentWindow().hide()
        isRightDownRef.current = false
        selectedItemIdRef.current = null
        setSelectedItemId(null)
        setSearchQuery("")
      }
    })

    const handleContextMenu = (e: Event) => e.preventDefault()
    document.addEventListener("contextmenu", handleContextMenu, true)

    const handleBlur = () => {
      if (isRightDownRef.current) {
        if (Date.now() - showTimestampRef.current < 1000) return
        getCurrentWindow().hide()
        isRightDownRef.current = false
      }
    }
    window.addEventListener("blur", handleBlur)

    return () => {
      unDown.then((f) => f())
      unMove.then((f) => f())
      unUp.then((f) => f())
      document.removeEventListener("contextmenu", handleContextMenu, true)
      window.removeEventListener("blur", handleBlur)
    }
  }, [clipboardItems, snippets, refreshClipboard, refreshSnippets])

  // ─── 搜索过滤 ──────────────────────────────────────

  const filteredItems = activeTab === "clipboard"
    ? (searchQuery
      ? clipboardItems.filter(i => (i.content || '').toLowerCase().includes(searchQuery.toLowerCase()))
      : clipboardItems)
    : (searchQuery
      ? snippets.filter(i =>
        (i.title || '').toLowerCase().includes(searchQuery.toLowerCase()) ||
        (i.content || '').toLowerCase().includes(searchQuery.toLowerCase()))
      : snippets)

  // ─── 渲染（始终可见，无 radial-menu-hidden） ──────

  return (
    <div className="radial-menu-overlay">
      <div className="radial-menu-popup">
        <div className="radial-menu-nav">
          {(["clipboard", "snippets"] as TabKey[]).map((tab) => (
            <button key={tab}
              className={`radial-menu-nav-tab ${activeTab === tab ? "active" : ""}`}
              onClick={() => setActiveTab(tab)}>
              {tab === "clipboard" ? `📋 剪贴板 (${clipboardItems.length})` : `📝 短语 (${snippets.length})`}
            </button>
          ))}
        </div>
        <div className="radial-menu-search">
          <input ref={searchRef} type="text" placeholder="搜索..." value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)} className="radial-menu-search-input" />
        </div>
        <div className="radial-menu-list" data-radial-list>
          {filteredItems.length === 0 ? (
            <div className="radial-menu-empty">{searchQuery ? "无匹配结果" : activeTab === "clipboard" ? "剪贴板为空" : "暂无短语"}</div>
          ) : (
            filteredItems.slice(0, MAX_ITEMS).map((item) => (
              <div key={item.id} className={`radial-menu-item ${selectedItemId === item.id ? "selected" : ""}`}
                data-radial-item-id={item.id}>
                {activeTab === "clipboard" ? (
                  <>
                    {(item as ClipItem).type === "image" ? (
                      <div className="radial-menu-item-text">[图片]</div>
                    ) : (item as ClipItem).type === "file" ? (
                      <div className="radial-menu-item-text">📄 {(item as ClipItem).fileName || "文件"}</div>
                    ) : (
                      <div className="radial-menu-item-text">
                        {(item.content || '').length > 300 ? (item.content || '').slice(0, 300) + "…" : (item.content || '')}
                      </div>
                    )}
                    <span className="radial-menu-item-time">{formatTime(new Date((item as ClipItem).timestamp))}</span>
                  </>
                ) : (
                  <>
                    <div className="radial-menu-item-text">{(item as SnippetItem).title || (item.content || '').slice(0, 50)}</div>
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
