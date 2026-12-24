import { motion } from "framer-motion"
import { useTheme, themes, type ThemeName } from "@/lib/theme-context"
import { Check } from "lucide-react"

const themePreviewColors: Record<ThemeName, { bg: string; card: string; accent: string; text: string }> = {
  light: {
    bg: "bg-slate-50",
    card: "bg-white",
    accent: "bg-slate-900",
    text: "text-slate-900",
  },
  metal: {
    bg: "bg-slate-100",
    card: "bg-white",
    accent: "bg-slate-400",
    text: "text-slate-800",
  },
  fresh: {
    bg: "bg-sky-50",
    card: "bg-sky-100",
    accent: "bg-sky-500",
    text: "text-sky-950",
  },
  sunny: {
    bg: "bg-amber-50",
    card: "bg-amber-100",
    accent: "bg-amber-500",
    text: "text-amber-950",
  },
  sand: {
    bg: "bg-amber-50",
    card: "bg-amber-100",
    accent: "bg-amber-700",
    text: "text-amber-900",
  },
  bailu: {
    bg: "bg-slate-100",
    card: "bg-white/80",
    accent: "bg-sky-600",
    text: "text-slate-800",
  },
  forest: {
    bg: "bg-emerald-950",
    card: "bg-emerald-900",
    accent: "bg-emerald-500",
    text: "text-emerald-50",
  },
  transparent: {
    bg: "bg-white/10",
    card: "bg-white/15",
    accent: "bg-white/30",
    text: "text-gray-900",
  },
}

export function ThemeSelector() {
  const { theme, setTheme } = useTheme()

  return (
    <div className="space-y-4">
      <div>
        <h3 className="text-sm font-medium text-foreground">主题风格</h3>
        <p className="text-xs text-muted-foreground mt-1">选择适合您的界面风格</p>
      </div>

      <div className="grid grid-cols-1 gap-3">
        {(Object.keys(themes) as ThemeName[]).map((themeName) => {
          const isActive = theme === themeName
          const colors = themePreviewColors[themeName]
          const info = themes[themeName]

          return (
            <motion.button
              key={themeName}
              whileHover={{ scale: 1.01 }}
              whileTap={{ scale: 0.99 }}
              onClick={() => setTheme(themeName)}
              className={`relative flex items-center gap-3 rounded-xl p-3 text-left transition-all
                ${isActive
                  ? "bg-primary/10 ring-2 ring-primary"
                  : "bg-secondary/50 hover:bg-secondary"
                }`}
            >
              <div className={`h-12 w-12 rounded-lg ${colors.bg} overflow-hidden flex-shrink-0 border border-border/50`}>
                <div className="h-full w-full p-1.5 flex flex-col gap-1">
                  <div className={`h-2 w-6 rounded-sm ${colors.accent}`} />
                  <div className={`flex-1 rounded-sm ${colors.card}`} />
                </div>
              </div>

              <div className="flex-1 min-w-0">
                <div className="flex items-center gap-2">
                  <span className="text-sm font-medium text-foreground">{info.name}</span>
                  {isActive && (
                    <span className="flex h-4 w-4 items-center justify-center rounded-full bg-primary">
                      <Check className="h-2.5 w-2.5 text-primary-foreground" />
                    </span>
                  )}
                </div>
                <p className="text-xs text-muted-foreground mt-0.5 truncate">{info.description}</p>
              </div>
            </motion.button>
          )
        })}
      </div>
    </div>
  )
}
