import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { listen } from "@tauri-apps/api/event"
import { getCurrentWindow } from "@tauri-apps/api/window"

interface RawClip {
  id: string
  content: string
  type: string
  timestamp: number
  pinned?: boolean
  file_path?: string | null
  file_name?: string | null
  file_size?: number | null
}

interface RawSnippet {
  id: string
  title: string
  content: string
  category?: string | null
  created_at: number
}

interface PopupItem {
  id: string
  source: "clip" | "snippet"
  type: string
  title: string
  content: string
  display: string
  timestamp: number
}

const FONT = '-apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif'
const THEME_NAMES = ["light", "metal", "fresh", "sunny", "sand", "bailu", "forest", "transparent"] as const
type ThemeName = (typeof THEME_NAMES)[number]

interface PopupPalette {
  panel: string
  border: string
  input: string
  text: string
  textStrong: string
  muted: string
  subtle: string
  active: string
  activeBorder: string
  badge: string
  badgeText: string
  shadow: string
}

const PALETTES: Record<ThemeName, PopupPalette> = {
  light: {
    panel: "rgba(248, 249, 251, 0.96)",
    border: "rgba(26, 31, 42, 0.10)",
    input: "rgba(255,255,255,0.72)",
    text: "rgba(31, 35, 45, 0.82)",
    textStrong: "rgba(20, 24, 32, 0.96)",
    muted: "rgba(72, 78, 92, 0.62)",
    subtle: "rgba(72, 78, 92, 0.46)",
    active: "rgba(31, 35, 45, 0.08)",
    activeBorder: "rgba(31, 35, 45, 0.18)",
    badge: "rgba(31, 35, 45, 0.08)",
    badgeText: "rgba(31, 35, 45, 0.62)",
    shadow: "0 18px 52px rgba(22, 27, 38, 0.18)",
  },
  metal: {
    panel: "rgba(246, 248, 251, 0.96)",
    border: "rgba(62, 70, 82, 0.12)",
    input: "rgba(255,255,255,0.70)",
    text: "rgba(42, 48, 58, 0.82)",
    textStrong: "rgba(30, 36, 46, 0.96)",
    muted: "rgba(77, 86, 100, 0.62)",
    subtle: "rgba(77, 86, 100, 0.44)",
    active: "rgba(80, 96, 116, 0.10)",
    activeBorder: "rgba(80, 96, 116, 0.20)",
    badge: "rgba(80, 96, 116, 0.10)",
    badgeText: "rgba(42, 48, 58, 0.66)",
    shadow: "0 18px 54px rgba(38, 46, 58, 0.20)",
  },
  fresh: {
    panel: "rgba(241, 250, 252, 0.96)",
    border: "rgba(37, 115, 134, 0.14)",
    input: "rgba(255,255,255,0.68)",
    text: "rgba(26, 57, 70, 0.82)",
    textStrong: "rgba(20, 45, 56, 0.96)",
    muted: "rgba(45, 89, 105, 0.62)",
    subtle: "rgba(45, 89, 105, 0.46)",
    active: "rgba(50, 145, 170, 0.13)",
    activeBorder: "rgba(50, 145, 170, 0.26)",
    badge: "rgba(50, 145, 170, 0.12)",
    badgeText: "rgba(26, 84, 104, 0.72)",
    shadow: "0 18px 52px rgba(24, 88, 108, 0.20)",
  },
  sunny: {
    panel: "rgba(255, 250, 235, 0.96)",
    border: "rgba(151, 103, 28, 0.16)",
    input: "rgba(255,255,255,0.66)",
    text: "rgba(82, 58, 22, 0.82)",
    textStrong: "rgba(68, 45, 14, 0.96)",
    muted: "rgba(116, 81, 27, 0.62)",
    subtle: "rgba(116, 81, 27, 0.46)",
    active: "rgba(218, 158, 48, 0.15)",
    activeBorder: "rgba(218, 158, 48, 0.28)",
    badge: "rgba(218, 158, 48, 0.13)",
    badgeText: "rgba(108, 74, 18, 0.70)",
    shadow: "0 18px 52px rgba(124, 84, 22, 0.20)",
  },
  sand: {
    panel: "rgba(250, 244, 230, 0.96)",
    border: "rgba(126, 91, 45, 0.16)",
    input: "rgba(255,255,255,0.62)",
    text: "rgba(74, 55, 34, 0.84)",
    textStrong: "rgba(58, 41, 23, 0.96)",
    muted: "rgba(106, 78, 47, 0.62)",
    subtle: "rgba(106, 78, 47, 0.46)",
    active: "rgba(147, 108, 61, 0.14)",
    activeBorder: "rgba(147, 108, 61, 0.26)",
    badge: "rgba(147, 108, 61, 0.12)",
    badgeText: "rgba(88, 62, 35, 0.70)",
    shadow: "0 18px 52px rgba(92, 61, 26, 0.18)",
  },
  bailu: {
    panel: "rgba(255, 255, 255, 0.88)",
    border: "rgba(45, 52, 65, 0.10)",
    input: "rgba(248, 249, 251, 0.72)",
    text: "rgba(34, 39, 48, 0.78)",
    textStrong: "rgba(21, 25, 32, 0.94)",
    muted: "rgba(76, 83, 96, 0.58)",
    subtle: "rgba(76, 83, 96, 0.42)",
    active: "rgba(33, 42, 58, 0.07)",
    activeBorder: "rgba(33, 42, 58, 0.15)",
    badge: "rgba(33, 42, 58, 0.07)",
    badgeText: "rgba(44, 52, 66, 0.62)",
    shadow: "0 18px 52px rgba(36, 43, 54, 0.16)",
  },
  forest: {
    panel: "rgba(18, 35, 29, 0.96)",
    border: "rgba(179, 221, 190, 0.14)",
    input: "rgba(255,255,255,0.07)",
    text: "rgba(226, 242, 231, 0.84)",
    textStrong: "rgba(244, 252, 246, 0.96)",
    muted: "rgba(185, 218, 194, 0.56)",
    subtle: "rgba(185, 218, 194, 0.38)",
    active: "rgba(101, 190, 136, 0.16)",
    activeBorder: "rgba(101, 190, 136, 0.30)",
    badge: "rgba(101, 190, 136, 0.12)",
    badgeText: "rgba(199, 234, 210, 0.72)",
    shadow: "0 18px 56px rgba(4, 18, 13, 0.46)",
  },
  transparent: {
    panel: "rgba(255, 255, 255, 0.30)",
    border: "rgba(255, 255, 255, 0.28)",
    input: "rgba(255,255,255,0.26)",
    text: "rgba(24, 27, 34, 0.82)",
    textStrong: "rgba(14, 18, 24, 0.96)",
    muted: "rgba(44, 50, 62, 0.60)",
    subtle: "rgba(44, 50, 62, 0.44)",
    active: "rgba(255, 255, 255, 0.32)",
    activeBorder: "rgba(255, 255, 255, 0.46)",
    badge: "rgba(255,255,255,0.24)",
    badgeText: "rgba(20, 24, 32, 0.64)",
    shadow: "0 18px 54px rgba(23, 28, 38, 0.18)",
  },
}

