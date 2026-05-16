
import { Button } from "@/components/ui/button"
import { Clock, Sun, Calendar, CalendarDays } from "lucide-react"

interface QuickActionsProps {
  onSelectTime: (hours: number) => void
}

const quickTimes = [
  { label: "1小时", hours: 1, icon: Clock },
  { label: "明天", hours: 24, icon: Sun },
  { label: "3天", hours: 72, icon: Calendar },
  { label: "1周", hours: 168, icon: CalendarDays },
]

export function QuickActions({ onSelectTime }: QuickActionsProps) {
  return (
    <div className="flex flex-wrap gap-2">
      {quickTimes.map((time) => {
        const Icon = time.icon
        return (
          <Button
            key={time.label}
            variant="ghost"
            size="sm"
            onClick={() => onSelectTime(time.hours)}
            className="h-8 gap-1.5 rounded-lg border border-transparent px-3 text-sm font-medium text-muted-foreground transition-all hover:border-border hover:bg-secondary hover:text-foreground"
          >
            <Icon className="h-3.5 w-3.5" />
            {time.label}
          </Button>
        )
      })}
    </div>
  )
}
