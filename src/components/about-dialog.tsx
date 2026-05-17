import { ClipboardList, CheckSquare, Bell, Package, Heart } from "lucide-react"
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { APP_INFO } from "@/lib/app-info"

const iconMap: Record<string, React.ReactNode> = {
  ClipboardList: <ClipboardList className="h-3.5 w-3.5" />,
  CheckSquare: <CheckSquare className="h-3.5 w-3.5" />,
  Bell: <Bell className="h-3.5 w-3.5" />,
  Package: <Package className="h-3.5 w-3.5" />,
}

interface AboutDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
}

export function AboutDialog({ open, onOpenChange }: AboutDialogProps) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xs max-h-[80vh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">💼 关于 {APP_INFO.name}</DialogTitle>
        </DialogHeader>
        <div className="space-y-4 py-2">
          <div className="text-center">
            <h3 className="text-lg font-semibold">{APP_INFO.name}</h3>
            <p className="text-[11px] text-muted-foreground mt-0.5">{APP_INFO.slogan}</p>
            <p className="text-xs text-muted-foreground/60">v{APP_INFO.version}</p>
          </div>
          <div className="space-y-1.5">
            <h4 className="text-xs font-medium text-muted-foreground">核心功能</h4>
            {APP_INFO.features.map((f, i) => (
              <div key={i} className="flex items-start gap-2 rounded-lg bg-secondary/30 px-3 py-2">
                <div className="text-primary mt-0.5 shrink-0">{iconMap[f.icon]}</div>
                <div className="min-w-0">
                  <p className="text-sm font-medium">{f.name}</p>
                  <p className="text-[11px] text-muted-foreground leading-relaxed">{f.description}</p>
                </div>
              </div>
            ))}
          </div>
          <div className="space-y-1.5">
            <h4 className="text-xs font-medium text-muted-foreground">作者</h4>
            <p className="text-sm">{APP_INFO.author}</p>
          </div>
          <div className="space-y-1.5">
            <h4 className="text-xs font-medium text-muted-foreground flex items-center gap-1">
              <Heart className="h-3 w-3 text-red-400" />特别致谢</h4>
            <p className="text-sm text-muted-foreground">{APP_INFO.acknowledgements.join("、")}</p>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  )
}