function readTheme(): ThemeName {
  try {
    const saved = localStorage.getItem("app-theme")
    if (THEME_NAMES.includes(saved as ThemeName)) return saved as ThemeName
  } catch (_) {}
  return "light"
}

function formatTime(ts: number) {
  const diff = Date.now() - ts
  const minutes = Math.floor(diff / 60000)
  if (minutes < 1) return "刚刚"
  if (minutes < 60) return `${minutes} 分钟前`
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return `${hours} 小时前`
  return new Date(ts).toLocaleDateString("zh-CN")
}

function normalizeClipType(type: string) {
  if (type === "image") return "image"
  if (type === "file" || type === "files") return "file"
  if (type === "form") return "form"
  return "text"
}

function clipTitle(type: string) {
  switch (normalizeClipType(type)) {
    case "image": return "图片"
    case "file": return "文件"
    case "form": return "表单"
    default: return "剪贴板"
  }
}

function clipDisplay(item: RawClip) {
  const type = normalizeClipType(item.type)
  if (type === "image") return "[图片]"
  if (type === "file") return item.file_name || item.content.split(/[\\/]/).pop() || item.content
  return item.content
}

async function writeImageDataUrlToClipboard(dataUrl: string) {
  if (!dataUrl.startsWith("data:image/") || !("ClipboardItem" in window) || !navigator.clipboard?.write) return false
  const blob = await (await fetch(dataUrl)).blob()
  await navigator.clipboard.write([new ClipboardItem({ [blob.type]: blob })])
  return true
}

async function pasteItem(item: PopupItem) {
  if (item.type === "image") {
    try {
      if (await writeImageDataUrlToClipboard(item.content)) {
        await invoke("paste_snippet", { content: "" })
        return
      }
    } catch (error) {
      console.warn("[ClipboardPopup] image clipboard write failed:", error)
    }
  }
  await invoke("paste_snippet", { content: item.content })
}

