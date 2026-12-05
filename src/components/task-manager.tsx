
import { useState, useCallback, useMemo, useRef, useEffect } from "react"
import { motion, AnimatePresence } from "framer-motion"
import {
  DndContext,
  closestCenter,
  DragOverlay,
  KeyboardSensor,
  PointerSensor,
  useSensor,
  useSensors,
  DragEndEvent,
  DragOverEvent,
} from "@dnd-kit/core"
import {
  arrayMove,
  SortableContext,
  sortableKeyboardCoordinates,
  verticalListSortingStrategy,
} from "@dnd-kit/sortable"
import { TaskCard, type Task } from "@/components/task-card"
import { CompletedTasks } from "@/components/completed-tasks"
import { loadTasks, saveTask, deleteTaskFromDb, deleteCompletedTasksFromDb, findTaskByTaxId, isTaxTaskDeleted, markTaxTaskDeleted } from "@/lib/db"
import { listen } from "@tauri-apps/api/event"
import { Sparkles, ArrowUpDown, Calendar, CalendarDays, CalendarRange, Plus, Grid3X3, List, AlertTriangle, Zap } from "lucide-react"
import { Button } from "@/components/ui/button"
import { useSettings } from "@/lib/settings-context"
import { getTaxDeadline, getTaxId, getTaxTitle, getAnnualTaxNodes, getAnnualTaxDeadline, type AnnualTaxNode } from "@/services/tax-engine"

type TimeFilter = "today" | "week" | "month"

// 四象限任务卡片：单手柄拖拽 + TaskCard
function QuadrantTaskCard({ task, onToggle, onUpdate, onPostpone, onDelete, isHighlighted, isSelected }: {
  task: Task; onToggle: (id: string) => void; onUpdate: (id: string, u: Partial<Task>) => void
  onPostpone: (id: string, h: number) => void; onDelete?: (id: string) => void
  isHighlighted?: boolean; isSelected?: boolean
}) {
  const startPos = useRef({ x: 0, y: 0 })
  const ghostRef = useRef<HTMLDivElement | null>(null)
  const isDragging = useRef(false)

  const onMouseDown = (e: React.MouseEvent) => {
    if (task.completed) return
    e.stopPropagation()
    e.preventDefault()
    startPos.current = { x: e.clientX, y: e.clientY }
    isDragging.current = false

    const onMove = (ev: MouseEvent) => {
      const dx = ev.clientX - startPos.current.x
      const dy = ev.clientY - startPos.current.y
      if (!isDragging.current && Math.abs(dx) < 5 && Math.abs(dy) < 5) return
      // 进入拖拽模式
      if (!isDragging.current) {
        isDragging.current = true
        const ghost = document.createElement("div")
        ghost.className = "fixed z-[9999] bg-card border border-border rounded-xl px-2.5 py-2 shadow-2xl opacity-90 pointer-events-none text-xs"
        ghost.textContent = task.title; ghost.style.width = "120px"
        ghost.style.left = `${ev.clientX - 60}px`; ghost.style.top = `${ev.clientY - 15}px`
        document.body.appendChild(ghost); ghostRef.current = ghost
      }
      if (ghostRef.current) {
        ghostRef.current.style.left = `${ev.clientX - 60}px`; ghostRef.current.style.top = `${ev.clientY - 15}px`
      }
      document.querySelectorAll("[data-quadrant]").forEach(el => {
        (el as HTMLElement).style.outline = "none"; (el as HTMLElement).style.background = ""
      })
      const q = (ev.target as HTMLElement)?.closest("[data-quadrant]") as HTMLElement | null
      if (q) { q.style.outline = "2px solid rgba(255,255,255,0.3)"; q.style.outlineOffset = "-2px"; q.style.background = "rgba(255,255,255,0.05)" }
    }
    const onUp = (ev: MouseEvent) => {
      document.removeEventListener("mousemove", onMove); document.removeEventListener("mouseup", onUp)
      if (ghostRef.current) { document.body.removeChild(ghostRef.current); ghostRef.current = null }
      document.querySelectorAll("[data-quadrant]").forEach(el => {
        (el as HTMLElement).style.outline = "none"; (el as HTMLElement).style.background = ""
      })
      if (isDragging.current) {
        const q = (ev.target as HTMLElement)?.closest("[data-quadrant]") as HTMLElement | null
        if (q) {
          const imp = q.dataset.important === "true"; const urg = q.dataset.urgent === "true"
          onUpdate(task.id, { isImportant: imp, isUrgent: urg })
        }
      }
    }
    document.addEventListener("mousemove", onMove); document.addEventListener("mouseup", onUp)
  }

  return (
    <div className="flex items-start gap-0 group/qcard"
      onMouseDown={onMouseDown} title="拖拽移入目标象限">
      <div className="flex-1 min-w-0">
        <TaskCard task={task} onToggle={onToggle} onUpdate={onUpdate}
          onPostpone={onPostpone} onDelete={onDelete}
          isHighlighted={isHighlighted} isSelected={isSelected} compact />
      </div>
    </div>
  )
}

function getDefaultDeadline(filter: TimeFilter): Date {
  const now = new Date()
  const deadline = new Date()
  switch (filter) {
    case "today":
      deadline.setHours(23, 59, 59, 999)
      break
    case "week": {
      const dayOfWeek = now.getDay()
      const daysUntilSunday = dayOfWeek === 0 ? 0 : 7 - dayOfWeek
      deadline.setDate(now.getDate() + daysUntilSunday)
      deadline.setHours(23, 59, 59, 999)
      break
    }
    case "month":
      deadline.setMonth(deadline.getMonth() + 1, 0)
      deadline.setHours(23, 59, 59, 999)
      break
  }
  return deadline
}

