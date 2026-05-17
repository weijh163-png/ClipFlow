import { createContext, useContext, useState, useEffect, ReactNode } from "react"

interface SettingsContextType {
  showCategoryCount: boolean
  setShowCategoryCount: (v: boolean) => void
  alwaysOnTop: boolean
  setAlwaysOnTop: (v: boolean) => void
  taxAutoReminder: boolean
  setTaxAutoReminder: (v: boolean) => void
  viewModePreference: Record<string, "list" | "quadrant">
  setViewMode: (key: string, mode: "list" | "quadrant") => void
}

const SettingsContext = createContext<SettingsContextType | undefined>(undefined)

export function SettingsProvider({ children }: { children: ReactNode }) {
  const [showCategoryCount, setShowCategoryCount] = useState(false)
  const [alwaysOnTop, setAlwaysOnTop] = useState(false)
  const [taxAutoReminder, setTaxAutoReminder] = useState(true)
  const [viewModePreference, setViewModePreference] = useState<Record<string, "list" | "quadrant">>({})
  const [mounted, setMounted] = useState(false)

  useEffect(() => {
    setMounted(true)
    const get = (k: string) => localStorage.getItem(k)
    const sc = get("app-show-category-count")
    const at = get("app-always-on-top")
    const tr = get("app-tax-auto-reminder")
    const vm = get("app-view-mode-pref")
    if (sc !== null) setShowCategoryCount(sc === "true")
    if (at !== null) setAlwaysOnTop(at === "true")
    if (tr !== null) setTaxAutoReminder(tr === "true")
    if (vm !== null) try { setViewModePreference(JSON.parse(vm)) } catch (_) {}
  }, [])

  useEffect(() => { if (mounted) localStorage.setItem("app-show-category-count", String(showCategoryCount)) }, [showCategoryCount, mounted])
  useEffect(() => {
    if (mounted) {
      localStorage.setItem("app-always-on-top", String(alwaysOnTop))
      import("@tauri-apps/api/window").then(({ getCurrentWindow }) => getCurrentWindow().setAlwaysOnTop(alwaysOnTop))
    }
  }, [alwaysOnTop, mounted])
  useEffect(() => { if (mounted) localStorage.setItem("app-tax-auto-reminder", String(taxAutoReminder)) }, [taxAutoReminder, mounted])
  useEffect(() => { if (mounted) localStorage.setItem("app-view-mode-pref", JSON.stringify(viewModePreference)) }, [viewModePreference, mounted])

  const setViewMode = (key: string, mode: "list" | "quadrant") => {
    setViewModePreference(prev => ({ ...prev, [key]: mode }))
  }

  if (!mounted) return null

  return (
    <SettingsContext.Provider value={{ showCategoryCount, setShowCategoryCount, alwaysOnTop, setAlwaysOnTop, taxAutoReminder, setTaxAutoReminder, viewModePreference, setViewMode }}>
      {children}
    </SettingsContext.Provider>
  )
}

export function useSettings() {
  const ctx = useContext(SettingsContext)
  if (!ctx) throw new Error("useSettings must be used within SettingsProvider")
  return ctx
}
