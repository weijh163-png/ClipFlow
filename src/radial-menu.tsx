import { useEffect, useRef, useState, useCallback } from "react"
import { listen } from "@tauri-apps/api/event"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { invoke } from "@tauri-apps/api/core"

// ─── 类型 ──────────────────────────────────────────────

interface ClipItem {
  id: string; content: string; type: string; timestamp: number; pinned: boolean
  fileName?: string; fileSize?: number
}
interface SnippetItem {
  id: string; title: string; content: string; category?: string; createdAt: number
}

type TabKey = "clipboard" | "snippets"
const MAX = 200

// ─── 工具 ──────────────────────────────────────────────

function fmtTime(ts: number): string {
  const m = Math.floor((Date.now() - ts) / 60000)
  if (m < 1) return "刚刚"; if (m < 60) return `${m}分`; const h = Math.floor(m / 60)
  if (h < 24) return `${h}时`; return new Date(ts).toLocaleDateString("zh-CN")
}

// ─── 组件 ──────────────────────────────────────────────

export default function RadialMenu() {
  const [tab, setTab] = useState<TabKey>("clipboard")
  const [idx, setIdx] = useState(0)
  const [clips, setClips] = useState<ClipItem[]>([])
  const [snips, setSnips] = useState<SnippetItem[]>([])
  const [q, setQ] = useState("")
  const searchRef = useRef<HTMLInputElement>(null)
  const isDown = useRef(false)
  const idxRef = useRef(0)
  const tabRef = useRef<TabKey>("clipboard")
  idxRef.current = idx
  tabRef.current = tab

  // ─── 数据加载（invoke Rust 命令，绕过独立窗口 SQL 插件） ───

  const reload = useCallback(async () => {
    try {
      const rows: any[] = await invoke("get_clipboard_records", { limit: MAX })
      const items: ClipItem[] = (rows || []).map((r: any) => ({
        id: String(r.id), content: String(r.content || ""), type: String(r.type || "text"),
        timestamp: Number(r.timestamp || r.created_at || Date.now()), pinned: !!r.pinned,
        fileName: r.file_name || r.fileName, fileSize: r.file_size || r.fileSize,
      }))
      setClips(items)
    } catch (e) { console.error("[RadialMenu] clips failed:", e) }
    try {
      const rows: any[] = await invoke("get_all_snippets")
      setSnips((rows || []).map((r: any) => ({
        id: String(r.id), title: String(r.title || ""), content: String(r.content || ""),
        category: r.category, createdAt: Number(r.created_at || Date.now()),
      })))
    } catch (e) { console.error("[RadialMenu] snips failed:", e) }
  }, [])

  useEffect(() => {
    reload()
    const iv = setInterval(reload, 3000)
    return () => clearInterval(iv)
  }, [reload])

  // ─── 事件监听（只用于交互，不控制 visible） ──────

  useEffect(() => {
    const u1 = listen("radial-menu-down", () => {
      isDown.current = true; reload()
      setTimeout(() => searchRef.current?.focus(), 50)
    })
    const u2 = listen<{ x: number; y: number }>("radial-menu-move", e => {
      if (!isDown.current) return
      const el = document.elementFromPoint(e.payload.x, e.payload.y)
      if (!el) return
      const cell = (el as HTMLElement).closest("[data-i]")
      if (cell) setIdx(Number(cell.getAttribute("data-i")))
    })
    const u3 = listen("radial-menu-up", async () => {
      if (!isDown.current) return
      isDown.current = false
      const items = tabRef.current === "clipboard" ? filteredClips : filteredSnips
      const item = items[idxRef.current]
      if (item) {
        const text = tabRef.current === "clipboard" ? (item as ClipItem).content : (item as SnippetItem).content
        try { await invoke("paste_snippet", { content: text }) } catch {}
      }
      getCurrentWindow().hide()
    })
    const ctx = (e: Event) => e.preventDefault()
    document.addEventListener("contextmenu", ctx, true)
    const blur = () => { if (isDown.current) { getCurrentWindow().hide(); isDown.current = false } }
    window.addEventListener("blur", blur)
    return () => {
      u1.then(f => f()); u2.then(f => f()); u3.then(f => f())
      document.removeEventListener("contextmenu", ctx, true)
      window.removeEventListener("blur", blur)
    }
  }, [clips, snips, idx, tab, q])

  // ─── 键盘导航 ──────────────────────────────────────

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      const items = tab === "clipboard" ? filteredClips : filteredSnips
      if (e.key === "ArrowDown") { e.preventDefault(); setIdx(i => Math.min(i + 1, items.length - 1)) }
      else if (e.key === "ArrowUp") { e.preventDefault(); setIdx(i => Math.max(i - 1, 0)) }
      else if (e.key === "Enter" && items[idx]) {
        const text = tab === "clipboard" ? (items[idx] as ClipItem).content : (items[idx] as SnippetItem).content
        invoke("paste_snippet", { content: text }).then(() => getCurrentWindow().hide()).catch(() => {})
      }
      else if (e.key === "Escape") getCurrentWindow().hide()
    }
    window.addEventListener("keydown", h)
    return () => window.removeEventListener("keydown", h)
  }, [clips, snips, idx, tab, q])

  // ─── 搜索 ──────────────────────────────────────

  const filteredClips = q ? clips.filter(c => (c.content || "").toLowerCase().includes(q.toLowerCase())) : clips
  const filteredSnips = q ? snips.filter(s =>
    (s.title || "").toLowerCase().includes(q.toLowerCase()) ||
    (s.content || "").toLowerCase().includes(q.toLowerCase())
  ) : snips
  const items = tab === "clipboard" ? filteredClips : filteredSnips

  // ─── 渲染（始终可见，无 hidden） ──────

  return (
    <div style={{ width: "100%", height: "100%", display: "flex", flexDirection: "column",
      background: "rgba(12,12,15,0.97)", backdropFilter: "blur(24px)",
      borderRadius: 12, border: "1px solid rgba(255,255,255,0.08)", overflow: "hidden",
      fontFamily: "-apple-system,BlinkMacSystemFont,'Segoe UI',system-ui,sans-serif", color: "#e0e0e0" }}>
      {/* 标签 */}
      <div style={{ display: "flex", gap: 4, padding: "8px 8px 0" }}>
        {(["clipboard", "snippets"] as TabKey[]).map(t => (
          <button key={t} onClick={() => { setTab(t); setIdx(0) }}
            style={{ flex: 1, padding: "7px 8px", background: tab === t ? "rgba(99,102,241,0.18)" : "rgba(255,255,255,0.04)",
              border: "none", borderRadius: 8, color: tab === t ? "#818cf8" : "#888", fontSize: 11, cursor: "pointer" }}>
            {t === "clipboard" ? `📋 剪贴板 (${filteredClips.length})` : `📝 短语 (${filteredSnips.length})`}
          </button>
        ))}
      </div>
      {/* 搜索 */}
      <div style={{ padding: "6px 8px" }}>
        <input ref={searchRef} type="text" placeholder="搜索..." value={q}
          onChange={e => { setQ(e.target.value); setIdx(0) }}
          style={{ width: "100%", padding: "7px 10px", background: "rgba(255,255,255,0.05)",
            border: "1px solid rgba(255,255,255,0.08)", borderRadius: 8, color: "#eee", fontSize: 12, outline: "none" }} />
      </div>
      {/* 列表 */}
      <div style={{ flex: 1, overflowY: "auto", padding: "4px" }}>
        {items.length === 0 ? (
          <div style={{ padding: "32px 16px", textAlign: "center", color: "#555", fontSize: 12 }}>
            {q ? "无匹配结果" : tab === "clipboard" ? "剪贴板为空" : "暂无短语"}
          </div>
        ) : items.slice(0, MAX).map((item, i) => (
          <div key={item.id} data-i={i}
            style={{ padding: "7px 10px", margin: "2px 4px", borderRadius: 8, cursor: "pointer",
              transition: "all 0.12s", border: "1px solid transparent",
              background: idx === i ? "rgba(99,102,241,0.14)" : "transparent",
              borderColor: idx === i ? "rgba(99,102,241,0.25)" : "transparent" }}
            onClick={async () => {
              const text = tab === "clipboard" ? (item as ClipItem).content : (item as SnippetItem).content
              try { await invoke("paste_snippet", { content: text }) } catch {}
              getCurrentWindow().hide()
            }}
            onMouseEnter={() => setIdx(i)}>
            {tab === "clipboard" ? (
              <>
                {(item as ClipItem).type === "image" ? (
                  <div style={{ fontSize: 12, color: "#ddd", lineHeight: 1.4 }}>[图片]</div>
                ) : (item as ClipItem).type === "file" ? (
                  <div style={{ fontSize: 12, color: "#ddd", lineHeight: 1.4 }}>📄 {(item as ClipItem).fileName || "文件"}</div>
                ) : (
                  <div style={{ fontSize: 12, color: "#ddd", lineHeight: 1.4, whiteSpace: "pre-wrap", wordBreak: "break-all", maxHeight: 48, overflow: "hidden" }}>
                    {(item.content || "").length > 300 ? (item.content || "").slice(0, 300) + "…" : (item.content || "")}
                  </div>
                )}
                <span style={{ fontSize: 10, color: "#555", marginTop: 2, display: "block" }}>{fmtTime((item as ClipItem).timestamp)}</span>
              </>
            ) : (
              <>
                <div style={{ fontSize: 12, color: "#ddd", lineHeight: 1.4 }}>{(item as SnippetItem).title || (item.content || "").slice(0, 50)}</div>
                <span style={{ fontSize: 10, color: "#555", marginTop: 2, display: "block" }}>{(item as SnippetItem).category || "未分类"}</span>
              </>
            )}
          </div>
        ))}
      </div>
      {/* 底部 */}
      <div style={{ padding: "6px 12px", borderTop: "1px solid rgba(255,255,255,0.06)", display: "flex", justifyContent: "center", gap: 16, fontSize: 10, color: "#444" }}>
        <span>↑↓ 导航</span><span>Enter 粘贴</span><span>Esc 关闭</span>
      </div>
    </div>
  )
}
