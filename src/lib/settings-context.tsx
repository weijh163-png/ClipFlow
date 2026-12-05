import { createContext, useContext, useState, useEffect, ReactNode } from "react"

export interface TaxLink { id: string; title: string; url: string }

export const DEFAULT_TAX_LINKS: TaxLink[] = [
  { id: "link-js", title: "江苏省电子税务局", url: "https://etax.jiangsu.chinatax.gov.cn/" },
  { id: "link-gs", title: "甘肃省电子税务局", url: "https://etax.gansu.chinatax.gov.cn" },
  { id: "link-qd", title: "青岛市电子税务局", url: "https://etax.qingdao.chinatax.gov.cn/portal/" },
]

interface SettingsContextType {
  showCategoryCount: boolean; setShowCategoryCount: (v: boolean) => void
  alwaysOnTop: boolean; setAlwaysOnTop: (v: boolean) => void
  quickAccessEnabled: boolean; setQuickAccessEnabled: (v: boolean) => void
  autoOpacity: boolean; setAutoOpacity: (v: boolean) => void
  desktopSticker: boolean; setDesktopSticker: (v: boolean) => void
  smartHide: boolean; setSmartHide: (v: boolean) => void
  smartHideDelay: number; setSmartHideDelay: (v: number) => void
  clipboardMaxItems: number; setClipboardMaxItems: (v: number) => void
  clipboardRetentionDays: number; setClipboardRetentionDays: (v: number) => void
  aiClipboardEnabled: boolean; setAiClipboardEnabled: (v: boolean) => void
  aiClipboardVisible: boolean; setAiClipboardVisible: (v: boolean) => void
  autoLaunch: boolean; setAutoLaunch: (v: boolean) => void
  taxAutoReminder: boolean; setTaxAutoReminder: (v: boolean) => void
  viewModePreference: Record<string, "list" | "quadrant">
  setViewMode: (key: string, mode: "list" | "quadrant") => void
  globalDefaultTaxLinks: TaxLink[]
  setGlobalDefaultTaxLinks: (links: TaxLink[]) => void
}

const SettingsContext = createContext<SettingsContextType | undefined>(undefined)

// 同步读取，首次渲染即返回正确值
function readBool(key: string, fallback: boolean): boolean {
  try { const v = localStorage.getItem(key); return v !== null ? v === "true" : fallback } catch (_) { return fallback }
}
function readNum(key: string, fallback: number): number {
  try { const v = localStorage.getItem(key); return v !== null ? parseInt(v) || fallback : fallback } catch (_) { return fallback }
}
function readJson<T>(key: string, fallback: T): T {
  try { const v = localStorage.getItem(key); return v !== null ? JSON.parse(v) : fallback } catch (_) { return fallback }
}

