import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import ReactDOM from "react-dom/client"
import { invoke } from "@tauri-apps/api/core"
import { listen, type UnlistenFn } from "@tauri-apps/api/event"

type TabKey = "clipboard" | "snippets"
type ClipCategory = "all" | "text" | "image" | "file" | "form"

interface RawClip {
  id: string
  content: string
  type: string
  timestamp: number
  pinned?: boolean
  file_path?: string | null
  file_name?: string | null
  file_size?: number | null
  smart_form?: string | null
}

interface RawSnippet {
  id: string
  title: string
  content: string
  category?: string | null
  created_at: number
}

interface MenuItem {
  id: string
  source: TabKey
  type: string
  title?: string
  content: string
  display: string
  timestamp: number
  category?: string
}

async function hideRadialMenu() {
  await invoke("hide_radial_menu").catch(() => {})
}

interface HoverSwitchState {
  progressKey: string | null
  progress: number
  handleEnter: (key: string) => void
  handleLeave: () => void
}

const HOVER_DELAY_MS = 450
const MAX_ITEMS = 80

function formatTime(ts: number) {
  const date = new Date(ts)
  const diff = Date.now() - date.getTime()
  const minutes = Math.floor(diff / 60000)
  if (minutes < 1) return "刚刚"
  if (minutes < 60) return `${minutes} 分钟前`
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return `${hours} 小时前`
  return `${date.getMonth() + 1}/${date.getDate()} ${date.getHours().toString().padStart(2, "0")}:${date.getMinutes().toString().padStart(2, "0")}`
}

function normalizeClipType(type: string): ClipCategory {
  if (type === "image") return "image"
  if (type === "file" || type === "files") return "file"
  if (type === "form") return "form"
  return "text"
}

function makeClipDisplay(item: RawClip) {
  const type = normalizeClipType(item.type)
  if (type === "image") return "[图片]"
  if (type === "file") return item.file_name || item.content.split(/[\\/]/).pop() || item.content
  if (type === "form") return item.content.slice(0, 240)
  return item.content
}

function useHoverSwitch(onSwitch: (key: string) => void, delayMs = HOVER_DELAY_MS): HoverSwitchState {
  const onSwitchRef = useRef(onSwitch)
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const intervalRef = useRef<ReturnType<typeof setInterval> | null>(null)
  const [progressKey, setProgressKey] = useState<string | null>(null)
  const [progress, setProgress] = useState(0)

  onSwitchRef.current = onSwitch

  const clearTimers = useCallback(() => {
    if (timerRef.current) {
      clearTimeout(timerRef.current)
      timerRef.current = null
    }
    if (intervalRef.current) {
      clearInterval(intervalRef.current)
      intervalRef.current = null
    }
  }, [])

  const handleEnter = useCallback((key: string) => {
    clearTimers()
    setProgressKey(key)
    setProgress(0)

    const start = Date.now()
    intervalRef.current = setInterval(() => {
      setProgress(Math.min((Date.now() - start) / delayMs, 1))
    }, 40)

    timerRef.current = setTimeout(() => {
      clearTimers()
      setProgressKey(null)
      setProgress(0)
      onSwitchRef.current(key)
    }, delayMs)
  }, [clearTimers, delayMs])

  const handleLeave = useCallback(() => {
    clearTimers()
    setProgressKey(null)
    setProgress(0)
  }, [clearTimers])

  useEffect(() => clearTimers, [clearTimers])

  return { progressKey, progress, handleEnter, handleLeave }
}

function HoverProgress({ progress }: { progress: number }) {
  return (
    <span className="hover-progress-track">
      <span className="hover-progress-bar" style={{ width: `${Math.round(progress * 100)}%` }} />
    </span>
  )
}

async function writeImageDataUrlToClipboard(dataUrl: string) {
  if (!dataUrl.startsWith("data:image/") || !("ClipboardItem" in window) || !navigator.clipboard?.write) return false
  const blob = await (await fetch(dataUrl)).blob()
  await navigator.clipboard.write([new ClipboardItem({ [blob.type]: blob })])
  return true
}