// 中文数字 → 阿拉伯数字
const cnNumMap: Record<string, string> = {
  '零': '0', '一': '1', '二': '2', '两': '2', '三': '3', '四': '4',
  '五': '5', '六': '6', '七': '7', '八': '8', '九': '9',
}
function toArabic(s: string): string {
  s = s.replace(/十([零一二两三四五六七八九])/g, (_, c) => '1' + (cnNumMap[c] || c))
  s = s.replace(/([一二两三四五六七八九])十([零一二两三四五六七八九])/g, (_, a, b) => (cnNumMap[a] || a) + (cnNumMap[b] || b))
  s = s.replace(/([一二两三四五六七八九])十/g, (_, a) => cnNumMap[a] + '0')
  s = s.replace(/(^|[^0-9])十/g, '$110')
  s = s.replace(/[零一二两三四五六七八九]/g, (c) => cnNumMap[c] || c)
  s = s.replace(/半/g, '30分')
  return s
}

function parseTimeFromTitle(title: string): { deadline: Date; cleanTitle: string } | null {
  const now = new Date()
  const dayMap: Record<string, number> = { '一': 1, '二': 2, '三': 3, '四': 4, '五': 5, '六': 6, '日': 0, '天': 0 }

  const periodMap: Record<string, (h: number) => number> = {
    '凌晨': (h) => h, '早上': (h) => h, '上午': (h) => h,
    '中午': (h) => h < 12 ? h + 12 : h,
    '下午': (h) => h < 12 ? h + 12 : h,
    '晚上': (h) => h < 12 ? h + 12 : h,
    '深夜': (h) => h,
  }

  const processHour = (hour: number, period?: string): number => {
    if (!period) {
      if (hour < now.getHours() && hour < 12) return hour + 12
      return hour
    }
    return periodMap[period]?.(hour) ?? hour
  }

  // 通用数字模式：同时匹配阿拉伯数字和中文数字
  const anyDigit = '(?:\\d{1,2}|[零一二两三四五六七八九十半]+)'

  const clean = (original: string, patterns: RegExp[]): string => {
    let result = original
    // 第一轮：用精确的 cleanPatterns 处理完整的时间表达式
    for (const p of patterns) result = result.replace(p, '')
    // 第二轮：清理中文数字+点/时（必须有点/时紧跟，避免误删"下周三"的"三"）
    result = result.replace(new RegExp(`[零一二两三四五六七八九十半]+[点时]${anyDigit}?[分]?`, 'g'), '')
    // 第三轮：清理阿拉伯数字+点/时
    result = result.replace(/\d{1,2}[点时]\d{0,2}[分]?/g, '')
    // 第四轮：清理残留的孤立阿拉伯数字（时间碎片如"30"）
    result = result.replace(/(?<![0-9])\d{1,2}(?![0-9月号日])/g, '')
    // 第五轮：清理时段词、日期关键词（但保留周几信息）
    result = result.replace(/凌晨|早上|上午|中午|下午|晚上|深夜|今天|明天|后天/g, '')
    result = result.replace(/下下周[一二三四五六日天]|下周[一二三四五六日天]|本周[一二三四五六日天]/g, '')
    return result.replace(/\s+/g, ' ').trim()
  }

  // 将中文小时数转为数字（用于原始标题匹配）
  const toHourDigit = (s?: string): number | null => {
    if (!s) return null
    const arabic = toArabic(s)
    const n = parseInt(arabic)
    return isNaN(n) ? null : n
  }

  // === 第一阶段：周几模式（在原始标题上匹配） ===
  // 使用字面量正则，同时支持中文数字（两点）和阿拉伯数字（1点）
  const weekPatterns: { pattern: RegExp; handler: (m: RegExpMatchArray) => { deadline: Date; cleanPatterns: RegExp[] } }[] = [
    {
      pattern: /下下周([一二三四五六日天])(凌晨|早上|上午|中午|下午|晚上|深夜)?(\d{1,2}|[一二两三四五六七八九十]+)?[点时]?(\d{1,2}|[一二两三四五六七八九十半]+)?[分]?/,
      handler: (m) => {
        const targetDay = dayMap[m[1]]
        const hour = processHour(toHourDigit(m[3]) ?? 15, m[2])
        const minute = toHourDigit(m[4]) ?? 0
        let daysUntil = targetDay - now.getDay()
        if (daysUntil <= 0) daysUntil += 7
        daysUntil += 7
        const d = new Date(now); d.setDate(d.getDate() + daysUntil)
        return { deadline: new Date(d.getFullYear(), d.getMonth(), d.getDate(), hour, minute), cleanPatterns: [/下下周[一二三四五六日天](凌晨|早上|上午|中午|下午|晚上|深夜)?(\d{1,2}|[一二两三四五六七八九十]+)?[点时]?(\d{1,2}|[一二两三四五六七八九十半]+)?[分]?/] }
      },
    },
    {
      pattern: /下周([一二三四五六日天])(凌晨|早上|上午|中午|下午|晚上|深夜)?(\d{1,2}|[一二两三四五六七八九十]+)?[点时]?(\d{1,2}|[一二两三四五六七八九十半]+)?[分]?/,
      handler: (m) => {
        const targetDay = dayMap[m[1]]
        const hour = processHour(toHourDigit(m[3]) ?? 15, m[2])
        const minute = toHourDigit(m[4]) ?? 0
        let daysUntil = targetDay - now.getDay()
        if (daysUntil <= 0) daysUntil += 7
        const d = new Date(now); d.setDate(d.getDate() + daysUntil)
        return { deadline: new Date(d.getFullYear(), d.getMonth(), d.getDate(), hour, minute), cleanPatterns: [/下周[一二三四五六日天](凌晨|早上|上午|中午|下午|晚上|深夜)?(\d{1,2}|[一二两三四五六七八九十]+)?[点时]?(\d{1,2}|[一二两三四五六七八九十半]+)?[分]?/] }
      },
    },
    {
      pattern: /本周([一二三四五六日天])(凌晨|早上|上午|中午|下午|晚上|深夜)?(\d{1,2}|[一二两三四五六七八九十]+)?[点时]?(\d{1,2}|[一二两三四五六七八九十半]+)?[分]?/,
      handler: (m) => {
        const targetDay = dayMap[m[1]]
        const hour = processHour(toHourDigit(m[3]) ?? 15, m[2])
        const minute = toHourDigit(m[4]) ?? 0
        let daysUntil = targetDay - now.getDay()
        if (daysUntil < 0) daysUntil += 7
        const d = new Date(now); d.setDate(d.getDate() + daysUntil)
        return { deadline: new Date(d.getFullYear(), d.getMonth(), d.getDate(), hour, minute), cleanPatterns: [/本周[一二三四五六日天](凌晨|早上|上午|中午|下午|晚上|深夜)?(\d{1,2}|[一二两三四五六七八九十]+)?[点时]?(\d{1,2}|[一二两三四五六七八九十半]+)?[分]?/] }
      },
    },
    // 简单周几 fallback（无具体时间）
    { pattern: /下下周([一二三四五六日天])/, handler: (m) => {
      const targetDay = dayMap[m[1]]
      let daysUntil = targetDay - now.getDay()
      if (daysUntil <= 0) daysUntil += 7
      daysUntil += 7
      const d = new Date(now); d.setDate(d.getDate() + daysUntil)
      return { deadline: new Date(d.getFullYear(), d.getMonth(), d.getDate(), 23, 59, 59), cleanPatterns: [/下下周[一二三四五六日天]/] }
    }},
    { pattern: /下周([一二三四五六日天])/, handler: (m) => {
      const targetDay = dayMap[m[1]]
      let daysUntil = targetDay - now.getDay()
      if (daysUntil <= 0) daysUntil += 7
      const d = new Date(now); d.setDate(d.getDate() + daysUntil)
      return { deadline: new Date(d.getFullYear(), d.getMonth(), d.getDate(), 23, 59, 59), cleanPatterns: [/下周[一二三四五六日天]/] }
    }},
    { pattern: /本周([一二三四五六日天])/, handler: (m) => {
      const targetDay = dayMap[m[1]]
      let daysUntil = targetDay - now.getDay()
      if (daysUntil < 0) daysUntil += 7
      const d = new Date(now); d.setDate(d.getDate() + daysUntil)
      return { deadline: new Date(d.getFullYear(), d.getMonth(), d.getDate(), 23, 59, 59), cleanPatterns: [/本周[一二三四五六日天]/] }
    }},
  ]

  for (const { pattern, handler } of weekPatterns) {
    const match = title.match(pattern)
    if (match) {
      const result = handler(match)
      const finalTitle = clean(title, result.cleanPatterns)
      if (!isNaN(result.deadline.getTime())) {
        return { deadline: result.deadline, cleanTitle: finalTitle || title }
      }
    }
  }

  // === 第二阶段：时间模式（标准化为阿拉伯数字后匹配） ===
  const normalized = toArabic(title)

  const patterns: { pattern: RegExp; handler: (m: RegExpMatchArray) => { deadline: Date; cleanPatterns: RegExp[] } }[] = [
    // 1. 今天 + 时间
    {
      pattern: /今天(凌晨|早上|上午|中午|下午|晚上|深夜)?(\d{1,2})[点时](\d{1,2})?[分]?/,
      handler: (m) => {
        const hour = processHour(parseInt(m[2]), m[1])
        const minute = m[3] ? parseInt(m[3]) : 0
        return { deadline: new Date(now.getFullYear(), now.getMonth(), now.getDate(), hour, minute), cleanPatterns: [/今天(凌晨|早上|上午|中午|下午|晚上|深夜)?\d{1,2}[点时]\d{0,2}[分]?/] }
      },
    },
    // 5. 明天 + 时间
    {
      pattern: /明天(凌晨|早上|上午|中午|下午|晚上|深夜)?(\d{1,2})[点时](\d{1,2})?[分]?/,
      handler: (m) => {
        const hour = processHour(parseInt(m[2]), m[1])
        const minute = m[3] ? parseInt(m[3]) : 0
        const d = new Date(now); d.setDate(d.getDate() + 1)
        return { deadline: new Date(d.getFullYear(), d.getMonth(), d.getDate(), hour, minute), cleanPatterns: [/明天(凌晨|早上|上午|中午|下午|晚上|深夜)?\d{1,2}[点时]\d{0,2}[分]?/] }
      },
    },
    // 6. 后天 + 时间
    {
      pattern: /后天(凌晨|早上|上午|中午|下午|晚上|深夜)?(\d{1,2})[点时](\d{1,2})?[分]?/,
      handler: (m) => {
        const hour = processHour(parseInt(m[2]), m[1])
        const minute = m[3] ? parseInt(m[3]) : 0
        const d = new Date(now); d.setDate(d.getDate() + 2)
        return { deadline: new Date(d.getFullYear(), d.getMonth(), d.getDate(), hour, minute), cleanPatterns: [/后天(凌晨|早上|上午|中午|下午|晚上|深夜)?\d{1,2}[点时]\d{0,2}[分]?/] }
      },
    },
    // 4. X月X号 + 时间（必须在"时段+时间"和"纯时间"之前）
    {
      pattern: /(\d{1,2})月(\d{1,2})[号日](凌晨|早上|上午|中午|下午|晚上|深夜)?(\d{1,2})?[点时]?(\d{1,2})?[分]?/,
      handler: (m) => {
        const month = parseInt(m[1]) - 1
        const day = parseInt(m[2])
        const hour = processHour(m[4] ? parseInt(m[4]) : 15, m[3])
        const minute = m[5] ? parseInt(m[5]) : 0
        return { deadline: new Date(now.getFullYear(), month, day, hour, minute), cleanPatterns: [/\d{1,2}月\d{1,2}[号日](凌晨|早上|上午|中午|下午|晚上|深夜)?\d{0,2}[点时]?\d{0,2}[分]?/] }
      },
    },
    // 5. 时段 + 时间（无日期前缀）
    {
      pattern: /(凌晨|早上|上午|中午|下午|晚上|深夜)(\d{1,2})[点时](\d{1,2})?[分]?/,
      handler: (m) => {
        const hour = processHour(parseInt(m[2]), m[1])
        const minute = m[3] ? parseInt(m[3]) : 0
        return { deadline: new Date(now.getFullYear(), now.getMonth(), now.getDate(), hour, minute), cleanPatterns: [/(凌晨|早上|上午|中午|下午|晚上|深夜)\d{1,2}[点时]\d{0,2}[分]?/] }
      },
    },
    // 6. 纯时间
    {
      pattern: /(\d{1,2})[点时](\d{1,2})?[分]?/,
      handler: (m) => {
        const hour = processHour(parseInt(m[1]))
        const minute = m[2] ? parseInt(m[2]) : 0
        return { deadline: new Date(now.getFullYear(), now.getMonth(), now.getDate(), hour, minute), cleanPatterns: [/\d{1,2}[点时]\d{0,2}[分]?/] }
      },
    },
    // 7. 今天/明天/后天（无具体时间）
    { pattern: /今天/, handler: () => ({ deadline: new Date(now.getFullYear(), now.getMonth(), now.getDate(), 23, 59, 59), cleanPatterns: [/今天/] }) },
    { pattern: /明天/, handler: () => { const d = new Date(now); d.setDate(d.getDate() + 1); return { deadline: new Date(d.getFullYear(), d.getMonth(), d.getDate(), 23, 59, 59), cleanPatterns: [/明天/] } } },
    { pattern: /后天/, handler: () => { const d = new Date(now); d.setDate(d.getDate() + 2); return { deadline: new Date(d.getFullYear(), d.getMonth(), d.getDate(), 23, 59, 59), cleanPatterns: [/后天/] } } },
    // 8. X月X号（无时间，fallback）
    {
      pattern: /(\d{1,2})月(\d{1,2})[号日]/,
      handler: (m) => {
        return { deadline: new Date(now.getFullYear(), parseInt(m[1]) - 1, parseInt(m[2]), 23, 59, 59), cleanPatterns: [/\d{1,2}月\d{1,2}[号日]/] }
      },
    },
  ]

  for (const { pattern, handler } of patterns) {
    const match = normalized.match(pattern)
    if (match) {
      const result = handler(match)
      const finalTitle = clean(title, result.cleanPatterns)
      if (!isNaN(result.deadline.getTime())) {
        return { deadline: result.deadline, cleanTitle: finalTitle || title }
      }
    }
  }
  return null
}

