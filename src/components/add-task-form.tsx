
import { useState } from "react"
import { motion } from "framer-motion"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Textarea } from "@/components/ui/textarea"
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select"
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog"
import { Plus, Briefcase, Heart, GraduationCap, Clipboard } from "lucide-react"
import { QuickActions } from "./quick-actions"
import type { Task } from "./task-card"

interface AddTaskFormProps {
  onAdd: (task: Omit<Task, "id" | "completed">) => void
}

const categories = [
  { value: "work", label: "工作", icon: Briefcase },
  { value: "life", label: "生活", icon: Heart },
  { value: "study", label: "学习", icon: GraduationCap },
  { value: "general", label: "通用", icon: Clipboard },
] as const

export function AddTaskForm({ onAdd }: AddTaskFormProps) {
  const [open, setOpen] = useState(false)
  const [title, setTitle] = useState("")
  const [description, setDescription] = useState("")
  const [category, setCategory] = useState<Task["category"]>("work")
  const [deadline, setDeadline] = useState<Date>(new Date(Date.now() + 24 * 60 * 60 * 1000))
  const [links, setLinks] = useState<{ title: string; url: string }[]>([])
  const [linkTitle, setLinkTitle] = useState("")
  const [linkUrl, setLinkUrl] = useState("")

  const handleQuickTime = (hours: number) => {
    const newDeadline = new Date(Date.now() + hours * 60 * 60 * 1000)
    setDeadline(newDeadline)
  }

  const handleAddLink = () => {
    if (linkTitle && linkUrl) {
      setLinks([...links, { title: linkTitle, url: linkUrl }])
      setLinkTitle("")
      setLinkUrl("")
    }
  }

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault()
    if (!title.trim()) return

    onAdd({
      title,
      description: description || undefined,
      category,
      deadline,
      links: links.length > 0 ? links : undefined,
      priority: deadline.getTime() - Date.now() < 2 * 60 * 60 * 1000 ? "high" : "medium",
    })

    // Reset form
    setTitle("")
    setDescription("")
    setCategory("work")
    setDeadline(new Date(Date.now() + 24 * 60 * 60 * 1000))
    setLinks([])
    setOpen(false)
  }

  const selectedCategory = categories.find((c) => c.value === category)
  const SelectedIcon = selectedCategory?.icon || Clipboard

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <Button size="sm" className="gap-1.5 rounded-lg">
          <Plus className="h-4 w-4" />
          添加
        </Button>
      </DialogTrigger>
      <DialogContent className="border-border bg-popover/95 backdrop-blur-xl shadow-2xl sm:max-w-md">
        <DialogHeader>
          <DialogTitle className="font-semibold tracking-tight text-foreground">新建任务</DialogTitle>
        </DialogHeader>
        <motion.form
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          onSubmit={handleSubmit}
          className="space-y-4"
        >
          <div className="space-y-2">
            <Label htmlFor="title" className="text-sm font-medium text-foreground">任务名称</Label>
            <Input
              id="title"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              placeholder="输入任务名称..."
              className="bg-background/50 focus:bg-background"
              required
            />
          </div>

          <div className="space-y-2">
            <Label htmlFor="description" className="text-sm font-medium text-foreground">描述（可选）</Label>
            <Textarea
              id="description"
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              placeholder="添加详细描述..."
              className="min-h-[80px] bg-background/50 focus:bg-background"
            />
          </div>

          <div className="space-y-2">
            <Label className="text-sm font-medium text-foreground">分类</Label>
            <Select value={category} onValueChange={(v) => setCategory(v as Task["category"])}>
              <SelectTrigger className="bg-background/50">
                <div className="flex items-center gap-2">
                  <SelectedIcon className="h-4 w-4 text-muted-foreground" />
                  <SelectValue />
                </div>
              </SelectTrigger>
              <SelectContent className="bg-popover/95 backdrop-blur-xl">
                {categories.map((cat) => {
                  const CatIcon = cat.icon
                  return (
                    <SelectItem key={cat.value} value={cat.value}>
                      <div className="flex items-center gap-2">
                        <CatIcon className="h-4 w-4" />
                        {cat.label}
                      </div>
                    </SelectItem>
                  )
                })}
              </SelectContent>
            </Select>
          </div>

          <div className="space-y-2">
            <Label className="text-sm font-medium text-foreground">快捷截止时间</Label>
            <QuickActions onSelectTime={handleQuickTime} />
            <p className="text-xs text-muted-foreground">
              当前截止时间: {deadline.toLocaleString("zh-CN")}
            </p>
          </div>

          <div className="space-y-2">
            <Label className="text-sm font-medium text-foreground">链接（可选）</Label>
            <div className="flex gap-2">
              <Input
                value={linkTitle}
                onChange={(e) => setLinkTitle(e.target.value)}
                placeholder="链接标题"
                className="bg-background/50 text-sm"
              />
              <Input
                value={linkUrl}
                onChange={(e) => setLinkUrl(e.target.value)}
                placeholder="URL"
                className="bg-background/50 text-sm"
              />
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={handleAddLink}
                className="shrink-0"
              >
                添加
              </Button>
            </div>
            {links.length > 0 && (
              <div className="flex flex-wrap gap-1">
                {links.map((link, i) => (
                  <span
                    key={i}
                    className="rounded-full bg-primary/10 px-2 py-0.5 text-xs text-primary"
                  >
                    {link.title}
                  </span>
                ))}
              </div>
            )}
          </div>

          <div className="flex justify-end gap-2 pt-2">
            <Button
              type="button"
              variant="ghost"
              onClick={() => setOpen(false)}
              className="rounded-lg"
            >
              取消
            </Button>
            <Button type="submit" className="rounded-lg">
              创建任务
            </Button>
          </div>
        </motion.form>
      </DialogContent>
    </Dialog>
  )
}