function setPopupPaintVisible(visible: boolean) {
  document.documentElement.style.background = "transparent"
  document.body.style.background = "transparent"

  const root = document.getElementById("root")
  if (root) {
    root.style.background = "transparent"
    root.style.pointerEvents = visible ? "auto" : "none"
  }
}

async function hidePopup() {
  setPopupPaintVisible(false)
  try {
    await invoke("hide_clipboard_popup")
  } catch (_) {
    await getCurrentWindow().hide().catch(() => {})
  }
}

function ItemRow({
  item,
  active,
  palette,
  onMouseEnter,
  onClick,
}: {
  item: PopupItem
  active: boolean
  palette: PopupPalette
  onMouseEnter: () => void
  onClick: () => void
}) {
  return (
    <button
      type="button"
      onMouseEnter={onMouseEnter}
      onClick={onClick}
      style={{
        width: "100%",
        minHeight: 44,
        padding: "7px 10px",
        border: active ? `1px solid ${palette.activeBorder}` : "1px solid transparent",
        borderRadius: 8,
        background: active ? palette.active : "transparent",
        color: palette.text,
        cursor: "pointer",
        textAlign: "left",
        display: "grid",
        gridTemplateColumns: "38px minmax(0, 1fr) auto",
        gap: 8,
        alignItems: "center",
        fontFamily: FONT,
      }}
    >
      <span style={{
        height: 24,
        borderRadius: 6,
        background: palette.badge,
        color: active ? palette.textStrong : palette.badgeText,
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        fontSize: 11,
        fontWeight: 700,
      }}>
        {item.source === "snippet" ? "短" : normalizeClipType(item.type) === "image" ? "图" : normalizeClipType(item.type) === "file" ? "文" : "剪"}
      </span>
      <span style={{ minWidth: 0 }}>
        <span style={{
          display: "block",
          fontSize: 12,
          color: active ? palette.textStrong : palette.text,
          overflow: "hidden",
          textOverflow: "ellipsis",
          whiteSpace: "nowrap",
          lineHeight: 1.45,
        }}>
          {item.display}
        </span>
        {item.title ? (
          <span style={{
            display: "block",
            marginTop: 1,
            fontSize: 10,
            color: palette.subtle,
            overflow: "hidden",
            textOverflow: "ellipsis",
            whiteSpace: "nowrap",
          }}>
            {item.title}
          </span>
        ) : null}
      </span>
      <span style={{ fontSize: 10, color: palette.subtle, whiteSpace: "nowrap" }}>
        {formatTime(item.timestamp)}
      </span>
    </button>
  )
}

