import { useState, useCallback, useRef, useEffect } from "react"
import { useSortable } from "@dnd-kit/sortable"
import { CSS } from "@dnd-kit/utilities"
import { motion } from "framer-motion"
import { open } from "@tauri-apps/plugin-shell"
import { Checkbox } from "@/components/ui/checkbox"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Label } from "@/components/ui/label"
import { Textarea } from "@/components/ui/textarea"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuTrigger,
} from "@/components/ui/context-menu"
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover"
import {
  Link as LinkIcon,
  ExternalLink,
  ChevronDown,
  GripVertical,
  AlarmClock,
  Image as ImageIcon,
  Clipboard,
  Bell,
  X,
} from "lucide-react"
import { cn } from "@/lib/utils"

export interface Task {
  id: string
  title: string
  description?: string
  deadline: Date
  completed: boolean
  category: "work" | "life" | "study" | "general"
  links?: { title: string; url: string }[]
  priority?: "high" | "medium" | "low"
  createdAt?: Date
  images?: string[]
  repeat?: {
    enabled: boolean
    type: "daily" | "weekly" | "monthly" | "yearly"
  }
  reminder?: {
    enabled: boolean
    time: Date
  }
}

interface TaskCardProps {
  task: Task
  onToggle: (id: string) => void
  onUpdate: (id: string, updates: Partial<Task>) => void
  onPostpone: (id: string, hours: number) => void
  onDelete?: (id: string) => void
  isDragging?: boolean
  isOver?: boolean
  isHighlighted?: boolean
  isSelected?: boolean
}

function getTimeRemaining(deadline: Date): {
  text: string
  preciseText: string
  status: "overdue" | "urgent" | "temporary" | "normal"
  progress: number
} {
  const now = new Date()
  const diff = deadline.getTime() - now.getTime()
  const hours = Math.floor(diff / (1000 * 60 * 60))
  const minutes = Math.floor((diff % (1000 * 60 * 60)) / (1000 * 60))
  const totalMinutes = diff / (1000 * 60)

  const formatPreciseTime = (date: Date): string => {
    const today = new Date()
    const tomorrow = new Date(today)
    tomorrow.setDate(tomorrow.getDate() + 1)
    const dayAfter = new Date(today)
    dayAfter.setDate(dayAfter.getDate() + 2)

    const isToday = date.toDateString() === today.toDateString()
    const isTomorrow = date.toDateString() === tomorrow.toDateString()
    const isDayAfter = date.toDateString() === dayAfter.toDateString()

    const timeStr = date.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" })
    const weekNames = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"]

    if (isToday) return `今天 ${timeStr}`
    if (isTomorrow) return `明天 ${timeStr}`
    if (isDayAfter) return `后天 ${timeStr}`

    // 计算本周日和下周日的日期
    const thisSunday = new Date(today)
    thisSunday.setDate(today.getDate() + (7 - today.getDay()))
    thisSunday.setHours(23, 59, 59, 999)

    const nextSunday = new Date(thisSunday)
    nextSunday.setDate(thisSunday.getDate() + 7)

    const dateStr = date.toLocaleDateString("zh-CN", { month: "numeric", day: "numeric" })
    const dayName = weekNames[date.getDay()]

    // 本周内（后天之后到本周日）
    if (date <= thisSunday) {
      return `${dateStr} ${dayName} ${timeStr}`
    }
    // 下周内（下周一到下周日）
    if (date <= nextSunday) {
      return `${dateStr} 下${dayName} ${timeStr}`
    }
    // 超过下周
    return `${dateStr} ${timeStr}`
  }

  const preciseText = formatPreciseTime(deadline)

  if (diff < 0) {
    const overdueDays = Math.floor(-diff / (1000 * 60 * 60 * 24))
    const overdueHours = Math.floor((-diff % (1000 * 60 * 60 * 24)) / (1000 * 60 * 60))
    const overdueText = overdueDays > 0 ? `${overdueDays}天${overdueHours}小时` : `${overdueHours}小时`
    return { hours: 0, minutes: 0, text: `已逾期 ${overdueText}`, preciseText, status: "overdue", progress: 1 }
  }
  if (hours < 1) {
    return { hours: 0, minutes: Math.ceil(totalMinutes), text: `${Math.ceil(totalMinutes)}分钟`, preciseText, status: "urgent", progress: 1 - (totalMinutes / 60) }
  }
  if (hours < 2) {
    return { hours, minutes, text: `${hours}小时${minutes}分钟`, preciseText, status: "temporary", progress: 0 }
  }
  if (hours < 24) {
    return { hours, minutes, text: `${hours}小时`, preciseText, status: "normal", progress: 0 }
  }
  const days = Math.floor(hours / 24)
  return { hours, minutes, text: `${days}天`, preciseText, status: "normal", progress: 0 }
}

