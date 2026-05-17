import { ClipboardList, CheckSquare, Bell, Package, Heart } from "lucide-react"
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { APP_INFO } from "@/lib/app-info"

const iconMap: Record<string, React.ReactNode> = {
  ClipboardList: <ClipboardList className="h-4 w-4" />,
  CheckSquare: <CheckSquare className="h-4 w-4" />,
  Bell: <Bell className="h-4 w-4" />,
  Package: <Package className="h-4 w-4" />,
}

interface AboutDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
}

export function AboutDialog({ open, onOpenChange }: AboutDialogProps) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-sm max-h-[80vh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2 text-base">💼 关于 {APP_INFO.name}</DialogTitle>
        </DialogHeader>
        <div className="space-y-4 py-2">
          <div className="text-center">
            <h3 className="text-lg font-semibold">{APP_INFO.name}</h3>
            <p className="text-[11px] text-muted-foreground mt-0.5">{APP_INFO.slogan}</p>
            <p className="text-[10px] text-muted-foreground/50">v{APP_INFO.version}</p>
          </div>
          <div className="space-y-1">
            <h4 className="text-[11px] font-medium text-muted-foreground">核心功能</h4>
            {APP_INFO.features.map((f, i) => (
              <div key={i} className="flex items-start gap-2 rounded-lg bg-secondary/30 px-2.5 py-1.5">
                <div className="text-primary mt-px shrink-0">{iconMap[f.icon]}</div>
                <div className="min-w-0">
                  <p className="text-[11px] font-medium">{f.name}</p>
                  <p className="text-[10px] text-muted-foreground mt-0.5">{f.description}</p>
                </div>
              </div>
            ))}
          </div>
          <div className="space-y-2">
            <div>
              <p className="text-[10px] font-medium text-muted-foreground mb-0.5">作者</p>
              <p className="text-[11px]">{APP_INFO.author}</p>
            </div>
            <div className="pt-2 border-t border-border/30">
              <p className="text-[10px] font-medium text-muted-foreground mb-0.5 flex items-center gap-1">
                <Heart className="h-3 w-3 text-red-400" />特别致谢</p>
              <p className="text-[11px] text-muted-foreground">{APP_INFO.acknowledgements.join("、")}</p>
            </div>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  )
}
