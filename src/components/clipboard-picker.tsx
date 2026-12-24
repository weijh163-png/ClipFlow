import { copyHistoryImage } from "@/lib/image-actions"
import { useState, useEffect, useRef, useCallback } from "react"
import { motion, AnimatePresence } from "framer-motion"
import { Copy, Trash2, Pin, Clock, X } from "lucide-react"
import { listen } from "@tauri-apps/api/event"
import { invoke } from "@tauri-apps/api/core"
import { loadClipboard } from "@/lib/db"

interface ClipboardItem {
  id: string
  content: string
  type: "text" | "image"
  timestamp: Date
  pinned: boolean
}

export function ClipboardPicker() {
  const [isVisible, setIsVisible] = useState(false)
  const [items, setItems] = useState<ClipboardItem[]>([])
  const [selectedIndex, setSelectedIndex] = useState(0)
  const [mousePos, setMousePos] = useState({ x: 0, y: 0 })
  const pickerRef = useRef<HTMLDivElement>(null)

  // 加载历史剪切板
  useEffect(() => {
    loadClipboard().then(rows => {
      const mapped = rows.map(r => ({
        id: r.id,
        content: r.content,
        type: r.type as "text" | "image",
        timestamp: new Date(r.timestamp),
        pinned: r.pinned,
      }))
      setItems(mapped)
    })
  }, [])

  // 监听快捷键激活
  useEffect(() => {
    const unlisten = listen<{ x: number; y: number }>(
      "show-clipboard-picker",
      (event) => {
        setMousePos(event.payload)
        setIsVisible(true)
        setSelectedIndex(0)
      }
    )
    return () => {
      unlisten.then(f => f())
    }
  }, [])

  // 键盘控制
  useEffect(() => {
    if (!isVisible) return

    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setIsVisible(false)
      } else if (e.key === "ArrowUp") {
        e.preventDefault()
        setSelectedIndex(prev => (prev - 1 + items.length) % items.length)
      } else if (e.key === "ArrowDown") {
        e.preventDefault()
        setSelectedIndex(prev => (prev + 1) % items.length)
      } else if (e.key === "Enter") {
        e.preventDefault()
        if (items[selectedIndex]) {
          handlePasteAndClose(items[selectedIndex])
        }
      }
    }

    window.addEventListener("keydown", handleKeyDown)
    return () => window.removeEventListener("keydown", handleKeyDown)
  }, [isVisible, selectedIndex, items])

  // 鼠标移动追踪
  useEffect(() => {
    if (!isVisible || !pickerRef.current) return

    const handleMouseMove = (e: MouseEvent) => {
      const rect = pickerRef.current!.getBoundingClientRect()
      const items_container = pickerRef.current!.querySelector(
        ".clipboard-items"
      ) as HTMLElement
      if (!items_container) return

      const item_elements = items_container.querySelectorAll(
        ".clipboard-item"
      ) as NodeListOf<HTMLElement>
      let newIndex = selectedIndex

      item_elements.forEach((el, index) => {
        const item_rect = el.getBoundingClientRect()
        if (
          e.clientX >= item_rect.left &&
          e.clientX <= item_rect.right &&
          e.clientY >= item_rect.top &&
          e.clientY <= item_rect.bottom
        ) {
          newIndex = index
        }
      })

      setSelectedIndex(newIndex)
    }

    window.addEventListener("mousemove", handleMouseMove)
    return () => window.removeEventListener("mousemove", handleMouseMove)
  }, [isVisible, selectedIndex])

  // 点击选项时自动粘贴
  const handlePasteAndClose = async (item: ClipboardItem) => {
    try {
      // 写入系统剪切板
      if (item.type === "image") await copyHistoryImage(item.id)
      else {
        await invoke("set_clipboard_text", { text: item.content })
      }
      // 延迟后模拟粘贴快捷键
      setTimeout(async () => {
        await invoke("simulate_paste")
      }, 50)
      setIsVisible(false)
    } catch (error) {
      console.error("Failed to paste:", error)
    }
  }

  const handleClickOutside = useCallback(
    (e: MouseEvent) => {
      if (
        pickerRef.current &&
        !pickerRef.current.contains(e.target as Node)
      ) {
        setIsVisible(false)
      }
    },
    []
  )

  useEffect(() => {
    if (isVisible) {
      document.addEventListener("click", handleClickOutside)
      return () => document.removeEventListener("click", handleClickOutside)
    }
  }, [isVisible, handleClickOutside])

  const formatTimeAgo = (date: Date): string => {
    const diff = Date.now() - date.getTime()
    const m = Math.floor(diff / 60000)
    const h = Math.floor(diff / 3600000)
    if (m < 1) return "刚刚"
    if (m < 60) return `${m}分钟前`
    if (h < 24) return `${h}小时前`
    return date.toLocaleDateString("zh-CN")
  }

  return (
    <AnimatePresence>
      {isVisible && (
        <motion.div
          ref={pickerRef}
          initial={{ opacity: 0, scale: 0.95 }}
          animate={{ opacity: 1, scale: 1 }}
          exit={{ opacity: 0, scale: 0.95 }}
          transition={{ duration: 0.15 }}
          className="fixed z-[9999]"
          style={{
            left: `${mousePos.x}px`,
            top: `${mousePos.y}px`,
            transform: "translate(-50%, -50%)",
          }}
        >
          <div className="bg-background/95 backdrop-blur-md border border-border/50 rounded-xl shadow-2xl overflow-hidden w-80">
            {/* 标题栏 */}
            <div className="flex items-center justify-between px-4 py-2 border-b border-border/30">
              <span className="text-xs font-medium text-muted-foreground">
                快捷剪切板 ({items.length})
              </span>
              <button
                onClick={() => setIsVisible(false)}
                className="text-muted-foreground hover:text-foreground transition-colors"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>

            {/* 剪切板列表 */}
            <div className="clipboard-items max-h-80 overflow-y-auto">
              {items.length === 0 ? (
                <div className="flex flex-col items-center justify-center py-8 text-muted-foreground">
                  <Copy className="h-8 w-8 opacity-20 mb-2" />
                  <span className="text-xs">暂无剪切板历史</span>
                </div>
              ) : (
                items.map((item, index) => (
                  <motion.div
                    key={item.id}
                    initial={{ opacity: 0, x: -10 }}
                    animate={{ opacity: 1, x: 0 }}
                    transition={{ delay: index * 0.02 }}
                    className={`clipboard-item px-4 py-2.5 cursor-pointer transition-all border-l-2 ${
                      selectedIndex === index
                        ? "bg-primary/10 border-l-primary"
                        : "border-l-transparent hover:bg-secondary/50"
                    }`}
                    onClick={() => handlePasteAndClose(item)}
                    onMouseEnter={() => setSelectedIndex(index)}
                  >
                    <div className="flex items-center justify-between gap-2 mb-1">
                      <div className="flex items-center gap-1.5 min-w-0">
                        <div className="h-1.5 w-1.5 rounded-full bg-primary/60 flex-shrink-0" />
                        <p className="text-sm text-foreground/85 truncate flex-1">
                          {item.type === "image"
                            ? "[图片]"
                            : item.content.slice(0, 40)}
                        </p>
                      </div>
                      {item.pinned && (
                        <Pin className="h-3 w-3 text-primary flex-shrink-0" />
                      )}
                    </div>
                    <div className="flex items-center gap-1 text-[10px] text-muted-foreground">
                      <Clock className="h-2.5 w-2.5" />
                      {formatTimeAgo(item.timestamp)}
                    </div>
                  </motion.div>
                ))
              )}
            </div>

            {/* 底部提示 */}
            {items.length > 0 && (
              <div className="px-4 py-1.5 border-t border-border/30 bg-secondary/20 text-[10px] text-muted-foreground">
                <span>↑↓ 选择 · Enter 粘贴 · Esc 关闭</span>
              </div>
            )}
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  )
}