export function SettingsProvider({ children }: { children: ReactNode }) {
  const [showCategoryCount, setShowCategoryCount] = useState(() => readBool("app-show-category-count", false))
  const [alwaysOnTop, setAlwaysOnTop] = useState(() => readBool("app-always-on-top", false))
  const [quickAccessEnabled, setQuickAccessEnabled] = useState(() => readBool("app-quick-access-enabled", false))
  const [autoOpacity, setAutoOpacity] = useState(() => readBool("app-auto-opacity", false))
  const [desktopSticker, setDesktopSticker] = useState(() => readBool("app-desktop-sticker", false))
  const [smartHide, setSmartHide] = useState(() => readBool("app-smart-hide", false))
  const [smartHideDelay, setSmartHideDelay] = useState(() => readNum("app-smart-hide-delay", 10))
  const [clipboardMaxItems, setClipboardMaxItems] = useState(() => readNum("app-clipboard-max-items", 100))
  const [clipboardRetentionDays, setClipboardRetentionDays] = useState(() => readNum("app-clipboard-retention-days", 30))
  const [aiClipboardEnabled, setAiClipboardEnabled] = useState(() => readBool("app-ai-clipboard-enabled", false))
  const [aiClipboardVisible, setAiClipboardVisible] = useState(() => readBool("app-ai-clipboard-visible", false))
  const [autoLaunch, setAutoLaunch] = useState(() => readBool("app-auto-launch", false))
  const [taxAutoReminder, setTaxAutoReminder] = useState(() => readBool("app-tax-auto-reminder", true))
  const [viewModePreference, setViewModePreference] = useState<Record<string, "list" | "quadrant">>(() => readJson("app-view-mode-pref", {}))
  const [globalDefaultTaxLinks, setGlobalDefaultTaxLinks] = useState<TaxLink[]>(() => readJson("app-global-tax-links", DEFAULT_TAX_LINKS))

  // 副作用：窗口 API 调用（延迟到浏览器就绪）
  useEffect(() => {
    import("@tauri-apps/api/window").then(({ getCurrentWindow }) => {
      getCurrentWindow().setAlwaysOnTop(alwaysOnTop)
      if (desktopSticker) getCurrentWindow().setAlwaysOnBottom(true)
    }).catch(() => {})
  }, []) // 仅首次

  // 持久化写入
  useEffect(() => { try { localStorage.setItem("app-show-category-count", String(showCategoryCount)) } catch (_) {} }, [showCategoryCount])
  useEffect(() => {
    try { localStorage.setItem("app-always-on-top", String(alwaysOnTop)) } catch (_) {}
    import("@tauri-apps/api/window").then(({ getCurrentWindow }) => getCurrentWindow().setAlwaysOnTop(alwaysOnTop)).catch(() => {})
  }, [alwaysOnTop])
  useEffect(() => { try { localStorage.setItem("app-quick-access-enabled", String(quickAccessEnabled)) } catch (_) {} }, [quickAccessEnabled])
  useEffect(() => { try { localStorage.setItem("app-auto-opacity", String(autoOpacity)) } catch (_) {} }, [autoOpacity])
  useEffect(() => {
    try { localStorage.setItem("app-desktop-sticker", String(desktopSticker)) } catch (_) {}
    import("@tauri-apps/api/window").then(({ getCurrentWindow }) => getCurrentWindow().setAlwaysOnBottom(desktopSticker)).catch(() => {})
  }, [desktopSticker])
  useEffect(() => { try { localStorage.setItem("app-smart-hide", String(smartHide)) } catch (_) {} }, [smartHide])
  useEffect(() => { try { localStorage.setItem("app-smart-hide-delay", String(smartHideDelay)) } catch (_) {} }, [smartHideDelay])
  useEffect(() => { try { localStorage.setItem("app-clipboard-max-items", String(clipboardMaxItems)) } catch (_) {} }, [clipboardMaxItems])
  useEffect(() => { try { localStorage.setItem("app-clipboard-retention-days", String(clipboardRetentionDays)) } catch (_) {} }, [clipboardRetentionDays])
  useEffect(() => { try { localStorage.setItem("app-ai-clipboard-enabled", String(aiClipboardEnabled)) } catch (_) {} }, [aiClipboardEnabled])
  useEffect(() => { try { localStorage.setItem("app-ai-clipboard-visible", String(aiClipboardVisible)) } catch (_) {} }, [aiClipboardVisible])
  useEffect(() => {
    try { localStorage.setItem("app-auto-launch", String(autoLaunch)) } catch (_) {}
    import("@tauri-apps/plugin-autostart").then(m => {
      if (autoLaunch) m.enable().catch(() => {})
      else m.disable().catch(() => {})
    }).catch(() => {})
  }, [autoLaunch])
  useEffect(() => { try { localStorage.setItem("app-tax-auto-reminder", String(taxAutoReminder)) } catch (_) {} }, [taxAutoReminder])
  useEffect(() => { try { localStorage.setItem("app-view-mode-pref", JSON.stringify(viewModePreference)) } catch (_) {} }, [viewModePreference])
  useEffect(() => { try { localStorage.setItem("app-global-tax-links", JSON.stringify(globalDefaultTaxLinks)) } catch (_) {} }, [globalDefaultTaxLinks])

  const setViewMode = (key: string, mode: "list" | "quadrant") => {
    setViewModePreference(prev => ({ ...prev, [key]: mode }))
  }

  return (
    <SettingsContext.Provider value={{ clipboardMaxItems, setClipboardMaxItems, clipboardRetentionDays, setClipboardRetentionDays, aiClipboardEnabled, setAiClipboardEnabled, aiClipboardVisible, setAiClipboardVisible, autoLaunch, setAutoLaunch, showCategoryCount, setShowCategoryCount, alwaysOnTop, setAlwaysOnTop, quickAccessEnabled, setQuickAccessEnabled, autoOpacity, setAutoOpacity, desktopSticker, setDesktopSticker, smartHide, setSmartHide, smartHideDelay, setSmartHideDelay, taxAutoReminder, setTaxAutoReminder, viewModePreference, setViewMode, globalDefaultTaxLinks, setGlobalDefaultTaxLinks }}>
      {children}
    </SettingsContext.Provider>
  )
}

export function useSettings() {
  const ctx = useContext(SettingsContext)
  if (!ctx) throw new Error("useSettings must be used within SettingsProvider")
  return ctx
}
