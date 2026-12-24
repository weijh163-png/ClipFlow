import { copyHistoryImage, viewOriginal } from "@/lib/image-actions"
import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { listen, emit } from "@tauri-apps/api/event"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { createTaskFromClipboard, loadOpenTaskSourceKeys, deleteTaskFromDb, findOpenTaskForClipboard } from "@/lib/db"
import { suggestClipboardTask, clipboardTaskKey } from "@/lib/clipboard-task"
import { createClipboardReader } from "@/lib/clipboard-sync"

const readClipboard = createClipboardReader()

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

interface PopupItem {
  id: string
  source: "clip" | "snippet"
  type: string
  title: string
  content: string
  display: string
  timestamp: number
  clip?: RawClip
}

const FONT = '-apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif'
const THEME_NAMES = ["light", "metal", "fresh", "sunny", "sand", "bailu", "forest", "transparent"] as const
type ThemeName = (typeof THEME_NAMES)[number]
const DEFAULT_POPUP_THEME: ThemeName = "light"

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
    panel: "rgba(247, 246, 242, 0.97)",
    border: "rgba(49, 95, 89, 0.16)",
    input: "rgba(255, 254, 250, 0.82)",
    text: "rgba(38, 50, 47, 0.88)",
    textStrong: "#26322f",
    muted: "rgba(65, 84, 78, 0.74)",
    subtle: "rgba(65, 84, 78, 0.56)",
    active: "rgba(49, 95, 89, 0.10)",
    activeBorder: "rgba(49, 95, 89, 0.28)",
    badge: "rgba(49, 95, 89, 0.10)",
    badgeText: "#315f59",
    shadow: "0 18px 52px rgba(31, 47, 43, 0.17)",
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
  return DEFAULT_POPUP_THEME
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

async function pasteItem(item: PopupItem) {
  if (item.type === "image") return copyHistoryImage(item.id.slice("clip-".length), true)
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
  onCreate,
  onPreview,
  onEdit,
  onAi,
  creating,
  created,
}: {
  item: PopupItem
  active: boolean
  palette: PopupPalette
  onMouseEnter: () => void
  onClick: () => void
  onCreate: () => void
  onPreview: () => void
  onEdit: () => void
  onAi?: () => void
  creating: boolean
  created: boolean
}) {
  return (
    <div
      className="clipboard-popup-row"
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
        gridTemplateColumns: "38px minmax(0, 1fr) auto auto auto",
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
            {item.clip && suggestClipboardTask({ id: item.clip.id, content: item.clip.content, type: item.clip.type, timestamp: item.clip.timestamp, fileName: item.clip.file_name, filePath: item.clip.file_path }).suggested ? "可创建待办 · " : ""}{item.title}
          </span>
        ) : null}
      </span>
      <span style={{ fontSize: 10, color: palette.subtle, whiteSpace: "nowrap" }}>
        {formatTime(item.timestamp)}
      </span>
      {item.type === "image" && <img src={item.content} alt="图片" style={{ width: 66, height: 36, objectFit: "contain" }}/>}
      {item.type === "image" && item.clip && <button type="button" title="全屏查看原图" style={{background:palette.badge,color:palette.textStrong,border:0,borderRadius:6,padding:"5px",cursor:"zoom-in",fontSize:11,whiteSpace:"nowrap"}}
        onClick={event=>{event.stopPropagation();onPreview()}}>原图</button>}
      {item.source === "clip" && item.type !== "image" && <button type="button" disabled={creating} onClick={event => { event.stopPropagation(); onCreate() }} style={{ fontSize: 10, color: palette.textStrong, background: palette.badge, border: 0, borderRadius: 5, padding: "3px 5px", cursor: "pointer" }}>{creating ? "创建中" : created ? "查看待办" : "创建待办"}</button>}
      {item.source === "clip" && item.type !== "image" && onAi && <button type="button" title="回复对方并查看处理建议" onClick={event => { event.stopPropagation(); onAi() }} style={{ fontSize: 10, color: palette.textStrong, background: palette.badge, border: 0, borderRadius: 5, padding: "3px 5px", cursor: "pointer" }}>回复对方</button>}
      {item.source === "clip" && item.type !== "image" && <button type="button" onClick={event => { event.stopPropagation(); onEdit() }} style={{ fontSize: 10, color: palette.subtle, background: "transparent", border: 0, cursor: "pointer" }}>编辑</button>}
    </div>
  )
}