export default function TaskManager() {
  const [tasks, setTasks] = useState<Task[]>([])
  const [dbLoaded, setDbLoaded] = useState(false)
  const [isManualSort, setIsManualSort] = useState(false)
  const [draggedId, setDraggedId] = useState<string | null>(null)
  const [overId, setOverId] = useState<string | null>(null)
  const [timeFilter, setTimeFilter] = useState<TimeFilter>("today")
  const [highlightedTaskId, setHighlightedTaskId] = useState<string | null>(null)
  const [selectedTaskId, setSelectedTaskId] = useState<string | null>(null)
  const quickInputRef = useRef<HTMLTextAreaElement>(null)
  const taskListRef = useRef<HTMLDivElement>(null)
  const [viewMode, setViewMode] = useState<"list" | "quadrant">("list")
  const [quickImportant, setQuickImportant] = useState(false)
  const [quickUrgent, setQuickUrgent] = useState(false)
  const { viewModePreference, setViewMode: persistViewMode, taxAutoReminder, globalDefaultTaxLinks } = useSettings()

  // 恢复视图偏好
  useEffect(() => {
    const pref = viewModePreference[timeFilter]
    if (timeFilter === "today") { setViewMode("list"); return }
    setViewMode(pref || "quadrant")
  }, [timeFilter])

  // 税务自动提醒引擎（月度 + 年度大征期）
  useEffect(() => {
    if (!dbLoaded || !taxAutoReminder) return
    const now = new Date()
    const year = now.getFullYear()
    const month = now.getMonth() + 1

    // 月度常规申报
    const taxId = getTaxId(year, month)
    Promise.all([findTaskByTaxId(taxId), isTaxTaskDeleted(taxId)]).then(async ([existing, deleted]) => {
      if (deleted) return
      const deadline = await getTaxDeadline(year, month)
      if (existing) {
        if (existing.deadline && Math.abs(existing.deadline.getTime() - deadline.getTime()) > 60000) {
          const updated = { ...existing, deadline }
          await saveTask(updated)
          setTasks(prev => prev.map(t => t.id === existing.id ? updated : t))
        }
        return
      }
      const task: Task = {
        id: Date.now().toString(), title: getTaxTitle(month), deadline, completed: false,
        category: "work", isImportant: true, isUrgent: true, isTaxTask: true, taxId, createdAt: new Date(),
        links: globalDefaultTaxLinks,
      }
      await saveTask(task)
      setTasks(prev => prev.some(t => t.id === task.id) ? prev : [task, ...prev])
    }).catch(() => {})

    // 年度大征期专项节点（独立并行）
    const annualNodes = getAnnualTaxNodes(year, month)
    for (const node of annualNodes) {
      const nodeKey = node.uniqueKey
      Promise.all([findTaskByTaxId(nodeKey), isTaxTaskDeleted(nodeKey)]).then(async ([existing, deleted]) => {
        if (existing || deleted) return
        const dl = getAnnualTaxDeadline(year, month, node)
        const task: Task = {
          id: Date.now().toString() + Math.random().toString(36).slice(2, 7),
          title: node.title, deadline: dl, completed: false,
          category: "work", isImportant: true, isUrgent: true, isTaxTask: true, taxId: nodeKey, createdAt: new Date(),
          links: globalDefaultTaxLinks,
        }
        await saveTask(task)
        setTasks(prev => prev.some(t => t.id === task.id) ? prev : [task, ...prev])
      }).catch(() => {})
    }
  }, [dbLoaded, taxAutoReminder])

  // 从数据库加载
  useEffect(() => {
    let cancelled = false
    const timer = window.setTimeout(() => {
      loadTasks().then(data => {
        if (cancelled) return
        setTasks(data)
        setDbLoaded(true)
      }).catch((e) => {
        console.error("DB load failed:", e)
        if (!cancelled) setDbLoaded(true)
      })
    }, 0)
    return () => {
      cancelled = true
      window.clearTimeout(timer)
    }
  }, [])

  // Other windows may create a task while this page is open.
  useEffect(() => {
    const unlisten = listen("tasks-changed", () => { loadTasks().then(setTasks).catch(console.error) })
    return () => { unlisten.then(f => f()) }
  }, [])
  useEffect(() => {
    const id = sessionStorage.getItem("view-todo-task")
    if (!id) return
    sessionStorage.removeItem("view-todo-task")
    setHighlightedTaskId(id)
  }, [])
  useEffect(() => {
    if (!highlightedTaskId || !tasks.some(task => task.id === highlightedTaskId)) return
    const timer = window.setTimeout(() => document.getElementById(`task-${highlightedTaskId}`)?.scrollIntoView({ behavior: "smooth", block: "center" }), 120)
    return () => window.clearTimeout(timer)
  }, [highlightedTaskId, tasks])

  const sensors = useSensors(
    useSensor(PointerSensor, {
      activationConstraint: {
        distance: 8,
      },
    }),
    useSensor(KeyboardSensor, {
      coordinateGetter: sortableKeyboardCoordinates,
    })
  )

  // 获取时间范围的结束时间
  const getTimeRangeEnd = useCallback((filter: TimeFilter): Date => {
    const now = new Date()
    const end = new Date(now)
    
    switch (filter) {
      case "today":
        end.setHours(23, 59, 59, 999)
        break
      case "week":
        const daysUntilSunday = 7 - now.getDay()
        end.setDate(now.getDate() + daysUntilSunday)
        end.setHours(23, 59, 59, 999)
        break
      case "month":
        end.setMonth(end.getMonth() + 1, 0)
        end.setHours(23, 59, 59, 999)
        break
    }
    return end
  }, [])

  // 按截止时间排序（默认）或保持手动顺序，并根据时间筛选
  const sortedTasks = useMemo(() => {
    const pending = tasks.filter((t) => !t.completed)
    const timeRangeEnd = getTimeRangeEnd(timeFilter)
    const now = new Date()

    let filtered = pending.filter((t) => {
      if (timeFilter === "today") {
        const todayEnd = new Date()
        todayEnd.setHours(23, 59, 59, 999)
        return t.id === highlightedTaskId || !t.deadline || t.deadline <= todayEnd
      }
      return t.id === highlightedTaskId || !t.deadline || t.deadline <= timeRangeEnd || t.deadline < now
    })

    if (isManualSort) {
      return filtered
    }
    return [...filtered].sort((a, b) => (a.deadline?.getTime() ?? Infinity) - (b.deadline?.getTime() ?? Infinity))
  }, [tasks, isManualSort, timeFilter, getTimeRangeEnd, highlightedTaskId])

  // 四象限分组
  const quadrantGroups = useMemo(() => {
    const pending = sortedTasks
    return {
      q1: pending.filter(t => t.isImportant && t.isUrgent),    // 重要且紧急
      q2: pending.filter(t => t.isImportant && !t.isUrgent),   // 重要不紧急
      q3: pending.filter(t => !t.isImportant && t.isUrgent),   // 紧急不重要
      q4: pending.filter(t => !t.isImportant && !t.isUrgent),  // 不重要不紧急
    }
  }, [sortedTasks])

  const completedTasks = tasks.filter((t) => t.completed)

  const handleToggle = useCallback((id: string) => {
    const task = tasks.find(t => t.id === id)
    if (!task) return
    const updated = { ...task, completed: !task.completed }
    setTasks(prev => prev.map(t => t.id === id ? updated : t))
    saveTask(updated).catch(console.error)
  }, [tasks])

  const handleUpdate = useCallback((id: string, updates: Partial<Task>) => {
    const task = tasks.find(t => t.id === id)
    if (!task) return
    const updated = { ...task, ...updates }
    setTasks(prev => prev.map(t => t.id === id ? updated : t))
    saveTask(updated).catch(console.error)
  }, [tasks])

  const handlePostpone = useCallback((id: string, hours: number) => {
    const task = tasks.find(t => t.id === id)
    if (!task) return
    const newDeadline = task.deadline ? new Date(task.deadline) : new Date()
    newDeadline.setHours(newDeadline.getHours() + hours)
    const updated = { ...task, deadline: newDeadline, deadlineDateOnly: false }
    setTasks(prev => prev.map(t => t.id === id ? updated : t))
    saveTask(updated).catch(console.error)
  }, [tasks])

  const handleDelete = useCallback((id: string) => {
    const task = tasks.find(t => t.id === id)
    if (task?.isTaxTask && task.taxId) {
      markTaxTaskDeleted(task.taxId).catch(() => {})
    }
    setTasks((prev) => prev.filter((t) => t.id !== id))
    deleteTaskFromDb(id).catch(() => {})
  }, [tasks])

  const handleDeleteCompleted = useCallback(async (ids: string[]) => {
    try {
      await deleteCompletedTasksFromDb(ids)
    } finally {
      setTasks(await loadTasks())
    }
  }, [])

  const handleAddTask = useCallback((newTask: Omit<Task, "id" | "completed">) => {
    const task: Task = {
      ...newTask,
      id: Date.now().toString(),
      completed: false,
    }
    setTasks((prev) => [task, ...prev])
    saveTask(task).catch(console.error)
  }, [])

  const handleQuickAdd = useCallback(() => {
    const textarea = quickInputRef.current
    if (!textarea) return
    const content = textarea.value.trim()
    if (!content) return

    const lines = content.split('\n')
    const title = lines[0].trim()
    const description = lines.length > 1 ? lines.slice(1).join('\n').trim() : undefined

    if (!title) return

    const parsed = parseTimeFromTitle(title)
    const deadline = parsed ? parsed.deadline : getDefaultDeadline(timeFilter)
    const finalTitle = parsed?.cleanTitle || title

    const task: Task = {
      id: Date.now().toString(),
      title: finalTitle,
      description,
      deadline,
      completed: false,
      category: "general",
      isImportant: quickImportant,
      isUrgent: quickUrgent,
      createdAt: new Date(),
    }
    setTasks((prev) => [task, ...prev])
    saveTask(task).catch(console.error)
    textarea.value = ""
    textarea.style.height = 'auto'

    // 创建任务后自动聚焦输入框
    textarea.focus()
    
    // 高亮新任务并滚动到位置
    setHighlightedTaskId(task.id)
    setTimeout(() => {
      const taskElement = document.getElementById(`task-${task.id}`)
      if (taskElement) {
        taskElement.scrollIntoView({ behavior: 'smooth', block: 'center' })
      }
      // 1秒后取消高亮
      setTimeout(() => setHighlightedTaskId(null), 1000)
    }, 100)
  }, [timeFilter])

  const handleDragStart = (event: { active: { id: string | number } }) => {
    setDraggedId(String(event.active.id))
  }

  const handleDragOver = useCallback((event: DragOverEvent) => {
    setOverId(event.over?.id as string || null)
  }, [])

  const handleDragEnd = (event: DragEndEvent) => {
    setDraggedId(null)
    setOverId(null)
    const { active, over } = event

    if (over && active.id !== over.id) {
      setIsManualSort(true)
      setTasks((prev) => {
        const pendingTasks = prev.filter((t) => !t.completed)
        const completedTasks = prev.filter((t) => t.completed)

        const oldIndex = pendingTasks.findIndex((t) => t.id === active.id)
        const newIndex = pendingTasks.findIndex((t) => t.id === over.id)

        const newPending = arrayMove(pendingTasks, oldIndex, newIndex)
        return [...newPending, ...completedTasks]
      })
    }
  }

  const toggleSortMode = () => {
    setIsManualSort((prev) => !prev)
  }

  useEffect(() => { quickInputRef.current?.focus() }, [])

  // 保持快捷键使用当前任务状态，删除时同步写入数据库。
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      // Ctrl+N 聚焦输入框
      if ((e.ctrlKey || e.metaKey) && e.key === 'n') {
        e.preventDefault()
        quickInputRef.current?.focus()
        setSelectedTaskId(null)
        return
      }
      
      // Escape 取消选择
      if (e.key === 'Escape') {
        quickInputRef.current?.blur()
        setSelectedTaskId(null)
        return
      }
      
      // 输入区和弹窗中的按键不应触发任务操作。
      if ((e.target as HTMLElement)?.closest('input, textarea, [contenteditable="true"], [role="dialog"], [role="alertdialog"]')) {
        return
      }
      
      // 键盘导航
      if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
        e.preventDefault()
        const currentIndex = selectedTaskId ? sortedTasks.findIndex(t => t.id === selectedTaskId) : -1
        
        if (e.key === 'ArrowUp') {
          const newIndex = currentIndex <= 0 ? sortedTasks.length - 1 : currentIndex - 1
          setSelectedTaskId(sortedTasks[newIndex]?.id || null)
        } else {
          const newIndex = currentIndex >= sortedTasks.length - 1 ? 0 : currentIndex + 1
          setSelectedTaskId(sortedTasks[newIndex]?.id || null)
        }
        return
      }
      
      // Enter 编辑选中任务
      if (e.key === 'Enter' && selectedTaskId) {
        e.preventDefault()
        const taskElement = document.getElementById(`task-${selectedTaskId}`)
        if (taskElement) {
          taskElement.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))
        }
        return
      }
      
      // Delete 删除选中任务
      if ((e.key === 'Delete' || e.key === 'Backspace') && selectedTaskId) {
        e.preventDefault()
        handleDelete(selectedTaskId)
        const currentIndex = sortedTasks.findIndex(t => t.id === selectedTaskId)
        setSelectedTaskId(sortedTasks[currentIndex + 1]?.id || sortedTasks[currentIndex - 1]?.id || null)
        return
      }
      
      // Space 切换完成状态
      if (e.key === ' ' && selectedTaskId) {
        e.preventDefault()
        handleToggle(selectedTaskId)
        return
      }
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [selectedTaskId, sortedTasks, handleToggle, handleDelete])

  return (
    <div className="space-y-6">
      {/* 时间筛选标签 */}
      <div className="inline-flex items-center gap-1 rounded-xl bg-secondary/50 p-1 border border-border/50">
          <Button
            variant={timeFilter === "today" ? "default" : "ghost"}
            size="sm"
            onClick={() => setTimeFilter("today")}
            className={`gap-1.5 rounded-lg ${
              timeFilter === "today" 
                ? "bg-primary text-primary-foreground shadow-sm" 
                : "text-muted-foreground hover:text-foreground"
            }`}
          >
            <Calendar className="h-4 w-4" />
            今日
          </Button>
          <Button
            variant={timeFilter === "week" ? "default" : "ghost"}
            size="sm"
            onClick={() => setTimeFilter("week")}
            className={`gap-1.5 rounded-lg ${
              timeFilter === "week" 
                ? "bg-primary text-primary-foreground shadow-sm" 
                : "text-muted-foreground hover:text-foreground"
            }`}
          >
            <CalendarDays className="h-4 w-4" />
            本周
          </Button>
          <Button
            variant={timeFilter === "month" ? "default" : "ghost"}
            size="sm"
            onClick={() => setTimeFilter("month")}
            className={`gap-1.5 rounded-lg ${
              timeFilter === "month" 
                ? "bg-primary text-primary-foreground shadow-sm" 
                : "text-muted-foreground hover:text-foreground"
            }`}
          >
            <CalendarRange className="h-4 w-4" />
            本月
          </Button>
        </div>

      {/* 待处理任务列表 / 四象限 */}
      <div>
        <div className="mb-4 flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Sparkles className="h-4 w-4 text-primary" />
            <h2 className="text-sm font-semibold tracking-tight text-foreground">
              待处理任务
            </h2>
          </div>
          <div className="flex items-center gap-1">
            {timeFilter !== "today" && (
              <Button variant="ghost" size="icon" className="h-7 w-7"
                onClick={() => { const m = viewMode === "list" ? "quadrant" : "list"; setViewMode(m); persistViewMode(timeFilter, m) }}
                title={viewMode === "list" ? "四象限视图" : "列表视图"}>
                {viewMode === "list" ? <Grid3X3 className="h-3.5 w-3.5" /> : <List className="h-3.5 w-3.5" />}
              </Button>
            )}
            <Button variant="ghost" size="sm" onClick={toggleSortMode}
              className="gap-1.5 text-xs text-muted-foreground hover:text-foreground">
              <ArrowUpDown className="h-3.5 w-3.5" />
              {isManualSort ? "手动排序" : "按时间排序"}
            </Button>
          </div>
        </div>

        {/* 四象限视图 (week/month) */}
        {viewMode === "quadrant" && timeFilter !== "today" ? (
          <div className="grid grid-cols-2 gap-2.5 h-[calc(100vh-230px)]">
            {([
              { key: "q1", label: "重要且紧急", sub: "立即处理", color: "bg-red-500", tasks: quadrantGroups.q1, isImp: true, isUrg: true },
              { key: "q2", label: "重要不紧急", sub: "计划安排", color: "bg-orange-400", tasks: quadrantGroups.q2, isImp: true, isUrg: false },
              { key: "q3", label: "紧急不重要", sub: "委派他人", color: "bg-blue-500", tasks: quadrantGroups.q3, isImp: false, isUrg: true },
              { key: "q4", label: "不重要不紧急", sub: "稍后再说", color: "bg-muted-foreground/30", tasks: quadrantGroups.q4, isImp: false, isUrg: false },
            ] as const).map(q => (
              <div key={q.key}
                data-quadrant="true"
                data-important={q.isImp ? "true" : "false"}
                data-urgent={q.isUrg ? "true" : "false"}
                className="bg-white/5 border border-white/10 rounded-2xl p-2.5 flex flex-col overflow-hidden group/q">
                <div className="flex items-center gap-1.5 mb-2 shrink-0">
                  <span className={`h-1.5 w-1.5 rounded-full ${q.color}`} />
                  <span className="text-[11px] font-medium text-slate-400">{q.label}</span>
                  <span className="text-[10px] text-muted-foreground/50 ml-auto">{q.tasks.length}</span>
                </div>
                <div className="flex-1 overflow-y-auto space-y-1.5 pr-0.5 quadrant-scroll">
                  {q.tasks.length > 0 ? q.tasks.map(task => (
                    <QuadrantTaskCard key={task.id} task={task}
                      onToggle={handleToggle} onUpdate={handleUpdate}
                      onPostpone={handlePostpone} onDelete={handleDelete}
                      isHighlighted={highlightedTaskId === task.id}
                      isSelected={selectedTaskId === task.id} />
                  )) : (
                    <div className="flex items-center justify-center h-full text-[10px] text-muted-foreground/40">{q.sub}</div>
                  )}
                </div>
              </div>
            ))}
          </div>
        ) : (
          /* 列表视图 (today / manual toggle) */
          <DndContext sensors={sensors} collisionDetection={closestCenter}
            onDragStart={handleDragStart} onDragOver={handleDragOver} onDragEnd={handleDragEnd}>
            <SortableContext items={sortedTasks.map(t => t.id)} strategy={verticalListSortingStrategy}>
              <div className="space-y-2.5" ref={taskListRef}>
                <AnimatePresence mode="popLayout">
                  {sortedTasks.length > 0 ? (
                    sortedTasks.map((task, index) => (
                      <div key={task.id}>
                      {!task.deadline && (index === 0 || sortedTasks[index - 1].deadline) && <div className="px-1 pt-3 pb-1 text-[11px] text-muted-foreground">未设期限</div>}
                      <TaskCard task={task} onToggle={handleToggle} onUpdate={handleUpdate}
                        onPostpone={handlePostpone} isDragging={draggedId === task.id}
                        isOver={overId === task.id} isHighlighted={highlightedTaskId === task.id}
                        isSelected={selectedTaskId === task.id} onDelete={handleDelete} />
                      </div>
                    ))
                  ) : (
                    <div className="rounded-xl border border-border/50 bg-card/50 p-8 text-center backdrop-blur-sm">
                      <p className="text-sm text-muted-foreground">暂无任务</p>
                      <p className="text-xs text-muted-foreground/50 mt-1">按 Ctrl+N 添加</p>
                    </div>
                  )}
                </AnimatePresence>
              </div>
            </SortableContext>
            <DragOverlay>
              {draggedId ? (
                <div className="rounded-xl bg-card p-3 shadow-2xl opacity-90">
                  <div className="flex items-center gap-2">
                    <div className="h-5 w-5 rounded-full border-2 border-muted-foreground/30" />
                    <span className="text-sm font-medium">{sortedTasks.find(t => t.id === draggedId)?.title}</span>
                  </div>
                </div>
              ) : null}
            </DragOverlay>
          </DndContext>
        )}

        {/* 快速添加任务输入框 */}
        <div className="mt-2">
          <div className="flex items-start gap-2 rounded-xl border border-dashed border-border/50 bg-card/30 px-3 py-2 transition-colors hover:border-border/80 hover:bg-card/50">
            <Plus className="h-4 w-4 text-muted-foreground/50 shrink-0 mt-0.5" />
            <textarea ref={quickInputRef}
              placeholder="添加新任务，Enter 确认 · Ctrl+Enter 换行"
              className="flex-1 bg-transparent text-sm text-foreground placeholder:text-muted-foreground/50 focus:outline-none resize-none min-h-[24px] max-h-[120px] overflow-y-auto"
              rows={1}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  if (e.ctrlKey || e.metaKey) {
                    e.preventDefault()
                    const ta = e.target as HTMLTextAreaElement
                    const start = ta.selectionStart; const v = ta.value
                    ta.value = v.substring(0, start) + '\n' + v.substring(ta.selectionEnd)
                    ta.selectionStart = ta.selectionEnd = start + 1
                    ta.style.height = 'auto'; ta.style.height = Math.min(ta.scrollHeight, 120) + 'px'
                  } else { e.preventDefault(); handleQuickAdd() }
                }
              }}
              onInput={(e) => {
                const ta = e.target as HTMLTextAreaElement
                ta.style.height = 'auto'; ta.style.height = Math.min(ta.scrollHeight, 120) + 'px'
              }} />
            {/* 象限快捷开关 */}
            <div className="flex items-center gap-0.5 shrink-0">
              <button type="button"
                onClick={() => setQuickImportant(!quickImportant)}
                className={`h-6 w-6 rounded-md flex items-center justify-center transition-colors ${quickImportant ? "bg-red-500/20 text-red-500" : "text-muted-foreground/30 hover:text-muted-foreground"}`}
                title="重要">
                <AlertTriangle className="h-3.5 w-3.5" />
              </button>
              <button type="button"
                onClick={() => setQuickUrgent(!quickUrgent)}
                className={`h-6 w-6 rounded-md flex items-center justify-center transition-colors ${quickUrgent ? "bg-blue-500/20 text-blue-500" : "text-muted-foreground/30 hover:text-muted-foreground"}`}
                title="紧急">
                <Zap className="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        </div>
      </div>

      {/* 已完成任务折叠区 */}
      <CompletedTasks tasks={completedTasks} onToggle={handleToggle} onDelete={handleDeleteCompleted} />

      {/* 任务统计信息 */}
      <div className="text-center text-xs text-muted-foreground/50 pt-2">
        {(() => {
          const filtered = sortedTasks
          const filteredCompleted = completedTasks.filter((t) => {
            if (timeFilter === "today") {
              const todayEnd = new Date()
              todayEnd.setHours(23, 59, 59, 999)
              return !t.deadline || t.deadline <= todayEnd
            }
            const timeRangeEnd = getTimeRangeEnd(timeFilter)
            const now = new Date()
            return !t.deadline || t.deadline <= timeRangeEnd || t.deadline < now
          })
          const pending = filtered.length
          const completed = filteredCompleted.length
          const total = pending + completed
          if (total === 0) return null
          return `共 ${total} 项 · ${pending} 待处理 · ${completed} 已完成`
        })()}
      </div>
    </div>
  )
}
