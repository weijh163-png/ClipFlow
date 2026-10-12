import { useRef, useState } from "react"
import { motion, AnimatePresence } from "framer-motion"
import { ChevronDown, CheckCircle2, Trash2 } from "lucide-react"
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible"
import { AlertDialog, AlertDialogAction, AlertDialogCancel, AlertDialogContent, AlertDialogDescription, AlertDialogFooter, AlertDialogHeader, AlertDialogTitle } from "@/components/ui/alert-dialog"
import { Button } from "@/components/ui/button"
import { Checkbox } from "@/components/ui/checkbox"
import { toast } from "sonner"
import { type Task } from "./task-card"

interface CompletedTasksProps {
  tasks: Task[]
  onToggle: (id: string) => void
  onDelete: (ids: string[]) => Promise<void>
}

export function CompletedTasks({ tasks, onToggle, onDelete }: CompletedTasksProps) {
  const [isOpen, setIsOpen] = useState(false)
  const [manageMode, setManageMode] = useState(false)
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set())
  const [deleteIds, setDeleteIds] = useState<string[]>([])
  const [deleting, setDeleting] = useState(false)
  const sectionRef = useRef<HTMLDivElement>(null)
  const selected = tasks.filter(task => selectedIds.has(task.id))

  const enterManageMode = () => {
    setIsOpen(true)
    setManageMode(true)
    sectionRef.current?.focus()
  }
  const exitManageMode = () => {
    setManageMode(false)
    setSelectedIds(new Set())
  }
  const toggleSelected = (id: string) => {
    setSelectedIds(previous => {
      const next = new Set(previous)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }
  const confirmDelete = async () => {
    if (!deleteIds.length || deleting) return
    setDeleting(true)
    try {
      await onDelete(deleteIds)
      setDeleteIds([])
      setSelectedIds(new Set())
      if (deleteIds.length === tasks.length) setManageMode(false)
    } catch (error) {
      setDeleteIds([])
      toast.error(error instanceof Error ? error.message : "删除失败，请重试")
    } finally {
      setDeleting(false)
    }
  }

  if (tasks.length === 0) return null

  return (
    <div ref={sectionRef} tabIndex={-1} className="outline-none" onKeyDown={event => {
      if (["ArrowUp", "ArrowDown", "Enter", " ", "Delete", "Backspace"].includes(event.key)) event.stopPropagation()
      if (!manageMode || deleteIds.length) return
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "a") {
        event.preventDefault(); event.stopPropagation()
        setSelectedIds(new Set(tasks.map(task => task.id)))
      } else if (event.key === "Delete" || event.key === "Backspace") {
        event.preventDefault(); event.stopPropagation()
        if (selected.length) setDeleteIds(selected.map(task => task.id))
      } else if (event.key === "Escape") {
        event.stopPropagation()
        exitManageMode()
      }
    }}>
      <Collapsible open={isOpen} onOpenChange={setIsOpen}>
        <CollapsibleTrigger onDoubleClick={enterManageMode} className="group flex w-full items-center gap-2 rounded-lg border border-border/50 bg-card/50 px-4 py-3 text-left backdrop-blur-sm transition-all hover:bg-card" title="双击进入已完成管理">
          <CheckCircle2 className="h-4 w-4 text-primary" />
          <span className="flex-1 text-sm font-medium text-foreground">已完成 ({tasks.length})</span>
          <motion.div animate={{ rotate: isOpen ? 180 : 0 }} transition={{ duration: 0.2 }}>
            <ChevronDown className="h-4 w-4 text-muted-foreground" />
          </motion.div>
        </CollapsibleTrigger>
        <CollapsibleContent>
          <div className="mt-3 space-y-2">
            {manageMode && <div className="flex flex-wrap items-center gap-1.5 rounded-lg border border-border/50 bg-card/50 p-2 text-xs">
              <span className="mr-auto text-muted-foreground">已选 {selected.length}/{tasks.length} · Ctrl+A 全选 · Delete 删除 · Esc 退出</span>
              <Button variant="ghost" size="sm" className="h-7 text-xs" onClick={() => setSelectedIds(new Set(tasks.map(task => task.id)))}>全选</Button>
              <Button variant="outline" size="sm" className="h-7 text-xs" disabled={!selected.length || deleting} onClick={() => setDeleteIds(selected.map(task => task.id))}>删除所选</Button>
              <Button variant="destructive" size="sm" className="h-7 text-xs" disabled={deleting} onClick={() => setDeleteIds(tasks.map(task => task.id))}>清空已完成</Button>
              <Button variant="ghost" size="sm" className="h-7 text-xs" onClick={exitManageMode}>退出</Button>
            </div>}
            <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} className="space-y-2">
              <AnimatePresence mode="popLayout">
                {tasks.map(task => <motion.div key={task.id} layout initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, x: -50 }}
                  onDoubleClick={event => { if (!(event.target as HTMLElement).closest('button, [role="checkbox"]')) enterManageMode() }}
                  className="flex items-center gap-3 rounded-lg border border-border/50 bg-card/50 p-3 backdrop-blur-sm">
                  {manageMode && <Checkbox checked={selectedIds.has(task.id)} onCheckedChange={() => toggleSelected(task.id)} aria-label={`选择${task.title}`} />}
                  <Checkbox checked={task.completed} onCheckedChange={() => onToggle(task.id)} aria-label={`恢复${task.title}为未完成`} className="h-4 w-4 rounded-full border-2 border-muted-foreground/30 data-[state=checked]:border-primary data-[state=checked]:bg-primary" />
                  <span className="min-w-0 flex-1 truncate text-sm text-muted-foreground line-through" onClick={() => manageMode && toggleSelected(task.id)}>{task.title}</span>
                  {manageMode && <Button variant="ghost" size="icon" className="h-7 w-7 text-destructive" aria-label={`删除${task.title}`} title="删除此项" onClick={() => setDeleteIds([task.id])}><Trash2 className="h-3.5 w-3.5" /></Button>}
                </motion.div>)}
              </AnimatePresence>
            </motion.div>
          </div>
        </CollapsibleContent>
      </Collapsible>
      <AlertDialog open={deleteIds.length > 0} onOpenChange={open => { if (!open && !deleting) setDeleteIds([]) }}>
        <AlertDialogContent>
          <AlertDialogHeader><AlertDialogTitle>删除已完成待办？</AlertDialogTitle><AlertDialogDescription>将永久删除 {deleteIds.length} 项已完成待办，此操作不可撤销。</AlertDialogDescription></AlertDialogHeader>
          <AlertDialogFooter><AlertDialogCancel disabled={deleting}>取消</AlertDialogCancel><AlertDialogAction disabled={deleting} onClick={event => { event.preventDefault(); void confirmDelete() }} className="bg-destructive text-white hover:bg-destructive/90">确认删除</AlertDialogAction></AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  )
}
