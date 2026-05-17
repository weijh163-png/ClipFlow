import { useState, useEffect, useCallback, useRef } from "react"
import { motion, AnimatePresence } from "framer-motion"
import {
  Copy,
  FileText,
  Link,
  Image as ImageIcon,
  Code,
  Trash2,
  Pin,
  Clock,
  Search,
  MoreHorizontal,
  X,
} from "lucide-react"
import { listen } from "@tauri-apps/api/event"
import { loadClipboard, saveClipboardItem, deleteClipboardItem } from "@/lib/db"
import { Dialog, DialogContent } from "@/components/ui/dialog"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Badge } from "@/components/ui/badge"
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu"
import { ScrollArea } from "@/components/ui/scroll-area"

interface ClipboardItem {
  id: string
  content: string
  type: "text" | "link" | "image" | "code"
  timestamp: Date
  pinned: boolean
}

interface ClipboardEventPayload {
  type: "text" | "image"
  content: string
}

function detectTextType(content: string): ClipboardItem["type"] {
  const trimmed = content.trim()
  if (/^(https?:\/\/|ftp:\/\/|www\.)/i.test(trimmed)) return "link"
  if (/^```[\s\S]*```$/.test(trimmed) || /^(const |let |var |function |import |export |class |interface |type )/.test(trimmed)) return "code"
  return "text"
}

function formatTimeAgo(date: Date): string {
  const now = new Date()
  const diff = now.getTime() - date.getTime()
  const minutes = Math.floor(diff / (1000 * 60))
  const hours = Math.floor(diff / (1000 * 60 * 60))

  if (minutes < 1) return "刚刚"
  if (minutes < 60) return `${minutes} 分钟前`
  if (hours < 24) return `${hours} 小时前`
  return date.toLocaleDateString("zh-CN")
}

function getTypeIcon(type: ClipboardItem["type"]) {
  switch (type) {
    case "link":
      return <Link className="h-4 w-4" />
    case "image":
      return <ImageIcon className="h-4 w-4" />
    case "code":
      return <Code className="h-4 w-4" />
    default:
      return <FileText className="h-4 w-4" />
  }
}

function getTypeLabel(type: ClipboardItem["type"]) {
  switch (type) {
    case "link": return "链接"
    case "image": return "图片"
    case "code": return "代码"
    default: return "文本"
  }
}

async function copyImageToClipboard(dataUrl: string) {
  const response = await fetch(dataUrl)
  const blob = await response.blob()
  await navigator.clipboard.write([
    new ClipboardItem({ [blob.type]: blob }),
  ])
}