export function TaskCard({ task, onToggle, onUpdate, onPostpone, onDelete, isDragging, isOver, isHighlighted, isSelected }: TaskCardProps) {
  const timeInfo = getTimeRemaining(task.deadline)

  const [isEditingDeadline, setIsEditingDeadline] = useState(false)
  const [showDetail, setShowDetail] = useState(false)
  const [contextMenuOpen, setContextMenuOpen] = useState(false)
  const [showImageMenu, setShowImageMenu] = useState(false)
  const [showReminderMenu, setShowReminderMenu] = useState(false)
  const [isEditingTitle, setIsEditingTitle] = useState(false)
  const [editTitle, setEditTitle] = useState(task.title)
  const [previewImage, setPreviewImage] = useState<string | null>(null)
  const [isHovered, setIsHovered] = useState(false)
  const titleInputRef = useRef<HTMLInputElement>(null)
  const clickTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  useEffect(() => {
    if (isEditingTitle && titleInputRef.current) {
      titleInputRef.current.focus()
      titleInputRef.current.select()
    }
  }, [isEditingTitle])

  // Delete 键删除任务（悬停时生效）
  useEffect(() => {
    if (!onDelete) return
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Delete" && isHovered && !task.completed) {
        e.preventDefault()
        onDelete(task.id)
      }
    }
    window.addEventListener("keydown", handleKeyDown)
    return () => window.removeEventListener("keydown", handleKeyDown)
  }, [onDelete, isHovered, task.id, task.completed])

  const {
    attributes,
    listeners,
    setNodeRef,
    transform,
    transition,
  } = useSortable({ id: task.id })

  const style = {
    transform: CSS.Transform.toString(transform),
    transition,
  }

  const handleDeadlineChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const newDeadline = new Date(e.target.value)
    if (!isNaN(newDeadline.getTime())) {
      onUpdate(task.id, { deadline: newDeadline })
    }
    setIsEditingDeadline(false)
  }

  const formatDateTimeLocal = (date: Date) => {
    const year = date.getFullYear()
    const month = String(date.getMonth() + 1).padStart(2, "0")
    const day = String(date.getDate()).padStart(2, "0")
    const hours = String(date.getHours()).padStart(2, "0")
    const mins = String(date.getMinutes()).padStart(2, "0")
    return `${year}-${month}-${day}T${hours}:${mins}`
  }

  const getWarningStyle = () => {
    if (task.completed) return {}
    if (timeInfo.status === "overdue" || timeInfo.status === "urgent") {
      const intensity = timeInfo.progress * 0.12
      return { backgroundColor: `rgba(239, 68, 68, ${intensity})` }
    }
    return {}
  }

  const handlePasteImage = useCallback(() => {
    navigator.clipboard.read().then(async (items) => {
      for (const item of items) {
        try {
          const blob = await item.getType("image/png")
          const reader = new FileReader()
          reader.onload = () => {
            onUpdate(task.id, {
              images: [...(task.images || []), reader.result as string]
            })
          }
          reader.readAsDataURL(blob)
        } catch {
          // 不是图片
        }
      }
    })
  }, [task.id, task.images, onUpdate])

  const handleInsertImage = useCallback(() => {
    const input = document.createElement("input")
    input.type = "file"
    input.accept = "image/*"
    input.onchange = (e) => {
      const file = (e.target as HTMLInputElement).files?.[0]
      if (file) {
        const reader = new FileReader()
        reader.onload = () => {
          onUpdate(task.id, {
            images: [...(task.images || []), reader.result as string]
          })
        }
        reader.readAsDataURL(file)
      }
    }
    input.click()
  }, [task.id, task.images, onUpdate])

  return (
    <>
    <ContextMenu onOpenChange={setContextMenuOpen}>
      <ContextMenuTrigger asChild>
        <motion.div
          ref={setNodeRef}
          style={style}
          layout
          initial={{ opacity: 0, y: 20 }}
          animate={{
            opacity: isDragging ? 0.3 : 1,
            y: 0,
            scale: isDragging ? 0.98 : 1,
          }}
          exit={{ opacity: 0, scale: 0.9 }}
          transition={{
            opacity: { duration: 0.2 },
            layout: {
              type: "spring",
              stiffness: 500,
              damping: 30,
            },
          }}
          id={`task-${task.id}`}
          onClick={() => {
            if (contextMenuOpen) return
            if (task.completed) return

            if (clickTimerRef.current) {
              clearTimeout(clickTimerRef.current)
            }

            clickTimerRef.current = setTimeout(() => {
              setIsEditingTitle(true)
              setEditTitle(task.title)
            }, 200)
          }}
          onDoubleClick={(e) => {
            e.stopPropagation()
            if (task.completed) return

            if (clickTimerRef.current) {
              clearTimeout(clickTimerRef.current)
              clickTimerRef.current = null
            }

            setShowDetail(true)
          }}
          onMouseEnter={() => setIsHovered(true)}
          onMouseLeave={() => setIsHovered(false)}
          className={cn(
            "group relative overflow-hidden rounded-xl border border-transparent bg-card p-3 shadow-sm backdrop-blur-sm transition-all duration-300 hover:shadow-lg hover:border-muted-foreground/10",
            !task.completed && "cursor-pointer",
            task.completed && "opacity-50 cursor-default",
            isHighlighted && "bg-primary/10 border-primary/30",
            isSelected && "ring-2 ring-primary/50 bg-primary/5",
            isDragging && "shadow-xl ring-2 ring-primary/50",
            isOver && !isDragging && "border-primary/50 bg-primary/5"
          )}
        >
          {/* 渐变警告背景 */}
          <div
            className="absolute inset-0 rounded-xl transition-colors duration-1000"
            style={getWarningStyle()}
          />

          {/* 优先级指示条 */}
          {task.priority === "high" && !task.completed && (
            <div className="absolute left-0 top-0 h-full w-1 bg-destructive" />
          )}

          <div className="relative flex items-start gap-2">
            {/* 拖拽手柄 */}
            <div
              {...attributes}
              {...listeners}
              className={cn(
                "mt-0.5 cursor-grab touch-none shrink-0 transition-all duration-200",
                isHovered ? "opacity-100 text-muted-foreground/30" : "opacity-0",
                "hover:text-muted-foreground/60 hover:scale-110 active:cursor-grabbing active:text-muted-foreground"
              )}
            >
              <GripVertical className="h-4 w-4" />
            </div>

            {/* 复选框 */}
            <div 
              className="shrink-0 mt-0.5" 
              onClick={(e) => e.stopPropagation()}
            >
              <Checkbox
                checked={task.completed}
                onCheckedChange={() => onToggle(task.id)}
                className="h-5 w-5 rounded-full border-2 border-muted-foreground/30 data-[state=checked]:border-primary data-[state=checked]:bg-primary"
              />
            </div>

            {/* 主体内容 */}
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-1.5 flex-wrap">
                {/* 标题（双击内联编辑，单击有描述时展开） */}
                {isEditingTitle ? (
                  <input
                    ref={titleInputRef}
                    type="text"
                    value={editTitle}
                    onChange={(e) => setEditTitle(e.target.value)}
                    onBlur={() => {
                      if (editTitle.trim() && editTitle !== task.title) {
                        onUpdate(task.id, { title: editTitle.trim() })
                      } else {
                        setEditTitle(task.title)
                      }
                      setIsEditingTitle(false)
                    }}
                    onKeyDown={(e) => {
                      e.stopPropagation()
                      if (e.key === "Enter") {
                        if (editTitle.trim() && editTitle !== task.title) {
                          onUpdate(task.id, { title: editTitle.trim() })
                        }
                        setIsEditingTitle(false)
                      } else if (e.key === "Escape") {
                        setEditTitle(task.title)
                        setIsEditingTitle(false)
                      }
                    }}
                    onClick={(e) => e.stopPropagation()}
                    className="h-6 w-full bg-background px-2 text-sm font-medium text-foreground border border-primary rounded focus:outline-none focus:ring-2 focus:ring-primary/50"
                  />
                ) : (
                  <h3
                    className={cn(
                      "text-sm font-medium text-foreground truncate select-none transition-all duration-300",
                      task.completed && "text-muted-foreground line-through opacity-50"
                    )}
                  >
                    {task.title}
                  </h3>
                )}
              </div>

              {/* 链接 */}
              {task.links && task.links.length > 0 && (
                  task.links.length === 1 ? (
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={(e) => { e.stopPropagation(); open(task.links![0].url) }}
                      className="h-5 gap-0.5 px-1.5 text-xs text-primary hover:text-primary/80 shrink-0"
                    >
                      <ExternalLink className="h-3 w-3" />
                    </Button>
                  ) : (
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button
                          variant="ghost"
                          size="sm"
                          onClick={(e) => e.stopPropagation()}
                          className="h-5 gap-0.5 px-1.5 text-xs text-primary hover:text-primary/80 shrink-0"
                        >
                          <LinkIcon className="h-3 w-3" />
                          <span>{task.links.length}</span>
                          <ChevronDown className="h-2.5 w-2.5" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end" className="bg-popover/95 backdrop-blur-xl">
                        {task.links.map((link, index) => (
                          <DropdownMenuItem
                            key={index}
                            onClick={(e) => { e.stopPropagation(); open(link.url) }}
                          >
                            <ExternalLink className="mr-2 h-3.5 w-3.5" />
                            {link.title}
                          </DropdownMenuItem>
                        ))}
                      </DropdownMenuContent>
                    </DropdownMenu>
                  )
                )}

                {/* 截止时间 */}
                <Popover open={isEditingDeadline} onOpenChange={setIsEditingDeadline}>
                  <PopoverTrigger asChild>
                    <button
                      onClick={(e) => e.stopPropagation()}
                      className="flex items-center gap-0.5 text-[10px] transition-colors shrink-0"
                    >
                      <AlarmClock className="h-3 w-3 text-muted-foreground" />
                      <span className="text-muted-foreground">{timeInfo.preciseText}</span>
                      <span
                        className={cn(
                          task.completed
                            ? "text-muted-foreground/50"
                            : timeInfo.status === "overdue"
                            ? "text-destructive font-medium"
                            : timeInfo.status === "urgent"
                            ? "text-destructive font-medium"
                            : timeInfo.status === "temporary"
                            ? "text-orange-500"
                            : "text-muted-foreground/70"
                        )}
                      >
                        ({timeInfo.text})
                      </span>
                    </button>
                  </PopoverTrigger>
                  <PopoverContent className="w-72 p-4 bg-popover/95 backdrop-blur-xl" align="start" onClick={(e) => e.stopPropagation()}>
                    <div className="space-y-3">
                      <p className="text-sm font-medium text-foreground">调整时间</p>
                      <Input
                        type="datetime-local"
                        defaultValue={formatDateTimeLocal(task.deadline)}
                        onChange={handleDeadlineChange}
                        className="text-sm"
                      />
                      {!task.completed && (
                        <div className="grid grid-cols-3 gap-2">
                          <Button size="sm" variant="outline" className="h-7 text-xs" onClick={() => { onPostpone(task.id, 0.5); setIsEditingDeadline(false); }}>
                            +30分钟
                          </Button>
                          <Button size="sm" variant="outline" className="h-7 text-xs" onClick={() => { onPostpone(task.id, 1); setIsEditingDeadline(false); }}>
                            +1小时
                          </Button>
                          <Button size="sm" variant="outline" className="h-7 text-xs" onClick={() => { onPostpone(task.id, 2); setIsEditingDeadline(false); }}>
                            +2小时
                          </Button>
                          <Button size="sm" variant="outline" className="h-7 text-xs" onClick={() => { onPostpone(task.id, 24); setIsEditingDeadline(false); }}>
                            +明天
                          </Button>
                          <Button size="sm" variant="outline" className="h-7 text-xs" onClick={() => { onPostpone(task.id, 72); setIsEditingDeadline(false); }}>
                            +3天
                          </Button>
                        </div>
                      )}
                    </div>
                  </PopoverContent>
                </Popover>

              </div>

            </div>

          </motion.div>
      </ContextMenuTrigger>

      {/* 右键菜单 */}
      <ContextMenuContent className="w-48">
        <ContextMenuItem onClick={(e) => { e.stopPropagation(); setShowImageMenu(true) }}>
          <ImageIcon className="mr-2 h-4 w-4" />
          {task.images && task.images.length > 0 ? `查看图片 (${task.images.length})` : "添加图片"}
        </ContextMenuItem>
        <ContextMenuSeparator />
        <ContextMenuItem onClick={(e) => { e.stopPropagation(); setShowReminderMenu(true) }}>
          <Bell className="mr-2 h-4 w-4" />
          {task.reminder?.enabled || task.repeat?.enabled ? "修改提醒" : "重复提醒"}
          {(task.reminder?.enabled || task.repeat?.enabled) && (
            <span className="ml-auto h-2 w-2 rounded-full bg-primary" />
          )}
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>

    {/* 弹窗放在 ContextMenu 外部，避免事件拦截 */}
    <Dialog open={showDetail} onOpenChange={setShowDetail}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>编辑任务</DialogTitle>
        </DialogHeader>
        <div className="space-y-4 py-4">
          <div className="space-y-2">
            <Label>任务标题</Label>
            <Input defaultValue={task.title} autoFocus id={`task-title-${task.id}`} />
          </div>
          <div className="space-y-2">
            <Label>描述</Label>
            <Textarea defaultValue={task.description || ""} placeholder="添加描述..." id={`task-desc-${task.id}`} />
          </div>
          <div className="space-y-2">
            <Label>截止时间</Label>
            <Input type="datetime-local" defaultValue={formatDateTimeLocal(task.deadline)} id={`task-deadline-${task.id}`} />
          </div>
          <div className="space-y-2">
            <Label>分类</Label>
            <Select value={task.category} onValueChange={(value) => onUpdate(task.id, { category: value as Task["category"] })}>
              <SelectTrigger><SelectValue /></SelectTrigger>
              <SelectContent>
                <SelectItem value="work">工作</SelectItem>
                <SelectItem value="life">生活</SelectItem>
                <SelectItem value="study">学习</SelectItem>
                <SelectItem value="general">通用</SelectItem>
              </SelectContent>
            </Select>
          </div>
          <div className="space-y-2">
            <Label>优先级</Label>
            <Select value={task.priority || "medium"} onValueChange={(value) => onUpdate(task.id, { priority: value as Task["priority"] })}>
              <SelectTrigger><SelectValue /></SelectTrigger>
              <SelectContent>
                <SelectItem value="high">高</SelectItem>
                <SelectItem value="medium">中</SelectItem>
                <SelectItem value="low">低</SelectItem>
              </SelectContent>
            </Select>
          </div>
          {task.images && task.images.length > 0 && (
            <div className="space-y-2">
              <Label>附件图片</Label>
              <div className="grid grid-cols-3 gap-2">
                {task.images.map((img, index) => (
                  <img key={index} src={img} alt={`图片${index + 1}`}
                    className="rounded-lg border border-border/50 w-full h-20 object-cover cursor-pointer hover:opacity-80 transition-opacity"
                    onClick={() => setPreviewImage(img)}
                  />
                ))}
              </div>
            </div>
          )}
        </div>
        <div className="flex justify-end gap-2">
          <Button variant="outline" onClick={() => setShowDetail(false)}>取消</Button>
          <Button onClick={() => {
            const titleInput = document.getElementById(`task-title-${task.id}`) as HTMLInputElement
            const descInput = document.getElementById(`task-desc-${task.id}`) as HTMLTextAreaElement
            const deadlineInput = document.getElementById(`task-deadline-${task.id}`) as HTMLInputElement
            const updates: Partial<Task> = {}
            if (titleInput?.value) updates.title = titleInput.value
            updates.description = descInput?.value || ""
            if (deadlineInput?.value) {
              const newDeadline = new Date(deadlineInput.value)
              if (!isNaN(newDeadline.getTime())) updates.deadline = newDeadline
            }
            onUpdate(task.id, updates)
            setShowDetail(false)
          }}>保存</Button>
        </div>
      </DialogContent>
    </Dialog>

    {/* 图片管理弹窗 */}
    <Dialog open={showImageMenu} onOpenChange={setShowImageMenu}>
      <DialogContent className="max-w-xs">
        <DialogHeader>
          <DialogTitle>
            {task.images && task.images.length > 0 ? `图片 (${task.images.length})` : "添加图片"}
          </DialogTitle>
        </DialogHeader>
        <div className="space-y-3 py-4">
          {/* 已有图片缩略图 */}
          {task.images && task.images.length > 0 && (
            <div className="grid grid-cols-3 gap-2 max-h-48 overflow-y-auto">
              {task.images.map((img, index) => (
                <div key={index} className="relative group">
                  <img src={img} alt={`${index + 1}`}
                    className="rounded-lg border border-border/50 w-full h-16 object-cover cursor-pointer hover:opacity-80"
                    onClick={() => { setShowImageMenu(false); setPreviewImage(img) }}
                  />
                  <Button
                    variant="ghost" size="icon"
                    className="absolute -top-1 -right-1 h-5 w-5 rounded-full bg-destructive text-destructive-foreground opacity-0 group-hover:opacity-100 transition-opacity"
                    onClick={(e) => {
                      e.stopPropagation()
                      onUpdate(task.id, { images: task.images?.filter((_, i) => i !== index) })
                    }}
                  >
                    <X className="h-3 w-3" />
                  </Button>
                </div>
              ))}
            </div>
          )}
          {/* 添加按钮 */}
          <Button variant="outline" className="w-full justify-start" onClick={() => { handleInsertImage(); setShowImageMenu(false) }}>
            <ImageIcon className="mr-2 h-4 w-4" />从文件选择
          </Button>
          <Button variant="outline" className="w-full justify-start" onClick={() => { handlePasteImage(); setShowImageMenu(false) }}>
            <Clipboard className="mr-2 h-4 w-4" />从剪贴板粘贴
          </Button>
        </div>
      </DialogContent>
    </Dialog>

    {/* 定期提醒弹窗（快捷按钮 + 自然语言输入） */}
    {/* 定期提醒弹窗 */}
    <Dialog open={showReminderMenu} onOpenChange={setShowReminderMenu}>
      <DialogContent className="max-w-sm">
        <DialogHeader><DialogTitle>定期提醒</DialogTitle></DialogHeader>
        <div className="space-y-4 py-4">
          {/* 重复类型选择 */}
          <div className="space-y-2">
            <Label className="text-sm">重复类型</Label>
            <Select
              value={task.repeat?.enabled ? task.repeat.type : "none"}
              onValueChange={(value) => {
                if (value === "none") {
                  onUpdate(task.id, { repeat: undefined, reminder: undefined })
                } else {
                  const d = new Date(task.deadline)
                  d.setHours(9, 0, 0, 0)
                  onUpdate(task.id, {
                    repeat: { enabled: true, type: value as Task["repeat"]["type"] },
                    reminder: { enabled: true, time: d },
                  })
                }
              }}
            >
              <SelectTrigger><SelectValue /></SelectTrigger>
              <SelectContent>
                <SelectItem value="none">不重复</SelectItem>
                <SelectItem value="daily">每天</SelectItem>
                <SelectItem value="weekly">每周</SelectItem>
                <SelectItem value="monthly">每月</SelectItem>
                <SelectItem value="yearly">每年</SelectItem>
              </SelectContent>
            </Select>
          </div>

          {/* 根据重复类型显示不同时间选择 */}
          {task.repeat?.enabled && (
            <div className="space-y-2">
              <Label className="text-sm text-muted-foreground">
                {task.repeat.type === "daily" && "每天提醒时间"}
                {task.repeat.type === "weekly" && "每周提醒时间"}
                {task.repeat.type === "monthly" && "每月提醒时间"}
                {task.repeat.type === "yearly" && "每年提醒时间"}
              </Label>

              {task.repeat.type === "daily" && (
                <Input type="time"
                  defaultValue={task.reminder?.time ? task.reminder.time.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" }) : "09:00"}
                  onChange={(e) => {
                    const [h, m] = e.target.value.split(":").map(Number)
                    const t = new Date(task.reminder?.time || task.deadline)
                    t.setHours(h, m, 0, 0)
                    onUpdate(task.id, { reminder: { enabled: true, time: t } })
                  }}
                />
              )}

              {task.repeat.type === "weekly" && (
                <div className="flex gap-2">
                  <Select
                    value={task.reminder?.time ? String(task.reminder.time.getDay()) : "1"}
                    onValueChange={(v) => {
                      const day = parseInt(v)
                      const t = new Date(task.reminder?.time || task.deadline)
                      const diff = day - t.getDay()
                      t.setDate(t.getDate() + diff)
                      onUpdate(task.id, { reminder: { enabled: true, time: t } })
                    }}
                  >
                    <SelectTrigger className="w-24"><SelectValue /></SelectTrigger>
                    <SelectContent>
                      <SelectItem value="0">周日</SelectItem><SelectItem value="1">周一</SelectItem>
                      <SelectItem value="2">周二</SelectItem><SelectItem value="3">周三</SelectItem>
                      <SelectItem value="4">周四</SelectItem><SelectItem value="5">周五</SelectItem>
                      <SelectItem value="6">周六</SelectItem>
                    </SelectContent>
                  </Select>
                  <Input type="time" className="flex-1"
                    defaultValue={task.reminder?.time ? task.reminder.time.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" }) : "09:00"}
                    onChange={(e) => {
                      const [h, m] = e.target.value.split(":").map(Number)
                      const t = new Date(task.reminder?.time || task.deadline)
                      t.setHours(h, m, 0, 0)
                      onUpdate(task.id, { reminder: { enabled: true, time: t } })
                    }}
                  />
                </div>
              )}

              {task.repeat.type === "monthly" && (
                <div className="flex gap-2">
                  <Select
                    value={task.reminder?.time ? String(task.reminder.time.getDate()) : "1"}
                    onValueChange={(v) => {
                      const day = parseInt(v)
                      const t = new Date(task.reminder?.time || task.deadline)
                      t.setDate(Math.min(day, new Date(t.getFullYear(), t.getMonth() + 1, 0).getDate()))
                      onUpdate(task.id, { reminder: { enabled: true, time: t } })
                    }}
                  >
                    <SelectTrigger className="w-20"><SelectValue /></SelectTrigger>
                    <SelectContent>
                      {Array.from({ length: 31 }, (_, i) => (
                        <SelectItem key={i + 1} value={String(i + 1)}>{i + 1}日</SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                  <Input type="time" className="flex-1"
                    defaultValue={task.reminder?.time ? task.reminder.time.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" }) : "09:00"}
                    onChange={(e) => {
                      const [h, m] = e.target.value.split(":").map(Number)
                      const t = new Date(task.reminder?.time || task.deadline)
                      t.setHours(h, m, 0, 0)
                      onUpdate(task.id, { reminder: { enabled: true, time: t } })
                    }}
                  />
                </div>
              )}

              {task.repeat.type === "yearly" && (
                <div className="flex gap-2">
                  <Input type="date" className="flex-1"
                    defaultValue={task.reminder?.time ? task.reminder.time.toISOString().split("T")[0] : new Date().toISOString().split("T")[0]}
                    onChange={(e) => {
                      const t = new Date(e.target.value)
                      const old = task.reminder?.time || task.deadline
                      t.setHours(old.getHours(), old.getMinutes(), 0, 0)
                      onUpdate(task.id, { reminder: { enabled: true, time: t } })
                    }}
                  />
                  <Input type="time"
                    defaultValue={task.reminder?.time ? task.reminder.time.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" }) : "09:00"}
                    onChange={(e) => {
                      const [h, m] = e.target.value.split(":").map(Number)
                      const t = new Date(task.reminder?.time || task.deadline)
                      t.setHours(h, m, 0, 0)
                      onUpdate(task.id, { reminder: { enabled: true, time: t } })
                    }}
                  />
                </div>
              )}
            </div>
          )}

          {/* 预览 */}
          {task.repeat?.enabled && task.reminder?.time && (
            <div className="p-3 bg-secondary/50 rounded-lg">
              <p className="text-sm text-muted-foreground">
                将在 {(() => {
                  const t = task.reminder.time
                  const ts = t.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" })
                  const wd = ["周日","周一","周二","周三","周四","周五","周六"]
                  switch (task.repeat?.type) {
                    case "daily": return `每天 ${ts}`
                    case "weekly": return `每${wd[t.getDay()]} ${ts}`
                    case "monthly": return `每月${t.getDate()}日 ${ts}`
                    case "yearly": return `每年${t.getMonth()+1}月${t.getDate()}日 ${ts}`
                    default: return ""
                  }
                })()} 提醒你
              </p>
            </div>
          )}
        </div>
      </DialogContent>
    </Dialog>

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
    </>
  )
}
