
import { motion, AnimatePresence } from "framer-motion"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/ui/collapsible"
import { ChevronDown, CheckCircle2 } from "lucide-react"
import { type Task } from "./task-card"
import { useState } from "react"
import { Checkbox } from "@/components/ui/checkbox"
import { cn } from "@/lib/utils"

interface CompletedTasksProps {
  tasks: Task[]
  onToggle: (id: string) => void
}

function CompletedTaskCard({ task, onToggle }: { task: Task; onToggle: (id: string) => void }) {
  return (
    <motion.div
      layout
      initial={{ opacity: 0, y: 10 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, x: -50 }}
      className="flex items-center gap-3 rounded-lg border border-border/50 bg-card/50 p-3 backdrop-blur-sm"
    >
      <Checkbox
        checked={task.completed}
        onCheckedChange={() => onToggle(task.id)}
        className="h-4 w-4 rounded-full border-2 border-muted-foreground/30 data-[state=checked]:border-primary data-[state=checked]:bg-primary"
      />
      <span className={cn("flex-1 text-sm text-muted-foreground line-through")}>
        {task.title}
      </span>
    </motion.div>
  )
}

export function CompletedTasks({ tasks, onToggle }: CompletedTasksProps) {
  const [isOpen, setIsOpen] = useState(false)

  if (tasks.length === 0) return null

  return (
    <Collapsible open={isOpen} onOpenChange={setIsOpen}>
      <CollapsibleTrigger className="group flex w-full items-center gap-2 rounded-lg border border-border/50 bg-card/50 px-4 py-3 text-left backdrop-blur-sm transition-all hover:bg-card">
        <CheckCircle2 className="h-4 w-4 text-primary" />
        <span className="flex-1 text-sm font-medium text-foreground">
          已完成 ({tasks.length})
        </span>
        <motion.div
          animate={{ rotate: isOpen ? 180 : 0 }}
          transition={{ duration: 0.2 }}
        >
          <ChevronDown className="h-4 w-4 text-muted-foreground" />
        </motion.div>
      </CollapsibleTrigger>
      <CollapsibleContent>
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          className="mt-3 space-y-2"
        >
          <AnimatePresence mode="popLayout">
            {tasks.map((task) => (
              <CompletedTaskCard key={task.id} task={task} onToggle={onToggle} />
            ))}
          </AnimatePresence>
        </motion.div>
      </CollapsibleContent>
    </Collapsible>
  )
}