export default function ClipboardPopup() {
  const [clips, setClips] = useState<RawClip[]>([])
  const [snippets, setSnippets] = useState<RawSnippet[]>([])
  const [query, setQuery] = useState("")
  const [activeIdx, setActiveIdx] = useState(0)
  const [loading, setLoading] = useState(true)
  const [theme, setTheme] = useState<ThemeName>(readTheme)
  const searchRef = useRef<HTMLInputElement>(null)
  const openedAtRef = useRef(0)
  const palette = PALETTES[theme]

  const syncTheme = useCallback(() => {
    const nextTheme = readTheme()
    setTheme(nextTheme)
    document.documentElement.classList.remove(...THEME_NAMES)
    document.documentElement.classList.add(nextTheme)
    document.documentElement.style.background = "transparent"
    document.body.style.background = "transparent"
  }, [])

  const loadData = useCallback(async () => {
    setLoading(true)
    try {
      const [clipRows, snippetRows] = await Promise.all([
        invoke<RawClip[]>("get_clipboard_records", { limit: 80 }).catch(() => []),
        invoke<RawSnippet[]>("get_all_snippets").catch(() => []),
      ])
      setClips(clipRows)
      setSnippets(snippetRows)
    } finally {
      setLoading(false)
    }
  }, [])

  const resetForOpen = useCallback(() => {
    openedAtRef.current = Date.now()
    syncTheme()
    setPopupPaintVisible(true)
    setQuery("")
    setActiveIdx(0)
    loadData()
    setTimeout(() => searchRef.current?.focus(), 20)
  }, [loadData, syncTheme])

  useEffect(() => {
    syncTheme()
    resetForOpen()

    const unPopupOpen = listen("clipboard-popup-open", resetForOpen)
    const unClipChange = listen<{ type: string; content: string }>("clipboard-change", (event) => {
      if (!event.payload?.content) return
      const item: RawClip = {
        id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
        content: event.payload.content,
        type: event.payload.type === "files" ? "file" : event.payload.type,
        timestamp: Date.now(),
      }
      setClips((prev) => [item, ...prev.filter((entry) => entry.content !== item.content)].slice(0, 80))
    })

    const unFocus = getCurrentWindow().onFocusChanged(({ payload }) => {
      if (payload) resetForOpen()
      else {
        if (Date.now() - openedAtRef.current < 700) return
        setTimeout(() => hidePopup(), 120)
      }
    })

    return () => {
      unPopupOpen.then((fn) => fn())
      unClipChange.then((fn) => fn())
      unFocus.then((fn) => fn())
    }
  }, [resetForOpen, syncTheme])

  const items = useMemo<PopupItem[]>(() => {
    const normalizedQuery = query.trim().toLowerCase()

    const clipItems = clips.map<PopupItem>((item) => ({
      id: `clip-${item.id}`,
      source: "clip",
      type: normalizeClipType(item.type),
      title: clipTitle(item.type),
      content: item.content,
      display: clipDisplay(item),
      timestamp: item.timestamp,
    }))

    const snippetItems = snippets.map<PopupItem>((item) => ({
      id: `snippet-${item.id}`,
      source: "snippet",
      type: "snippet",
      title: item.category || "短语",
      content: item.content,
      display: item.title ? `${item.title}: ${item.content}` : item.content,
      timestamp: item.created_at,
    }))

    return [...clipItems, ...snippetItems]
      .filter((item) => {
        if (!normalizedQuery) return true
        return `${item.title}\n${item.display}\n${item.content}`.toLowerCase().includes(normalizedQuery)
      })
      .sort((a, b) => b.timestamp - a.timestamp)
      .slice(0, 60)
  }, [clips, query, snippets])

  useEffect(() => {
    setActiveIdx((idx) => {
      if (items.length === 0) return 0
      return Math.min(idx, items.length - 1)
    })
  }, [items.length])

  useEffect(() => { setActiveIdx(0) }, [query])

  const handleSelect = useCallback(async (item: PopupItem) => {
    try {
      await pasteItem(item)
      await hidePopup()
    } catch (error) {
      console.error("[ClipboardPopup] paste failed:", error)
    }
  }, [])

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "ArrowDown") {
        event.preventDefault()
        setActiveIdx((idx) => Math.min(idx + 1, Math.max(items.length - 1, 0)))
      } else if (event.key === "ArrowUp") {
        event.preventDefault()
        setActiveIdx((idx) => Math.max(idx - 1, 0))
      } else if (event.key === "Enter" && items[activeIdx]) {
        event.preventDefault()
        handleSelect(items[activeIdx])
      } else if (event.key === "Escape") {
        event.preventDefault()
        hidePopup()
      }
    }

    window.addEventListener("keydown", handleKeyDown)
    return () => window.removeEventListener("keydown", handleKeyDown)
  }, [activeIdx, handleSelect, items])

  return (
    <div style={{
      width: "100%",
      height: "100%",
      display: "flex",
      flexDirection: "column",
      background: palette.panel,
      backdropFilter: "blur(24px) saturate(160%)",
      WebkitBackdropFilter: "blur(24px) saturate(160%)",
      borderRadius: 14,
      border: `1px solid ${palette.border}`,
      boxShadow: palette.shadow,
      color: palette.text,
      overflow: "hidden",
      fontFamily: FONT,
      opacity: 1,
    }}>
      <div style={{ padding: "10px 10px 8px", borderBottom: `1px solid ${palette.border}` }}>
        <input
          ref={searchRef}
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder="搜索剪贴板或短语"
          style={{
            width: "100%",
            height: 34,
            padding: "0 10px",
            border: `1px solid ${palette.border}`,
            borderRadius: 8,
            outline: "none",
            background: palette.input,
            color: palette.textStrong,
            fontSize: 13,
            fontFamily: FONT,
          }}
        />
      </div>

      <div style={{ flex: 1, minHeight: 0, overflowY: "auto", padding: 6 }}>
        {items.length === 0 ? (
          <div style={{
            height: "100%",
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
            color: palette.muted,
            fontSize: 13,
          }}>
            {loading ? "正在加载" : query ? "无匹配结果" : "暂无记录"}
          </div>
        ) : items.map((item, index) => (
          <ItemRow
            key={item.id}
            item={item}
            active={index === activeIdx}
            palette={palette}
            onMouseEnter={() => setActiveIdx(index)}
            onClick={() => handleSelect(item)}
          />
        ))}
      </div>
    </div>
  )
}
