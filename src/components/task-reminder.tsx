import { useEffect, useState } from "react"
import { motion, AnimatePresence } from "framer-motion"
import { Bell, X } from "lucide-react"
import { Button } from "@/components/ui/button"
import { loadTasks } from "@/lib/db"
import type { Task } from "@/components/task-card"

export function TaskReminder() {
  const [urgentTasks, setUrgentTasks] = useState<Task[]>([])
  const [dismissed, setDismissed] = useState<Set<string>>(new Set())

  useEffect(() => {
    let cancelled = false
    const check = async () => {
      const tasks = await loadTasks()
      if (cancelled) return
      const now = Date.now()
      const urgent = tasks.filter(task => {
        if (task.completed || dismissed.has(task.id)) return false
        const diff = new Date(task.deadline).getTime() - now
        return diff > 0 && diff <= 5 * 60000
      })
      setUrgentTasks(urgent)
    }
    const firstCheck = setTimeout(() => { check().catch(() => {}) }, 2500)
    const interval = setInterval(check, 60000)
    return () => {
      cancelled = true
      clearTimeout(firstCheck)
      clearInterval(interval)
    }
  }, [dismissed])

  if (urgentTasks.length === 0) return null

  return (
    <div className="fixed bottom-4 right-4 z-[9999] space-y-2">
      <AnimatePresence>
        {urgentTasks.map(task => (
          <motion.div key={task.id} initial={{ opacity: 0, y: 20, scale: 0.9 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, y: -20, scale: 0.9 }}
            className="bg-orange-500 text-white rounded-lg shadow-lg p-3 max-w-xs">
            <div className="flex items-start gap-2">
              <Bell className="h-4 w-4 mt-0.5 shrink-0" />
              <div className="flex-1 min-w-0">
                <p className="font-medium text-xs">任务即将到期</p>
                <p className="text-[11px] mt-0.5 opacity-90 truncate">{task.title}</p>
                <p className="text-[10px] mt-0.5 opacity-75">{new Date(task.deadline).toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit' })}</p>
              </div>
              <Button variant="ghost" size="sm" className="h-5 w-5 p-0 text-white hover:bg-white/20"
                onClick={() => setDismissed(prev => new Set([...prev, task.id]))}><X className="h-3 w-3" /></Button>
            </div>
          </motion.div>
        ))}
      </AnimatePresence>
    </div>
  )
}
