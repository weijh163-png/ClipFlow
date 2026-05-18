import { createContext, useContext, useState, useEffect, ReactNode } from "react"

export interface TaxLink { id: string; title: string; url: string }

export const DEFAULT_TAX_LINKS: TaxLink[] = [
  { id: "link-js", title: "江苏省电子税务局", url: "https://etax.jiangsu.chinatax.gov.cn/" },
  { id: "link-gs", title: "甘肃省电子税务局", url: "https://etax.gansu.chinatax.gov.cn" },
  { id: "link-qd", title: "青岛市电子税务局", url: "https://etax.qingdao.chinatax.gov.cn/portal/" },
]

interface SettingsContextType {
  showCategoryCount: boolean
  setShowCategoryCount: (v: boolean) => void
  alwaysOnTop: boolean
  setAlwaysOnTop: (v: boolean) => void
  autoOpacity: boolean
  setAutoOpacity: (v: boolean) => void
  desktopSticker: boolean
  setDesktopSticker: (v: boolean) => void
  smartHide: boolean
  setSmartHide: (v: boolean) => void
  smartHideDelay: number
  setSmartHideDelay: (v: number) => void
  taxAutoReminder: boolean
  setTaxAutoReminder: (v: boolean) => void
  viewModePreference: Record<string, "list" | "quadrant">
  setViewMode: (key: string, mode: "list" | "quadrant") => void
  globalDefaultTaxLinks: TaxLink[]
  setGlobalDefaultTaxLinks: (links: TaxLink[]) => void
}

const SettingsContext = createContext<SettingsContextType | undefined>(undefined)

export function SettingsProvider({ children }: { children: ReactNode }) {
  const [showCategoryCount, setShowCategoryCount] = useState(false)
  const [alwaysOnTop, setAlwaysOnTop] = useState(false)
  const [autoOpacity, setAutoOpacity] = useState(false)
  const [desktopSticker, setDesktopSticker] = useState(false)
  const [smartHide, setSmartHide] = useState(false)
  const [smartHideDelay, setSmartHideDelay] = useState(10)
  const [taxAutoReminder, setTaxAutoReminder] = useState(true)
  const [viewModePreference, setViewModePreference] = useState<Record<string, "list" | "quadrant">>({})
  const [globalDefaultTaxLinks, setGlobalDefaultTaxLinks] = useState<TaxLink[]>(DEFAULT_TAX_LINKS)
  const [mounted, setMounted] = useState(false)

  useEffect(() => {
    setMounted(true)
    const get = (k: string) => localStorage.getItem(k)
    const sc = get("app-show-category-count")
    const at = get("app-always-on-top")
    const ao = get("app-auto-opacity")
    const tr = get("app-tax-auto-reminder")
    const vm = get("app-view-mode-pref")
    const gl = get("app-global-tax-links")
    if (sc !== null) setShowCategoryCount(sc === "true")
    if (at !== null) setAlwaysOnTop(at === "true")
    if (ao !== null) setAutoOpacity(ao === "true")
    const ds = get("app-desktop-sticker"); if (ds !== null) setDesktopSticker(ds === "true")
    const sh = get("app-smart-hide"); const shd = get("app-smart-hide-delay")
    if (sh !== null) setSmartHide(sh === "true")
    if (shd !== null) setSmartHideDelay(parseInt(shd))
    if (tr !== null) setTaxAutoReminder(tr === "true")
    if (vm !== null) try { setViewModePreference(JSON.parse(vm)) } catch (_) {}
    if (gl !== null) try { setGlobalDefaultTaxLinks(JSON.parse(gl)) } catch (_) {}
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
  useEffect(() => { if (mounted) localStorage.setItem("app-global-tax-links", JSON.stringify(globalDefaultTaxLinks)) }, [globalDefaultTaxLinks, mounted])
  useEffect(() => { if (mounted) localStorage.setItem("app-auto-opacity", String(autoOpacity)) }, [autoOpacity, mounted])
  useEffect(() => {
    if (mounted) { localStorage.setItem("app-desktop-sticker", String(desktopSticker)); import("@tauri-apps/api/window").then(({ getCurrentWindow }) => getCurrentWindow().setAlwaysOnBottom(desktopSticker)) }
  }, [desktopSticker, mounted])
  useEffect(() => { if (mounted) localStorage.setItem("app-smart-hide", String(smartHide)) }, [smartHide, mounted])
  useEffect(() => { if (mounted) localStorage.setItem("app-smart-hide-delay", String(smartHideDelay)) }, [smartHideDelay, mounted])

  const setViewMode = (key: string, mode: "list" | "quadrant") => {
    setViewModePreference(prev => ({ ...prev, [key]: mode }))
  }

  if (!mounted) return null

  return (
    <SettingsContext.Provider value={{ showCategoryCount, setShowCategoryCount, alwaysOnTop, setAlwaysOnTop, autoOpacity, setAutoOpacity, desktopSticker, setDesktopSticker, smartHide, setSmartHide, smartHideDelay, setSmartHideDelay, taxAutoReminder, setTaxAutoReminder, viewModePreference, setViewMode, globalDefaultTaxLinks, setGlobalDefaultTaxLinks }}>
      {children}
    </SettingsContext.Provider>
  )
}

export function useSettings() {
  const ctx = useContext(SettingsContext)
  if (!ctx) throw new Error("useSettings must be used within SettingsProvider")
  return ctx
}