export default function ClipboardPopup() {
  const [clips, setClips] = useState<RawClip[]>([])
  const [query, setQuery] = useState("")
  const [activeIdx, setActiveIdx] = useState(0)
  const [loading, setLoading] = useState(true)
  const [creatingId, setCreatingId] = useState<string | null>(null)
  const [createdIds, setCreatedIds] = useState<Set<string>>(new Set())
  const [createMessage, setCreateMessage] = useState("")
  const [undoTaskId, setUndoTaskId] = useState<string | null>(null)
  const [editing, setEditing] = useState<{ item: PopupItem; title: string; deadline: string; originalDeadline: string; dateOnly: boolean } | null>(null)
  const [theme, setTheme] = useState<ThemeName>(readTheme)
  const [aiEntryEnabled] = useState(() => { try { return localStorage.getItem("clipboard-ai-entry") !== "0" } catch { return true } })
  const [openSequence, setOpenSequence] = useState(0)
  const searchRef = useRef<HTMLInputElement>(null)
  const openedAtRef = useRef(0)
  const loadVersion = useRef(0)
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
    const version = ++loadVersion.current
    setLoading(true)
    try {
      const [clipRows, keys] = await Promise.all([readClipboard(80), loadOpenTaskSourceKeys()])
      const linked = await Promise.all(clipRows.map(async clip => ({ id: `clip-${clip.id}`, key: await clipboardTaskKey({ id: clip.id, content: clip.content, type: clip.type, timestamp: clip.timestamp, fileName: clip.file_name, filePath: clip.file_path }) })))
      if (version !== loadVersion.current) return
      setClips(clipRows)
      setCreatedIds(new Set(linked.filter(item => keys.has(item.key)).map(item => item.id)))
    } catch (error) {
      console.error("剪贴板同步失败", error)
    } finally {
      if (version === loadVersion.current) setLoading(false)
    }
  }, [])

  const resetForOpen = useCallback(() => {
    openedAtRef.current = Date.now()
    setOpenSequence(value => value + 1)
    syncTheme()
    setPopupPaintVisible(true)
    setQuery("")
    setActiveIdx(0)
    loadData()
    setTimeout(() => searchRef.current?.focus(), 20)
  }, [loadData, syncTheme])

  useEffect(() => {
    syncTheme()
    const refreshVisible = () => void getCurrentWindow().isVisible().then(visible => {
      if (visible) void loadData()
    }).catch(() => {})
    refreshVisible()

    const unPopupOpen = listen("clipboard-popup-open", resetForOpen)
    const unClipChange = listen("clipboard-recorded", refreshVisible)
    const unTasksChange = listen("tasks-changed", refreshVisible)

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
      unTasksChange.then((fn) => fn())
      unFocus.then((fn) => fn())
    }
  }, [loadData, resetForOpen, syncTheme])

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
      clip: item,
    }))

    return clipItems
      .filter((item) => {
        if (!normalizedQuery) return true
        return `${item.title}\n${item.display}\n${item.content}`.toLowerCase().includes(normalizedQuery)
      })
      .sort((a, b) => b.timestamp - a.timestamp)
      .slice(0, 60)
  }, [clips, query])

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
      setCreateMessage(String(error))
    }
  }, [])

  const handleCreate = useCallback(async (item: PopupItem, overrides?: { title: string; deadline: Date | null; dateOnly?: boolean; allowDuplicate?: boolean }) => {
    if (!item.clip || creatingId) return
    setCreatingId(item.id)
    try {
      const result = await createTaskFromClipboard({ id: item.clip.id, content: item.clip.content, type: item.clip.type, timestamp: item.clip.timestamp, fileName: item.clip.file_name, filePath: item.clip.file_path }, overrides)
      setCreatedIds(prev => new Set(prev).add(item.id))
      setCreateMessage(result.created ? "待办已创建" : "已关联现有待办")
      setUndoTaskId(result.created ? result.task.id : null)
      setEditing(null)
    } catch (error) { setCreateMessage(`创建待办失败：${String(error)}`) }
    finally { setCreatingId(null) }
  }, [creatingId])
  const handleView = useCallback(async (item: PopupItem) => {
    if (!item.clip) return
    const task = await findOpenTaskForClipboard({ id: item.clip.id, content: item.clip.content, type: item.clip.type, timestamp: item.clip.timestamp, fileName: item.clip.file_name, filePath: item.clip.file_path })
    if (!task) { void loadData(); return }
    await emit("view-todo-task", task.id)
    await hidePopup()
  }, [loadData])

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if ((editing && event.target instanceof HTMLInputElement) || (event.key === "Enter" && event.target instanceof HTMLButtonElement)) return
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
  }, [activeIdx, handleSelect, items, editing])

  return (
    <div key={openSequence} className="clipboard-popup-surface" style={{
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
          placeholder="搜索剪贴板"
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
        {createMessage && <div role="status" style={{ fontSize: 11, padding: 6, color: palette.textStrong }}>{createMessage}{undoTaskId && <button type="button" style={{ marginLeft: 8 }} onClick={() => { deleteTaskFromDb(undoTaskId).then(() => { setUndoTaskId(null); setCreateMessage("已撤销"); void loadData() }).catch(error => setCreateMessage(`撤销失败：${String(error)}`)) }}>撤销</button>}</div>}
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
            onPreview={() => {
              if(item.clip) void viewOriginal({id:item.clip.id}).then(hidePopup).catch(e=>setCreateMessage(String(e)))
            }}
            onClick={() => handleSelect(item)}
            onCreate={() => { if (createdIds.has(item.id)) void handleView(item).catch(error => setCreateMessage(`查看失败：${String(error)}`)); else void handleCreate(item) }}
            onAi={aiEntryEnabled && item.type !== "image" ? () => {
              if (!item.clip) return
              void invoke("open_ai_reply_window", { text: item.clip.content, source: "clipboard", noteId: null, action: "clipboard_incoming", noteSnapshot: null })
                .catch(error => setCreateMessage(`打开 AI 回复失败：${String(error)}`))
            } : undefined}
            onEdit={() => {
              if (!item.clip) return
              const suggestion = suggestClipboardTask({ id: item.clip.id, content: item.clip.content, type: item.clip.type, timestamp: item.clip.timestamp, fileName: item.clip.file_name, filePath: item.clip.file_path })
              const d = suggestion.deadline
              const deadline = d ? `${d.getFullYear()}-${String(d.getMonth()+1).padStart(2,"0")}-${String(d.getDate()).padStart(2,"0")}T${String(d.getHours()).padStart(2,"0")}:${String(d.getMinutes()).padStart(2,"0")}` : ""
              setEditing({ item, title: suggestion.title, deadline, originalDeadline: deadline, dateOnly: suggestion.dateOnly })
            }}
            creating={creatingId === item.id}
            created={createdIds.has(item.id)}
          />
        ))}
      </div>
      {editing && <div style={{ padding: 10, borderTop: `1px solid ${palette.border}`, background: palette.input, display: "grid", gap: 6 }}>
        <input aria-label="待办标题" value={editing.title} onChange={event => setEditing({ ...editing, title: event.target.value })} style={{ padding: 6, borderRadius: 5, border: `1px solid ${palette.border}`, background: palette.input, color: palette.textStrong }} />
        <input aria-label="截止时间，可留空" type="datetime-local" value={editing.deadline} onChange={event => setEditing({ ...editing, deadline: event.target.value })} style={{ padding: 6, borderRadius: 5, border: `1px solid ${palette.border}`, background: palette.input, color: palette.textStrong }} />
        <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}><button type="button" onClick={() => setEditing(null)}>取消</button><button type="button" disabled={!editing.title.trim() || !!creatingId} onClick={() => void handleCreate(editing.item, { title: editing.title.trim(), deadline: editing.deadline ? new Date(editing.deadline) : null, dateOnly: editing.dateOnly && editing.deadline === editing.originalDeadline, allowDuplicate: createdIds.has(editing.item.id) })}>{createdIds.has(editing.item.id) ? "另建一项" : "创建待办"}</button></div>
      </div>}
    </div>
  )
}
