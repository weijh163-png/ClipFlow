import { useState, useRef } from "react"
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Textarea } from "@/components/ui/textarea"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover"
import { Trash2, Plus, Save } from "lucide-react"
import type { Task } from "./task-card"
import { useSettings } from "@/lib/settings-context"

function formatDateTimeLocal(d: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0")
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`
}

export function EditTaskDialog({ task, open, onClose, onUpdate, images, setPreviewImage }: {
  task: Task; open: boolean; onClose: () => void
  onUpdate: (id: string, u: Partial<Task>) => void
  images?: string[]; setPreviewImage: (url: string | null) => void
}) {
  const [title, setTitle] = useState(task.title)
  const [desc, setDesc] = useState(task.description || "")
  const [deadline, setDeadline] = useState(task.deadline)
  const [category, setCategory] = useState(task.category)
  const [links, setLinks] = useState(task.links || [])
  const [isImportant, setIsImportant] = useState(task.isImportant || false)
  const [isUrgent, setIsUrgent] = useState(task.isUrgent || false)
  const [showCalendar, setShowCalendar] = useState(false)
  const [toastMsg, setToastMsg] = useState("")
  const { setGlobalDefaultTaxLinks } = useSettings()
  const calRef = useRef<HTMLInputElement>(null)

  const saveAsDefaultTemplate = () => {
    const valid = links.filter(l => l.title || l.url)
    setGlobalDefaultTaxLinks(valid.length > 0 ? valid.map((l, i) => ({ id: `tmpl-${Date.now()}-${i}`, title: l.title, url: l.url })) : [])
    setToastMsg("已成功保存为未来税务任务的默认模板")
    setTimeout(() => setToastMsg(""), 2000)
  }

  const quadrants = [
    { imp: true, urg: true, label: "重要且紧急", desc: "立即处理", activeBg: "bg-red-500/15", ring: "ring-red-500/60", dot: "bg-red-500" },
    { imp: true, urg: false, label: "重要不紧急", desc: "计划安排", activeBg: "bg-orange-400/15", ring: "ring-orange-400/60", dot: "bg-orange-400" },
    { imp: false, urg: true, label: "紧急不重要", desc: "委派他人", activeBg: "bg-blue-500/15", ring: "ring-blue-500/60", dot: "bg-blue-500" },
    { imp: false, urg: false, label: "不重要不紧急", desc: "稍后再说", activeBg: "bg-muted-foreground/10", ring: "ring-muted-foreground/40", dot: "bg-muted-foreground/30" },
  ]

  const setQuickDeadline = (type: string) => {
    const base = new Date(deadline ?? Date.now())
    switch (type) {
      case "+30min": base.setMinutes(base.getMinutes() + 30); break
      case "+1h": base.setHours(base.getHours() + 1); break
      case "+2h": base.setHours(base.getHours() + 2); break
      case "+1d": base.setDate(base.getDate() + 1); break
      case "custom": setShowCalendar(true); setTimeout(() => calRef.current?.showPicker?.(), 100); return
    }
    setDeadline(base)
  }

  const addLink = () => setLinks([...links, { title: "", url: "" }])
  const removeLink = (i: number) => setLinks(links.filter((_, idx) => idx !== i))
  const updateLink = (i: number, field: "title" | "url", value: string) => {
    setLinks(links.map((l, idx) => idx === i ? { ...l, [field]: value } : l))
  }

  const handleSave = () => {
    const u: Partial<Task> = { title, description: desc, deadline, deadlineDateOnly: deadline?.getTime() === task.deadline?.getTime() ? task.deadlineDateOnly : false, category, isImportant, isUrgent, links: links.filter(l => l.title || l.url) }
    onUpdate(task.id, u)
    onClose()
  }

  return (
    <Dialog open={open} onOpenChange={onClose}>
      <DialogContent className="max-w-md max-h-[85vh] flex flex-col">
        <DialogHeader><DialogTitle>编辑任务</DialogTitle></DialogHeader>
        <div className="flex-1 overflow-y-auto space-y-3 py-2 -mx-6 px-6">
          {/* 标题 */}
          <div className="space-y-1"><Label className="text-xs">任务标题</Label>
            <Input value={title} onChange={e => setTitle(e.target.value)} className="h-8 text-sm" /></div>
          {/* 描述 */}
          <div className="space-y-1"><Label className="text-xs">描述</Label>
            <Textarea value={desc} onChange={e => setDesc(e.target.value)} placeholder="添加描述..." className="min-h-[60px] text-sm" /></div>
          {/* 截止时间 */}
          <div className="space-y-1"><Label className="text-xs">截止时间</Label>
            <div className="flex gap-1.5">
              {(["+30min", "+1h", "+2h", "+1d", "custom"] as const).map(t => (
                <Button key={t} variant="outline" size="sm" className="h-7 text-xs px-2"
                  onClick={() => setQuickDeadline(t)}>
                  {t === "+30min" ? "+30分钟" : t === "+1h" ? "+1小时" : t === "+2h" ? "+2小时" : t === "+1d" ? "+明天" : "自定义"}
                </Button>
              ))}
              <input ref={calRef} type="datetime-local" className="sr-only"
                value={deadline ? formatDateTimeLocal(deadline) : ""} onChange={e => setDeadline(e.target.value ? new Date(e.target.value) : null)} />
            </div>
            <p className="text-[10px] text-muted-foreground">{deadline ? task.deadlineDateOnly && deadline.getTime() === task.deadline?.getTime() ? `${deadline.toLocaleDateString("zh-CN")}（全天）` : deadline.toLocaleString("zh-CN") : "未设期限"}</p>
            <Button variant="ghost" size="sm" className="h-6 text-xs" onClick={() => setDeadline(null)}>清除期限</Button>
          </div>
          {/* 分类 */}
          <div className="space-y-1"><Label className="text-xs">分类</Label>
            <Select value={category} onValueChange={v => setCategory(v as Task["category"])}>
              <SelectTrigger className="h-8"><SelectValue /></SelectTrigger>
              <SelectContent>
                <SelectItem value="work">工作</SelectItem><SelectItem value="life">生活</SelectItem>
                <SelectItem value="study">学习</SelectItem><SelectItem value="general">通用</SelectItem>
              </SelectContent>
            </Select></div>
          {/* 四象限优先级 */}
          <div className="space-y-1"><Label className="text-xs">优先级象限</Label>
            <div className="grid grid-cols-2 gap-1.5">
              {quadrants.map(q => {
                const active = isImportant === q.imp && isUrgent === q.urg
                return (
                  <button key={q.label}
                    onClick={() => { setIsImportant(q.imp); setIsUrgent(q.urg) }}
                    className={`flex items-center gap-2 rounded-lg px-2 py-2 text-left transition-all
                      ${active ? `${q.activeBg} ring-1 ${q.ring}` : "bg-secondary/30 hover:bg-secondary/50"}`}>
                    <span className={`h-2 w-2 rounded-full shrink-0 ${q.dot}`} />
                    <span className="text-[11px] leading-tight font-medium text-foreground">{q.label}</span>
                  </button>
                )
              })}
            </div></div>
          {/* 关联链接 */}
          <div className="space-y-1">
            <div className="flex items-center justify-between">
              <Label className="text-xs">关联链接</Label>
              <button onClick={saveAsDefaultTemplate}
                className="text-[10px] text-muted-foreground hover:text-primary transition-colors flex items-center gap-0.5">
                <Save className="h-3 w-3" />设为全局默认模板
              </button>
            </div>
            {links.map((l, i) => (
              <div key={i} className="flex gap-1.5 items-center">
                <Input value={l.title} onChange={e => updateLink(i, "title", e.target.value)} placeholder="名称" className="h-7 text-xs flex-[3]" />
                <Input value={l.url} onChange={e => updateLink(i, "url", e.target.value)} placeholder="URL" className="h-7 text-xs flex-[6]" />
                <Button variant="ghost" size="icon" className="h-7 w-7 shrink-0 text-muted-foreground hover:text-destructive" onClick={() => removeLink(i)}>
                  <Trash2 className="h-3.5 w-3.5" /></Button>
              </div>
            ))}
            <Button variant="ghost" size="sm" className="h-7 text-xs text-muted-foreground gap-1" onClick={addLink}>
              <Plus className="h-3 w-3" />添加关联链接</Button></div>
          {/* 附件图片 */}
          {images && images.length > 0 && (
            <div className="space-y-1"><Label className="text-xs">附件图片</Label>
              <div className="grid grid-cols-3 gap-2">
                {images.map((img, i) => (
                  <img key={i} src={img} className="rounded-lg border border-border/50 w-full h-20 object-cover cursor-pointer hover:opacity-80"
                    onClick={() => setPreviewImage(img)} />
                ))}</div></div>
          )}
        </div>
        <div className="flex justify-end gap-2 pt-3 border-t border-border/50 -mx-6 px-6">
          <Button variant="outline" size="sm" onClick={onClose}>取消</Button>
          <Button size="sm" onClick={handleSave}>保存</Button>
        </div>
        {toastMsg && (
          <div className="mt-2 text-center text-[10px] text-emerald-500 animate-in fade-in slide-in-from-bottom-1">
            {toastMsg}
          </div>
        )}
      </DialogContent>
    </Dialog>
  )
}