async function pasteMenuItem(item: MenuItem) {
  if (item.type === "image") {
    try {
      if (await writeImageDataUrlToClipboard(item.content)) {
        await invoke("paste_snippet", { content: "" })
        return
      }
    } catch (error) {
      console.warn("[RadialMenu] image clipboard write failed:", error)
    }
  }
  await invoke("paste_snippet", { content: item.content })
}

function RadialMenu() {
  const [visible, setVisible] = useState(false)
  const [clips, setClips] = useState<RawClip[]>([])
  const [snippets, setSnippets] = useState<RawSnippet[]>([])
  const [activeTab, setActiveTab] = useState<TabKey>("clipboard")
  const [clipCategory, setClipCategory] = useState<ClipCategory>("all")
  const [snippetCategory, setSnippetCategory] = useState("all")
  const [selectedItemId, setSelectedItemId] = useState<string | null>(null)

  const visibleRef = useRef(false)
  const rightDownRef = useRef(false)
  const selectedItemIdRef = useRef<string | null>(null)
  const activeTabRef = useRef<TabKey>("clipboard")
  const clipCategoryRef = useRef<ClipCategory>("all")
  const snippetCategoryRef = useRef("all")
  const showTimestampRef = useRef(0)
  const itemsRef = useRef<MenuItem[]>([])

  useEffect(() => { visibleRef.current = visible }, [visible])
  useEffect(() => { selectedItemIdRef.current = selectedItemId }, [selectedItemId])
  useEffect(() => { activeTabRef.current = activeTab }, [activeTab])
  useEffect(() => { clipCategoryRef.current = clipCategory }, [clipCategory])
  useEffect(() => { snippetCategoryRef.current = snippetCategory }, [snippetCategory])

  const loadData = useCallback(async () => {
    const [clipRows, snippetRows] = await Promise.all([
      invoke<RawClip[]>("get_clipboard_records", { limit: 200 }).catch(() => []),
      invoke<RawSnippet[]>("get_all_snippets").catch(() => []),
    ])
    setClips(clipRows)
    setSnippets(snippetRows)
  }, [])

  useEffect(() => {
    loadData()
    const unlisten = listen<{ type: string; content: string }>("clipboard-change", (event) => {
      const payload = event.payload
      if (!payload?.content) return
      const item: RawClip = {
        id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
        content: payload.content,
        type: payload.type === "files" ? "file" : payload.type,
        timestamp: Date.now(),
      }
      setClips((prev) => [item, ...prev.filter((p) => p.content !== item.content)].slice(0, 200))
    })
    return () => { unlisten.then((fn) => fn()) }
  }, [loadData])

  const handleTabSwitch = useCallback((key: string) => {
    const tab = key as TabKey
    setActiveTab(tab)
    activeTabRef.current = tab
    setSelectedItemId(null)
    selectedItemIdRef.current = null
  }, [])

  const handleCategorySwitch = useCallback((key: string) => {
    if (activeTabRef.current === "clipboard") {
      const category = key as ClipCategory
      setClipCategory(category)
      clipCategoryRef.current = category
    } else {
      setSnippetCategory(key)
      snippetCategoryRef.current = key
    }
    setSelectedItemId(null)
    selectedItemIdRef.current = null
  }, [])

  const navSwitch = useHoverSwitch(handleTabSwitch)
  const categorySwitch = useHoverSwitch(handleCategorySwitch)
  const navEnterRef = useRef(navSwitch.handleEnter)
  const navLeaveRef = useRef(navSwitch.handleLeave)
  const categoryEnterRef = useRef(categorySwitch.handleEnter)
  const categoryLeaveRef = useRef(categorySwitch.handleLeave)

  navEnterRef.current = navSwitch.handleEnter
  navLeaveRef.current = navSwitch.handleLeave
  categoryEnterRef.current = categorySwitch.handleEnter
  categoryLeaveRef.current = categorySwitch.handleLeave

  const resetState = useCallback(() => {
    rightDownRef.current = false
    visibleRef.current = false
    setVisible(false)
    setSelectedItemId(null)
    selectedItemIdRef.current = null
    navLeaveRef.current()
    categoryLeaveRef.current()
  }, [])

  const updateHoverFromPoint = useCallback((x: number, y: number) => {
    const element = document.elementFromPoint(x, y)
    if (!element) {
      setSelectedItemId(null)
      selectedItemIdRef.current = null
      navLeaveRef.current()
      categoryLeaveRef.current()
      return
    }

    const itemEl = (element as HTMLElement).closest<HTMLElement>("[data-radial-item-id]")
    const navEl = (element as HTMLElement).closest<HTMLElement>("[data-radial-nav]")
    const categoryEl = (element as HTMLElement).closest<HTMLElement>("[data-radial-category]")

    if (itemEl) {
      const id = itemEl.dataset.radialItemId || null
      setSelectedItemId(id)
      selectedItemIdRef.current = id
      navLeaveRef.current()
      categoryLeaveRef.current()
      return
    }

    if (navEl) {
      const key = navEl.dataset.radialNav
      if (key && key !== activeTabRef.current) navEnterRef.current(key)
      else navLeaveRef.current()
      categoryLeaveRef.current()
      setSelectedItemId(null)
      selectedItemIdRef.current = null
      return
    }

    if (categoryEl) {
      const key = categoryEl.dataset.radialCategory
      const activeCategory = activeTabRef.current === "clipboard"
        ? clipCategoryRef.current
        : snippetCategoryRef.current
      if (key && key !== activeCategory) categoryEnterRef.current(key)
      else categoryLeaveRef.current()
      navLeaveRef.current()
      setSelectedItemId(null)
      selectedItemIdRef.current = null
      return
    }

    setSelectedItemId(null)
    selectedItemIdRef.current = null
    navLeaveRef.current()
    categoryLeaveRef.current()
  }, [])

  useEffect(() => {
    let unlisteners: UnlistenFn[] = []
    let cancelled = false

    const setup = async () => {
      const unDown = await listen<{ x: number; y: number; theme?: string }>("radial-menu-down", async (event) => {
        document.documentElement.dataset.theme = event.payload.theme || "light"
        rightDownRef.current = true
        visibleRef.current = true
        showTimestampRef.current = Date.now()
        setSelectedItemId(null)
        selectedItemIdRef.current = null
        setVisible(true)
        await loadData()
        requestAnimationFrame(() => updateHoverFromPoint(event.payload.x, event.payload.y))
      })

      const unMove = await listen<{ x: number; y: number }>("radial-menu-move", (event) => {
        if (!rightDownRef.current) return
        if (!visibleRef.current) {
          visibleRef.current = true
          setVisible(true)
        }
        updateHoverFromPoint(event.payload.x, event.payload.y)
      })

      const unUp = await listen("radial-menu-up", async () => {
        if (!rightDownRef.current) return
        const id = selectedItemIdRef.current
        const item = id ? itemsRef.current.find((entry) => entry.id === id) : undefined
        resetState()
        if (item) {
          try {
            await pasteMenuItem(item)
          } catch (error) {
            console.error("[RadialMenu] paste failed:", error)
            hideRadialMenu()
          }
        } else {
          hideRadialMenu()
        }
      })

      if (!cancelled) unlisteners = [unDown, unMove, unUp]
      else [unDown, unMove, unUp].forEach((fn) => fn())
    }

    setup()

    const preventContext = (event: Event) => event.preventDefault()
    const handleWheel = (event: WheelEvent) => {
      if (!rightDownRef.current || !visibleRef.current) return
      const list = (event.target as HTMLElement | null)?.closest<HTMLElement>("[data-radial-list]")
      if (list) {
        event.preventDefault()
        list.scrollTop += event.deltaY
      }
    }
    const handleBlur = () => {
      if (!rightDownRef.current) return
      if (Date.now() - showTimestampRef.current < 800) return
      resetState()
      hideRadialMenu()
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return
      resetState()
      hideRadialMenu()
    }

    document.addEventListener("contextmenu", preventContext, true)
    document.addEventListener("wheel", handleWheel, { passive: false })
    window.addEventListener("blur", handleBlur)
    window.addEventListener("keydown", handleKeyDown)

    return () => {
      cancelled = true
      unlisteners.forEach((fn) => fn())
      document.removeEventListener("contextmenu", preventContext, true)
      document.removeEventListener("wheel", handleWheel)
      window.removeEventListener("blur", handleBlur)
      window.removeEventListener("keydown", handleKeyDown)
    }
  }, [loadData, resetState, updateHoverFromPoint])

  const snippetCategories = useMemo(() => {
    const values = new Set(snippets.map((item) => item.category?.trim()).filter(Boolean) as string[])
    return ["all", ...Array.from(values).slice(0, 8)]
  }, [snippets])

  const categories = activeTab === "clipboard"
    ? [
        { key: "all", label: "全部" },
        { key: "text", label: "文本" },
        { key: "image", label: "图片" },
        { key: "file", label: "文件" },
        { key: "form", label: "表单" },
      ]
    : snippetCategories.map((key) => ({ key, label: key === "all" ? "全部" : key }))

  const items = useMemo<MenuItem[]>(() => {
    const clipItems = clips.map<MenuItem>((item) => {
      const type = normalizeClipType(item.type)
      return {
        id: `clip-${item.id}`,
        source: "clipboard",
        type,
        content: item.content,
        display: makeClipDisplay(item),
        timestamp: item.timestamp,
        category: type,
      }
    })

    const snippetItems = snippets.map<MenuItem>((item) => ({
      id: `snippet-${item.id}`,
      source: "snippets",
      type: "snippet",
      title: item.title,
      content: item.content,
      display: item.title ? `${item.title}: ${item.content}` : item.content,
      timestamp: item.created_at,
      category: item.category || "未分类",
    }))

    const filtered = activeTab === "clipboard"
      ? clipItems.filter((item) => clipCategory === "all" || item.type === clipCategory)
      : snippetItems.filter((item) => snippetCategory === "all" || item.category === snippetCategory)

    return filtered
      .sort((a, b) => b.timestamp - a.timestamp)
      .slice(0, MAX_ITEMS)
  }, [activeTab, clipCategory, clips, snippetCategory, snippets])

  useEffect(() => {
    itemsRef.current = items
    if (selectedItemId && !items.some((item) => item.id === selectedItemId)) {
      setSelectedItemId(null)
      selectedItemIdRef.current = null
    }
  }, [items, selectedItemId])

  return (
    <div className={`radial-menu-overlay${visible ? "" : " radial-menu-hidden"}`}>
      <div className="radial-menu-popup">
        <div className="radial-menu-nav">
          <button className={`radial-menu-nav-tab ${activeTab === "clipboard" ? "active" : ""}`} data-radial-nav="clipboard">
            剪贴板
            {navSwitch.progressKey === "clipboard" && <HoverProgress progress={navSwitch.progress} />}
          </button>
          <button className={`radial-menu-nav-tab ${activeTab === "snippets" ? "active" : ""}`} data-radial-nav="snippets">
            短语
            {navSwitch.progressKey === "snippets" && <HoverProgress progress={navSwitch.progress} />}
          </button>
        </div>

        <div className="radial-menu-categories" data-radial-categories>
          {categories.map((category) => {
            const activeCategory = activeTab === "clipboard" ? clipCategory : snippetCategory
            return (
              <button
                key={category.key}
                className={`radial-menu-category-chip ${activeCategory === category.key ? "active" : ""}`}
                data-radial-category={category.key}
              >
                {category.label}
                {categorySwitch.progressKey === category.key && <HoverProgress progress={categorySwitch.progress} />}
              </button>
            )
          })}
        </div>

        <div className="radial-menu-list" data-radial-list>
          {items.length === 0 ? (
            <div className="radial-menu-empty">暂无可选内容</div>
          ) : items.map((item) => (
            <div
              key={item.id}
              className={`radial-menu-item ${selectedItemId === item.id ? "selected" : ""}`}
              data-radial-item-id={item.id}
            >
              <span className="radial-menu-item-text">
                {item.display.length > 260 ? `${item.display.slice(0, 260)}...` : item.display}
              </span>
              <span className="radial-menu-item-time">
                {item.source === "snippets" ? item.category : formatTime(item.timestamp)}
              </span>
            </div>
          ))}
        </div>
      </div>
    </div>
  )
}

ReactDOM.createRoot(document.getElementById("root")!).render(<RadialMenu />)
