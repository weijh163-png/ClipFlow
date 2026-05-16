
import { createContext, useContext, useState, useEffect, ReactNode } from "react"

export type ThemeName = "light" | "dark" | "midnight" | "aurora" | "sand"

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
  dark: {
    name: "深邃黑",
    description: "沉稳内敛，护眼舒适",
  },
  midnight: {
    name: "午夜蓝",
    description: "深邃优雅，科技感十足",
  },
  aurora: {
    name: "极光绿",
    description: "自然清新，生机盎然",
  },
  sand: {
    name: "暖沙金",
    description: "温暖柔和，复古质感",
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
      // 移除所有主题类
      document.documentElement.classList.remove("light", "dark", "midnight", "aurora", "sand")
      // 添加当前主题类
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