export function ClipboardHistory() {
  const [items, setItems] = useState<ClipboardItem[]>([])
  const [searchQuery, setSearchQuery] = useState("")
  const [filterType, setFilterType] = useState<ClipboardItem["type"] | "all">("all")
  const [previewImage, setPreviewImage] = useState<string | null>(null)
  const [dbLoaded, setDbLoaded] = useState(false)

  // 从数据库加载
  useEffect(() => {
    loadClipboard().then(data => {
      if (data.length > 0) {
        setItems(data.map(item => ({
          ...item,
          timestamp: new Date(item.timestamp),
          pinned: item.pinned,
        })))
      }
      setDbLoaded(true)
    }).catch((e) => {
      console.error("Clipboard DB load failed:", e)
      setDbLoaded(true)
    })
  }, [])

  const addTextItem = useCallback((content: string) => {
    if (!content.trim()) return
    const id = Date.now().toString() + Math.random().toString(36).slice(2, 7)
    const newItem: ClipboardItem = {
      id,
      content,
      type: detectTextType(content),
      timestamp: new Date(),
      pinned: false,
    }
    setItems((prev) => {
      const exists = prev.some((item) => item.content === content)
      if (exists) return prev
      const next = [newItem, ...prev]
      if (next.length > 200) next.length = 200
      return next
    })
    saveClipboardItem({ ...newItem, timestamp: newItem.timestamp.getTime() }).catch(() => {})
  }, [])

  const addImageItem = useCallback((dataUrl: string) => {
    const id = Date.now().toString() + Math.random().toString(36).slice(2, 7)
    const newItem: ClipboardItem = {
      id,
      content: dataUrl,
      type: "image",
      timestamp: new Date(),
      pinned: false,
    }
    setItems((prev) => {
      const exists = prev.some((item) => item.content === dataUrl)
      if (exists) return prev
      const next = [newItem, ...prev]
      if (next.length > 200) next.length = 200
      return next
    })
    saveClipboardItem({ ...newItem, timestamp: newItem.timestamp.getTime() }).catch(() => {})
  }, [])

  useEffect(() => {
    const unlisten = listen<ClipboardEventPayload>("clipboard-change", (event) => {
      const { type, content } = event.payload
      if (type === "image") {
        addImageItem(content)
      } else {
        addTextItem(content)
      }
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [addTextItem, addImageItem])

  const filteredItems = items
    .filter((item) => {
      if (filterType !== "all" && item.type !== filterType) return false
      if (searchQuery) {
        // 图片项用类型名搜索
        if (item.type === "image") return "图片".includes(searchQuery)
        if (!item.content.toLowerCase().includes(searchQuery.toLowerCase())) return false
      }
      return true
    })
    .sort((a, b) => {
      if (a.pinned && !b.pinned) return -1
      if (!a.pinned && b.pinned) return 1
      return b.timestamp.getTime() - a.timestamp.getTime()
    })

  const handleCopy = async (item: ClipboardItem) => {
    if (item.type === "image") {
      await copyImageToClipboard(item.content)
    } else {
      await navigator.clipboard.writeText(item.content)
    }
  }

  const handleDelete = (id: string) => {
    setItems((prev) => prev.filter((item) => item.id !== id))
    deleteClipboardItem(id).catch(() => {})
  }

  const handleTogglePin = (id: string) => {
    setItems((prev) =>
      prev.map((item) => {
        if (item.id === id) {
          const updated = { ...item, pinned: !item.pinned }
          saveClipboardItem({ ...updated, timestamp: updated.timestamp.getTime() }).catch(() => {})
          return updated
        }
        return item
      })
    )
  }

  const pinnedCount = items.filter((i) => i.pinned).length

  return (
    <div className="flex h-full flex-col">
      {/* 搜索和筛选 */}
      <div className="mb-3 space-y-2">
        <div className="relative">
          <Search className="absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground" />
          <Input
            placeholder="搜索剪切板内容..."
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            className="pl-9 bg-secondary/50 border-0 focus-visible:ring-1"
          />
        </div>
        <div className="flex items-center gap-1.5">
          {(["all", "text", "link", "image", "code"] as const).map((type) => (
            <Button
              key={type}
              variant={filterType === type ? "default" : "ghost"}
              size="sm"
              onClick={() => setFilterType(type)}
              className="h-6 text-xs px-2.5"
            >
              {type === "all" ? "全部" : getTypeLabel(type)}
            </Button>
          ))}
        </div>
      </div>

      {/* 统计 */}
      <div className="mb-2 flex items-center gap-4 text-xs text-muted-foreground">
        <span>{filteredItems.length} 条记录</span>
        {pinnedCount > 0 && <span>{pinnedCount} 个置顶</span>}
      </div>

      {/* 列表 */}
      <ScrollArea className="flex-1 -mx-1 px-1">
        <AnimatePresence mode="popLayout">
          {filteredItems.map((item) => (
            <motion.div
              key={item.id}
              initial={{ opacity: 0, y: 10 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.95 }}
              transition={{ duration: 0.15 }}
              className="group mb-2"
            >
              <div
                className={`relative rounded-xl p-2.5 transition-all duration-200 cursor-pointer
                  ${item.pinned
                    ? "bg-primary/5 border border-primary/20"
                    : "bg-card hover:bg-secondary/50 border border-transparent hover:border-border"
                  }`}
                onClick={() => handleCopy(item)}
              >
                {item.pinned && (
                  <div className="absolute -top-1 -right-1">
                    <div className="h-2 w-2 rounded-full bg-primary" />
                  </div>
                )}

                <div className="mb-1.5 flex items-center justify-between">
                  <div className="flex items-center gap-1.5">
                    <div className="flex h-5 w-5 items-center justify-center rounded-md bg-secondary text-muted-foreground">
                      {getTypeIcon(item.type)}
                    </div>
                    <Badge variant="secondary" className="h-4 text-[10px] font-normal px-1.5">
                      {getTypeLabel(item.type)}
                    </Badge>
                  </div>
                  <div className="flex items-center gap-0.5 opacity-0 transition-opacity group-hover:opacity-100">
                    <Button
                      variant="ghost"
                      size="icon"
                      className="h-6 w-6"
                      onClick={(e) => {
                        e.stopPropagation()
                        handleTogglePin(item.id)
                      }}
                    >
                      <Pin className={`h-3 w-3 ${item.pinned ? "fill-primary text-primary" : ""}`} />
                    </Button>
                    <Button
                      variant="ghost"
                      size="icon"
                      className="h-6 w-6"
                      onClick={(e) => {
                        e.stopPropagation()
                        handleCopy(item)
                      }}
                    >
                      <Copy className="h-3 w-3" />
                    </Button>
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild onClick={(e) => e.stopPropagation()}>
                        <Button variant="ghost" size="icon" className="h-6 w-6">
                          <MoreHorizontal className="h-3 w-3" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end">
                        <DropdownMenuItem onClick={() => handleDelete(item.id)}>
                          <Trash2 className="mr-2 h-3.5 w-3.5 text-destructive" />
                          删除
                        </DropdownMenuItem>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  </div>
                </div>

                {/* 内容区：图片缩略图 或 文本 */}
                {item.type === "image" ? (
                  <div
                    className="rounded-lg overflow-hidden border border-border/50 cursor-pointer hover:opacity-80 transition-opacity"
                    onClick={(e) => { e.stopPropagation(); setPreviewImage(item.content) }}
                  >
                    <img
                      src={item.content}
                      alt="clipboard"
                      className="w-full h-28 object-cover"
                      loading="lazy"
                    />
                  </div>
                ) : (
                  <div className={`text-sm leading-relaxed ${item.type === "code" ? "font-mono text-xs" : ""}`}>
                    <p className="line-clamp-2 text-foreground/80">
                      {item.content.length > 100 ? item.content.slice(0, 100) + "..." : item.content}
                    </p>
                  </div>
                )}

                <div className="mt-1.5 flex items-center gap-1 text-[10px] text-muted-foreground">
                  <Clock className="h-3 w-3" />
                  {formatTimeAgo(item.timestamp)}
                </div>
              </div>
            </motion.div>
          ))}
        </AnimatePresence>

        {filteredItems.length === 0 && (
          <div className="flex flex-col items-center justify-center py-12 text-muted-foreground">
            <Copy className="mb-3 h-10 w-10 opacity-30" />
            <p className="text-sm">暂无剪切板记录</p>
            <p className="text-xs mt-1 opacity-50">复制文字或图片试试</p>
          </div>
        )}
      </ScrollArea>
      {/* 图片预览弹窗 */}
      <Dialog open={!!previewImage} onOpenChange={() => setPreviewImage(null)}>
        <DialogContent className="max-w-4xl max-h-[90vh] p-0 overflow-hidden bg-black/80">
          <Button
            variant="ghost"
            size="icon"
            className="absolute top-2 right-2 z-10 bg-black/50 hover:bg-black/70 text-white"
            onClick={() => setPreviewImage(null)}
          >
            <X className="h-4 w-4" />
          </Button>
          {previewImage && (
            <img src={previewImage} alt="预览" className="w-full h-auto max-h-[85vh] object-contain" />
          )}
        </DialogContent>
      </Dialog>
    </div>
  )
}
