import { createContext, useContext, useState, useEffect, ReactNode } from "react"

export type ThemeName = "light" | "metal" | "fresh" | "sunny" | "sand" | "forest" | "transparent"

interface ThemeContextType {
  theme: ThemeName
  setTheme: (theme: ThemeName) => void
}

const ThemeContext = createContext<ThemeContextType | undefined>(undefined)

export const themes: Record<ThemeName, { name: string; description: string }> = {
  light: {
    name: "薄雾",
    description: "低饱和度灰调，极致简约",
  },
  metal: {
    name: "银灰",
    description: "明亮优雅，现代简约",
  },
  fresh: {
    name: "清新",
    description: "清爽明快，自然舒适",
  },
  sunny: {
    name: "阳光",
    description: "温暖明亮，活力四射",
  },
  sand: {
    name: "暖沙金",
    description: "温暖柔和，复古质感",
  },
  forest: {
    name: "森林",
    description: "沉稳自然，静谧暗绿色调",
  },
  transparent: {
    name: "透明",
    description: "毛玻璃效果，轻盈通透",
  },
}

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [theme, setTheme] = useState<ThemeName>("light")
  const [mounted, setMounted] = useState(false)

  useEffect(() => {
    setMounted(true)
    const savedTheme = localStorage.getItem("app-theme") as ThemeName | null
    if (savedTheme && themes[savedTheme]) {
      setTheme(savedTheme)
    }
  }, [])

  useEffect(() => {
    if (mounted) {
      localStorage.setItem("app-theme", theme)
      document.documentElement.classList.remove(
        "light", "metal", "fresh", "sunny", "sand", "forest", "transparent"
      )
      document.documentElement.classList.add(theme)
    }
  }, [theme, mounted])

  if (!mounted) {
    return null
  }

  return (
    <ThemeContext.Provider value={{ theme, setTheme }}>
      {children}
    </ThemeContext.Provider>
  )
}

export function useTheme() {
  const context = useContext(ThemeContext)
  if (!context) {
    throw new Error("useTheme must be used within a ThemeProvider")
  }
  return context
}
