import { createContext, useContext, useState, useEffect, ReactNode } from "react"

export type ThemeName = "light" | "metal" | "fresh" | "sunny" | "sand" | "bailu" | "forest" | "transparent"

interface ThemeContextType {
  theme: ThemeName
  setTheme: (theme: ThemeName) => void
}

const ThemeContext = createContext<ThemeContextType | undefined>(undefined)

export const themes: Record<ThemeName, { name: string; description: string }> = {
  light:     { name: "暖白", description: "暖白纸面与青灰文字，适合财务工作" },
  metal:     { name: "银灰", description: "明亮优雅，现代简约" },
  fresh:     { name: "清新", description: "清爽明快，自然舒适" },
  sunny:     { name: "阳光", description: "温暖明亮，活力四射" },
  sand:      { name: "暖沙金", description: "温暖柔和，复古质感" },
  bailu:     { name: "白露", description: "白霜磨砂，通透极简 — Copy Creator 风格" },
  forest:    { name: "森林", description: "沉稳自然，静谧暗绿色调" },
  transparent:{ name: "透明", description: "毛玻璃效果，轻盈通透" },
}

function readTheme(): ThemeName {
  try {
    const saved = localStorage.getItem("app-theme") as ThemeName | null
    if (saved && themes[saved]) return saved
  } catch (_) {}
  return "light"
}

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [theme, setTheme] = useState<ThemeName>(readTheme)

  // 首次渲染即挂 class，用 useLayoutEffect 避免闪烁
  useEffect(() => {
    const all = Object.keys(themes) as ThemeName[]
    document.documentElement.classList.remove(...all)
    document.documentElement.classList.add(theme)
  }, [theme])

  // 持久化
  useEffect(() => {
    try { localStorage.setItem("app-theme", theme) } catch (_) {}
  }, [theme])

  return (
    <ThemeContext.Provider value={{ theme, setTheme }}>
      {children}
    </ThemeContext.Provider>
  )
}

export function useTheme() {
  const context = useContext(ThemeContext)
  if (!context) throw new Error("useTheme must be used within a ThemeProvider")
  return context
}
