import { useState, useEffect } from "react"
import { motion, AnimatePresence, useReducedMotion } from "framer-motion"
import { invoke } from "@tauri-apps/api/core"
import { getCurrentWindow } from "@tauri-apps/api/window"
import {
  ClipboardList, CheckSquare, Settings, Sparkles, X,
  Download, Upload, Palette, Check, ChevronDown, Pin, FolderPlus, Trash2, Power,
  Layout, ChevronRight, Building2, ReceiptText, Camera, Printer, Scale, Newspaper,
} from "lucide-react"
import { listen } from "@tauri-apps/api/event"
import { save, open } from "@tauri-apps/plugin-dialog"
import { writeTextFile, readTextFile, mkdir } from "@tauri-apps/plugin-fs"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Sheet, SheetContent, SheetHeader, SheetTitle, SheetTrigger } from "@/components/ui/sheet"
import { Switch } from "@/components/ui/switch"
import { ClipboardHistory, useClipboardRecorder } from "@/components/clipboard-history"
import { AISettingsPanel } from "@/components/ai-settings-panel"
import { NotesPanel } from "@/components/notes-panel"
import TaskManager from "@/components/task-manager"
import { useTheme, themes, type ThemeName } from "@/lib/theme-context"
import { useSettings } from "@/lib/settings-context"
import { AboutDialog } from "@/components/about-dialog"
import { APP_INFO } from "@/lib/app-info"
import { useSmartHide } from "@/hooks/use-smart-hide"
import { TaskReminder } from "@/components/task-reminder"
import { ShortcutInput } from "@/components/shortcut-input"
import { useDesktopSettings } from "@/lib/quick-access"
import { QuickAccessPopover } from "@/components/quick-access-popover"

const modules = [
  { key: "clipboard", label: "剪切板", Icon: ClipboardList },
  { key: "todo", label: "待办", Icon: CheckSquare },
  { key: "snippets", label: "便签", Icon: Layout },
] as const
type ActiveModule = typeof modules[number]["key"]

function hideIdleMainWindow() {
  void invoke("hide_main_window").catch(() => {})
}

export default function MainApp() {
  useClipboardRecorder()
  const reducedMotion = useReducedMotion()
  const [activeModule, setActiveModule] = useState<ActiveModule>("todo")
  const [settingsOpen, setSettingsOpen] = useState(false)
  const [stockEntryVisible, setStockEntryVisible] = useState<boolean | null>(null)
  const [stockEntrySaving, setStockEntrySaving] = useState(false)
  const [stockEntryError, setStockEntryError] = useState("")
  const [aiSettingsOpen, setAiSettingsOpen] = useState(false)
  const [skinOpen, setSkinOpen] = useState(false)
  const [aboutOpen, setAboutOpen] = useState(false)
  const [windowSettingsOpen, setWindowSettingsOpen] = useState(false)
  const [shutdownTime, setShutdownTime] = useState("")
  const [shutdownScheduled, setShutdownScheduled] = useState(false)
  const [shortcutToggle, setShortcutToggle] = useState("Alt+C")
  const [shortcutScreenshot, setShortcutScreenshot] = useState("Ctrl+Shift+X")
  const [shortcutAiReply, setShortcutAiReply] = useState("Alt+Z")
  const [shortcutLookup, setShortcutLookup] = useState("")
  const [shortcutDisplayOff, setShortcutDisplayOff] = useState("Ctrl+Alt+O")
  const [aiEntryOn, setAiEntryOn] = useState(() => localStorage.getItem("clipboard-ai-entry") !== "0")
  const [preferredScreenshot, setPreferredScreenshot] = useState("Ctrl+Shift+X")
  const [shortcutError, setShortcutError] = useState("")
  const [screenshotError, setScreenshotError] = useState("")
  const [newsError, setNewsError] = useState("")
  const [desktopAccess, updateDesktopAccess] = useDesktopSettings()
  const [desktopAccessError, setDesktopAccessError] = useState('')

  useEffect(() => {
    if (!settingsOpen || stockEntryVisible !== null) return
    let active = true
    invoke<boolean>("stock_entry_visible").then(visible => {
      if (active) { setStockEntryVisible(visible); setStockEntryError("") }
    }).catch(error => { if (active) setStockEntryError(String(error)) })
    return () => { active = false }
  }, [settingsOpen, stockEntryVisible])

  const updateStockEntry = async (visible: boolean) => {
    setStockEntrySaving(true)
    setStockEntryError("")
    try {
      setStockEntryVisible(await invoke<boolean>("stock_set_entry_visible", {visible}))
    } catch (error) {
      setStockEntryError(String(error))
    } finally {
      setStockEntrySaving(false)
    }
  }

  useEffect(() => {
    invoke("get_shortcut_config").then((cfg: any) => {
      if (cfg?.toggle) setShortcutToggle(cfg.toggle)
      if (typeof cfg?.screenshot === "string") setShortcutScreenshot(cfg.screenshot)
      if (cfg?.screenshot_preferred) setPreferredScreenshot(cfg.screenshot_preferred)
      if (typeof cfg?.ai_reply === "string") setShortcutAiReply(cfg.ai_reply)
      if (typeof cfg?.business_lookup === "string") setShortcutLookup(cfg.business_lookup)
      if (typeof cfg?.display_off === "string") setShortcutDisplayOff(cfg.display_off)
    }).catch(() => {})
  }, [])
  const updateShortcut = async (action: "toggle" | "screenshot" | "ai_reply" | "display_off" | "business_lookup", value: string) => {
    try {
      const active = await invoke<string>("update_global_shortcut", { action, newShortcut: value })
      if (action === "toggle") setShortcutToggle(active)
      else if (action === "ai_reply") setShortcutAiReply(active)
      else if (action === "business_lookup") setShortcutLookup(active)
      else if (action === "display_off") setShortcutDisplayOff(active)
      else {
        setShortcutScreenshot(active)
        setPreferredScreenshot(value)
      }
      setShortcutError("")
    } catch (error) {
      setShortcutError(String(error))
    }
  }

  const handleScreenshot = () => {
    setScreenshotError("")
    setSettingsOpen(false)
    window.setTimeout(() => {
      invoke("trigger_screenshot").catch(error => {
        setScreenshotError(String(error))
        setSettingsOpen(true)
      })
    }, 300)
  }

  const handleScheduleShutdown = async () => {
    if (!shutdownTime) return
    const target = new Date(shutdownTime)
    const diffMin = Math.max(1, Math.round((target.getTime() - Date.now()) / 60000))
    await invoke("schedule_shutdown", { minutes: diffMin })
    setShutdownScheduled(true)
  }
  const handleCancelShutdown = async () => {
    await invoke("cancel_shutdown")
    setShutdownScheduled(false)
    setShutdownTime("")
  }
  const [batchFolderOpen, setBatchFolderOpen] = useState(false)
  const [folderPrefix, setFolderPrefix] = useState("")
  const [folderCount, setFolderCount] = useState(1)

  const handleBatchCreateFolders = async () => {
    if (!folderPrefix || folderCount < 1) return
    const path = await open({ directory: true })
    if (!path) return
    for (let i = 1; i <= folderCount; i++) {
      try { await mkdir(`${path}/${folderPrefix}${i}`) } catch (_) {}
    }
    setBatchFolderOpen(false); setFolderPrefix(""); setFolderCount(1)
  }

  const { theme, setTheme } = useTheme()
  const { clipboardMaxItems, setClipboardMaxItems, clipboardRetentionDays, setClipboardRetentionDays, aiClipboardEnabled, setAiClipboardEnabled, aiClipboardVisible, setAiClipboardVisible, taxAutoReminder, setTaxAutoReminder, alwaysOnTop, setAlwaysOnTop, quickAccessEnabled, setQuickAccessEnabled, autoLaunch, setAutoLaunch, autoOpacity, setAutoOpacity, desktopSticker, setDesktopSticker, showCategoryCount, setShowCategoryCount, smartHide, setSmartHide, smartHideDelay, setSmartHideDelay } = useSettings()

  useEffect(() => {
    invoke('set_quick_access_desktop', { enabled: desktopAccess.enabled }).then(() => setDesktopAccessError('')).catch(error => setDesktopAccessError(String(error)))
  }, [desktopAccess.enabled])
  useSmartHide({ enabled: smartHide, delayMinutes: smartHideDelay, onIdle: hideIdleMainWindow })

  // Ctrl+Shift+V 快捷呼出剪贴板
  useEffect(() => {
    const unlisten = listen("switch-to-clipboard", () => setActiveModule("clipboard"))
    return () => { unlisten.then(f => f()) }
  }, [])
  useEffect(() => {
    const unlisten = listen<string>("view-todo-task", event => {
      sessionStorage.setItem("view-todo-task", event.payload)
      setActiveModule("todo")
    })
    return () => { unlisten.then(f => f()) }
  }, [])

  const themeColors: Record<ThemeName, string> = {
    light: "bg-slate-100 ring-slate-400",
    metal: "bg-slate-200 ring-slate-400",
    fresh: "bg-sky-200 ring-sky-400",
    sunny: "bg-amber-200 ring-amber-400",
    sand: "bg-amber-100 ring-amber-400",
    bailu: "bg-slate-100 ring-slate-300",
    forest: "bg-emerald-800 ring-emerald-500",
    transparent: "bg-white/10 ring-white/20",
  }

  const handleExport = async () => {
    const filePath = await save({
      defaultPath: `backup-${new Date().toISOString().slice(0, 10)}.json`,
      filters: [{ name: "JSON", extensions: ["json"] }],
    })
    if (!filePath) return
    const { exportAllData } = await import("@/lib/db")
    const json = await exportAllData()
    await writeTextFile(filePath, json)
  }

  const handleImport = async () => {
    const filePath = await open({
      filters: [{ name: "JSON", extensions: ["json"] }],
    })
    if (!filePath) return
    const text = await readTextFile(filePath as string)
    const { importAllData } = await import("@/lib/db")
    await importAllData(text)
    window.location.reload()
  }

  const handleCloseMainWindow = async () => {
    try {
      await invoke("hide_main_window")
    } catch (error) {
      console.error("隐藏主窗口失败", error)
      await getCurrentWindow().hide().catch((fallbackError) => {
        console.error("窗口隐藏兜底失败", fallbackError)
      })
    }
  }

  return (
    <div className="h-screen flex flex-col bg-background text-foreground transition-colors duration-300 overflow-hidden [font-family:'Segoe_UI','Microsoft_YaHei_UI',system-ui,sans-serif]">
      {/* 自定义标题栏 */}
      <div
        data-tauri-drag-region
        className="flex items-center justify-between h-9 px-3 select-none shrink-0"
      >
        <div className="flex items-center gap-2">
          <ClipboardList className="h-3.5 w-3.5 text-primary" />
          <span className="text-xs font-semibold text-foreground">财务小秘书</span>
        </div>
        <div className="flex items-center gap-0.5">
          {/* 窗口置顶 */}
          <button
            onClick={() => setAlwaysOnTop(!alwaysOnTop)}
            className={`h-7 w-7 rounded-full flex items-center justify-center transition-colors duration-150 ${
              alwaysOnTop
                ? "bg-accent/15 text-accent"
                : "text-foreground/35 hover:text-foreground/60"
            }`}
            title={alwaysOnTop ? "取消置顶" : "窗口置顶"}>
            <Pin className={`h-3.5 w-3.5 transition-opacity duration-150 ${alwaysOnTop ? "opacity-100" : "opacity-35"}`} />
          </button>
          {quickAccessEnabled && <QuickAccessPopover />}
          <Sheet open={settingsOpen} onOpenChange={setSettingsOpen}>
            <SheetTrigger asChild>
              <Button
                variant="ghost"
                size="icon"
                aria-label="打开设置" data-motion="settings"
                className="h-7 w-7 rounded-lg hover:bg-secondary [&:not(:hover)]:opacity-50 transition-opacity"
              >
                <Settings className="h-3.5 w-3.5" />
              </Button>
            </SheetTrigger>
            <SheetContent className="w-64">
              <SheetHeader>
                <SheetTitle className="flex items-center gap-2">
                  <Settings className="h-4 w-4" />
                  设置
                </SheetTitle>
              </SheetHeader>
              <div className="flex-1 min-h-0 flex flex-col gap-2 overflow-y-auto pr-1">
                {/* ═══ 卡片1: 常规设置 ═══ */}
                <div className="rounded-xl border bg-card/60 shadow-sm">
                  <p className="text-xs text-muted-foreground px-4 pt-3 pb-1.5">常规设置</p>
                  <div className="divide-y divide-border/20">
                    {/* 换肤 */}
                    <div className="px-4 py-2.5">
                      <button
                        onClick={() => setSkinOpen(!skinOpen)}
                        className="w-full flex items-center justify-between text-xs hover:opacity-80">
                        <span className="flex items-center gap-1.5"><Palette className="h-3 w-3 text-muted-foreground" />换肤</span>
                        <span className="flex items-center gap-1 text-xs text-muted-foreground/50">
                          {themes[theme].name}
                          <motion.span animate={{ rotate: skinOpen ? 180 : 0 }} transition={{ duration: 0.2 }}>
                            <ChevronDown className="h-3 w-3" />
                          </motion.span>
                        </span>
                      </button>
                      <AnimatePresence initial={false}>
                        {skinOpen && (
                          <motion.div initial={{ height: 0, opacity: 0 }} animate={{ height: "auto", opacity: 1 }}
                            exit={{ height: 0, opacity: 0 }} transition={{ duration: 0.15 }} className="overflow-hidden">
                            <div className="pt-2 space-y-0.5">
                              {(Object.keys(themes) as ThemeName[]).map((t) => {
                                const active = theme === t
                                return (
                                  <motion.button key={t} whileTap={{ scale: 0.97 }} onClick={() => setTheme(t)}
                                    className={`w-full flex items-center gap-1.5 rounded-md px-2 py-1 text-left text-xs transition-colors ${active ? "bg-primary/10" : "hover:bg-secondary/50"}`}>
                                    <span className="flex-1">{themes[t].name}</span>
                                    {active && <Check className="h-3 w-3 text-primary" />}
                                  </motion.button>
                                )
                              })}
                            </div>
                          </motion.div>
                        )}
                      </AnimatePresence>
                    </div>
                    {/* 窗口设置入口 */}
                    <div onClick={() => setWindowSettingsOpen(true)} className="px-4 py-2.5 flex items-center justify-between cursor-pointer hover:bg-secondary/30 transition-colors">
                      <span className="flex items-center gap-1.5 text-xs"><Layout className="h-3 w-3 text-muted-foreground" />窗口</span>
                      <ChevronRight className="h-3 w-3 text-muted-foreground/30" />
                    </div>
                    {[
                      { k: "开机自动启动", v: autoLaunch, fn: setAutoLaunch },
                      { k: "税务申报自动提醒", v: taxAutoReminder, fn: setTaxAutoReminder },
                    ].map(item => (
                      <div key={item.k} className="px-4 py-2.5 flex items-center justify-between">
                        <span className="text-xs">{item.k}</span>
                        <Switch checked={item.v} onCheckedChange={item.fn} className="scale-75" />
                      </div>
                    ))}
                    <div className="px-4 py-2.5">
                      <label htmlFor="stock-entry-visible" className="flex items-center justify-between gap-2 text-xs">
                        <span>显示 AI 股票研判</span>
                        <Switch id="stock-entry-visible" checked={stockEntryVisible === true}
                          disabled={stockEntryVisible === null || stockEntrySaving} onCheckedChange={updateStockEntry} className="scale-75" />
                      </label>
                      <p className="text-[11px] text-muted-foreground">关闭时隐藏百宝箱入口，并收起研判窗口。</p>
                      {stockEntryError && <p role="alert" className="text-xs text-destructive">{stockEntryError}</p>}
                    </div>
                  </div>
                </div>

                {/* ═══ 卡片2: 百宝箱 ═══ */}
                <div className="rounded-xl border bg-card/60 shadow-sm">
                  <p className="text-xs text-muted-foreground px-4 pt-3 pb-1.5">百宝箱</p>
                  <div className="divide-y divide-border/20">
                    {/* 灵犀对账 — 行内点击 */}
                    <div onClick={() => invoke("open_bank_recon").catch(console.error)} className="px-4 py-2.5 flex items-center justify-between cursor-pointer hover:bg-secondary/30 transition-colors">
                      <span className="flex items-center gap-1.5 text-xs"><Building2 className="h-3 w-3 text-primary" />灵犀对账</span>
                      <ChevronRight className="h-3 w-3 text-muted-foreground/30" />
                    </div>
                    {/* 发票对账 — 行内点击 */}
                    <div onClick={() => invoke("open_invoice_recon").catch(console.error)} className="px-4 py-2.5 flex items-center justify-between cursor-pointer hover:bg-secondary/30 transition-colors">
                      <span className="flex items-center gap-1.5 text-xs"><ReceiptText className="h-3 w-3 text-primary" />发票对账</span>
                      <ChevronRight className="h-3 w-3 text-muted-foreground/30" />
                    </div>
                    {stockEntryVisible && <button onClick={() => invoke("stock_open").catch(error => setStockEntryError(String(error)))} className="w-full px-4 py-2.5 flex items-center justify-between text-left hover:bg-secondary/30 transition-colors">
                      <span className="flex items-center gap-1.5 text-xs"><Sparkles className="h-3 w-3 text-primary" />AI 股票研判</span>
                      <ChevronRight className="h-3 w-3 text-muted-foreground/30" />
                    </button>}
                    <div onClick={() => invoke("open_knowledge_graph").catch(console.error)} className="px-4 py-2.5 flex items-center justify-between cursor-pointer hover:bg-secondary/30 transition-colors">
                      <span className="flex items-center gap-1.5 text-xs"><Sparkles className="h-3 w-3 text-primary" />语义知识库</span>
                      <ChevronRight className="h-3 w-3 text-muted-foreground/30" />
                    </div>
                    <div className="flex items-center px-4 py-2 gap-1">
                      <button onClick={handleScreenshot} className="flex items-center flex-1 gap-1.5 text-xs text-left hover:text-primary">
                        <Camera className="h-3 w-3 text-primary" />截图与标注
                      </button>
                      <button title="查看挂图、继续标注" onClick={() => {setScreenshotError(""); void invoke("shot_line",{action:"open"}).catch(e=>setScreenshotError(String(e)))}}
                        className="flex gap-1 items-center text-xs rounded-md bg-secondary/60 px-2 py-1 hover:text-primary">
                        <Pin className="h-3 w-3" />晾衣架
                      </button>
                    </div>
                    {screenshotError && <p role="alert" className="px-4 pb-2 text-xs text-destructive">截图启动失败：{screenshotError}</p>}
                    <button onClick={() => invoke("open_batch_print").catch(console.error)} className="w-full px-4 py-2.5 flex items-center justify-between text-left hover:bg-secondary/30 transition-colors">
                      <span className="flex items-center gap-1.5 text-xs"><Printer className="h-3 w-3 text-primary" />批量打印</span>
                      <ChevronRight className="h-3 w-3 text-muted-foreground/30" />
                    </button>
                    {/* 批量创建文件夹 — 行内点击 */}
                    <div onClick={() => setBatchFolderOpen(true)} className="px-4 py-2.5 flex items-center justify-between cursor-pointer hover:bg-secondary/30 transition-colors">
                      <span className="flex items-center gap-1.5 text-xs"><FolderPlus className="h-3 w-3 text-primary" />批量创建文件夹</span>
                      <ChevronRight className="h-3 w-3 text-muted-foreground/30" />
                    </div>
                    {/* 定时关机 */}
                    <div className="px-4 py-2.5">
                      <div className="flex items-center gap-1.5 mb-2"><Power className="h-3 w-3 text-orange-500" /><span className="text-xs font-medium">定时关机</span></div>
                      <div className="flex items-center gap-2">
                        <input type="datetime-local" value={shutdownTime}
                          onFocus={e => { if (!shutdownTime) { const now = new Date(); setShutdownTime(now.getFullYear()+'-'+String(now.getMonth()+1).padStart(2,'0')+'-'+String(now.getDate()).padStart(2,'0')+'T'+String(now.getHours()).padStart(2,'0')+':'+String(now.getMinutes()).padStart(2,'0')) }}}
                          onChange={e => setShutdownTime(e.target.value)}
                          className="flex-1 bg-secondary/50 text-xs rounded px-1.5 py-1 border border-border/50 outline-none focus:ring-1 focus:ring-primary/50 [color-scheme:dark]" />
                        {shutdownScheduled ? (
                          <Button variant="ghost" size="sm" className="h-6 text-xs text-destructive shrink-0 px-1.5" onClick={handleCancelShutdown}>取消</Button>
                        ) : (
                          <Button variant="default" size="sm" className="h-6 text-xs shrink-0 px-2" onClick={handleScheduleShutdown} disabled={!shutdownTime}>设定</Button>
                        )}
                      </div>
                    </div>
                  </div>
                </div>

                <div className="rounded-xl border bg-card/60 shadow-sm">
                  <p className="text-xs text-muted-foreground px-4 pt-3 pb-1.5">AI 效率工具</p>
                  <div className="divide-y divide-border/20">
                    <div className="px-4 py-2.5 flex items-center justify-between gap-2">
                      <div><p className="text-xs">AI 魔术剪贴板</p><p className="text-[10px] text-muted-foreground">手动整理、提取与去敏</p></div>
                      <Switch checked={aiClipboardEnabled} onCheckedChange={value => { setAiClipboardEnabled(value); if (!value) setAiClipboardVisible(false) }} className="scale-75" />
                    </div>
                    <div className="px-4 py-2.5 flex items-center justify-between gap-2">
                      <span className="text-xs">在 AI 处理中显示额外文字操作</span>
                      <Switch checked={aiClipboardVisible && aiClipboardEnabled} disabled={!aiClipboardEnabled} onCheckedChange={setAiClipboardVisible} className="scale-75" />
                    </div>
                    <div onClick={() => { setSettingsOpen(false); invoke("dc_open").catch(console.error) }} className="px-4 py-2.5 flex items-center justify-between cursor-pointer hover:bg-secondary/30 transition-colors">
                      <div>
                        <p className="text-xs flex items-center gap-1.5"><Scale className="h-3 w-3 text-primary" />AI 决策委员会</p>
                        <p className="text-[10px] text-muted-foreground">多 AI 专家讨论 · 证据审查 · 人工裁决</p>
                      </div>
                      <ChevronRight className="h-3 w-3 text-muted-foreground/30" />
                    </div>
                    <button type="button" onClick={() => {
                      setNewsError("")
                      setSettingsOpen(false)
                      void invoke("open_ai_news").catch(error => {
                        setNewsError(String(error))
                        setSettingsOpen(true)
                      })
                    }} className="w-full px-4 py-2.5 flex items-center justify-between text-left hover:bg-secondary/30 transition-colors">
                      <span className="flex items-center gap-1.5 text-xs"><Newspaper className="h-3 w-3 text-primary" />AI 资讯</span>
                      <ChevronRight className="h-3 w-3 text-muted-foreground/30" />
                    </button>
                    {newsError && <p role="alert" className="px-4 py-2 text-xs text-destructive">打开 AI 资讯失败：{newsError}</p>}
                    <button className="w-full px-4 py-2.5 text-left text-xs text-primary hover:bg-secondary/30" onClick={() => { setSettingsOpen(false); setAiSettingsOpen(true) }}>配置 AI 服务</button>
                  </div>
                </div>

                {/* ═══ 卡片3: 数据管理 ═══ */}
                <div className="rounded-xl border bg-card/60 shadow-sm">
                  <p className="text-xs text-muted-foreground/60 uppercase tracking-wider px-4 pt-3 pb-1.5">数据管理</p>
                  <div className="divide-y divide-border/20">
                    <div className="px-4 py-2.5 flex items-center justify-between">
                      <span className="text-xs">剪贴板保留条数</span>
                      <select value={clipboardMaxItems} onChange={e => setClipboardMaxItems(parseInt(e.target.value))} className="bg-secondary/50 text-xs rounded px-1.5 py-0.5 border-0 outline-none">
                        <option value={50}>50</option><option value={100}>100</option><option value={200}>200</option><option value={500}>500</option>
                      </select>
                    </div>
                    <div className="px-4 py-2.5 flex items-center justify-between">
                      <span className="text-xs">保留天数</span>
                      <select value={clipboardRetentionDays} onChange={e => setClipboardRetentionDays(parseInt(e.target.value))} className="bg-secondary/50 text-xs rounded px-1.5 py-0.5 border-0 outline-none">
                        <option value={7}>7天</option><option value={14}>14天</option><option value={30}>30天</option><option value={90}>90天</option>
                      </select>
                    </div>
                    <div className="px-4 py-2.5 flex gap-2">
                      <Button variant="outline" size="sm" className="flex-1 h-7 text-xs gap-1" onClick={handleExport}><Download className="h-3 w-3" />导出</Button>
                      <Button variant="outline" size="sm" className="flex-1 h-7 text-xs gap-1" onClick={handleImport}><Upload className="h-3 w-3" />导入</Button>
                    </div>
                  </div>
                </div>

                {/* 关于 — 底部弱化 */}
                <p onClick={() => setAboutOpen(true)} className="text-xs text-muted-foreground/30 text-center cursor-pointer hover:text-muted-foreground/50 transition-colors">
                  关于 {APP_INFO.name}
                </p>
                {/* 退出程序 */}
                <button onClick={() => invoke("quit_app")}
                  className="w-full text-xs text-muted-foreground/40 hover:text-destructive transition-colors py-1">
                  退出程序
                </button>
              </div>
            </SheetContent>
          </Sheet>
          <Button
            variant="ghost"
            size="icon"
            title="收起主窗口，程序继续在托盘运行"
            aria-label="收起主窗口"
            onMouseDown={(event) => event.stopPropagation()}
            onClick={(event) => {
              event.stopPropagation()
              void handleCloseMainWindow()
            }}
            className="h-7 w-7 rounded-lg hover:bg-destructive/10 hover:text-destructive [&:not(:hover)]:opacity-50 transition-opacity"
          >
            <X className="h-3.5 w-3.5" />
          </Button>
        </div>
      </div>

      {/* 模块切换标签 */}
      <div className="px-3 pb-2 shrink-0">
        <div className="module-switch grid grid-cols-3 rounded-xl bg-secondary/50 p-1 backdrop-blur-sm border border-border/50">
          <span className="module-indicator bg-background rounded-lg shadow-sm" aria-hidden="true"
            style={{ transform: "translateX(" + modules.findIndex(m => m.key === activeModule) * 100 + "%)" }}/>
          {modules.map(({key, label, Icon}) =>
            <Button key={key} variant="ghost" size="sm" onClick={() => setActiveModule(key)}
              aria-pressed={activeModule === key}
              className="relative gap-1.5 rounded-lg text-xs text-muted-foreground hover:text-foreground aria-pressed:text-foreground aria-pressed:hover:bg-transparent">
              <Icon className="h-3.5 w-3.5" />{label}
            </Button>
          )}
        </div>
      </div>

      {/* 选中后立即挂载新面板，不等待旧面板退场。 */}
      <div className="flex-1 overflow-hidden px-3 pb-3">
        <AnimatePresence initial={false}>
          <motion.div key={activeModule}
            initial={reducedMotion ? false : { opacity: .65, y: 5 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: .165, ease: [.18, .85, .3, 1] }}
            className={activeModule === "todo" ? "h-full overflow-auto" : "h-full rounded-xl border border-border/50 bg-card/50 p-3 backdrop-blur-sm shadow-sm"}>
            {activeModule === "clipboard" ? <ClipboardHistory /> : activeModule === "snippets" ? <NotesPanel /> : <TaskManager />}
          </motion.div>
        </AnimatePresence>
      </div>
      {/* 批量创建文件夹弹窗 */}
      <Dialog open={batchFolderOpen} onOpenChange={setBatchFolderOpen}>
        <DialogContent className="max-w-sm">
          <DialogHeader><DialogTitle className="flex items-center gap-2"><FolderPlus className="h-4 w-4" />批量创建文件夹</DialogTitle></DialogHeader>
          <div className="space-y-4 py-4">
            <div className="space-y-2">
              <Label>文件夹名称前缀</Label>
              <Input placeholder="例如：项目" value={folderPrefix} onChange={e => setFolderPrefix(e.target.value)} />
              <p className="text-xs text-muted-foreground">将创建：{folderPrefix || "项目"}1、{folderPrefix || "项目"}2...</p>
            </div>
            <div className="space-y-2">
              <Label>创建数量</Label>
              <Input type="number" min={1} max={100} value={folderCount} onChange={e => setFolderCount(parseInt(e.target.value) || 1)} />
            </div>
          </div>
          <div className="flex justify-end gap-2">
            <Button variant="outline" onClick={() => setBatchFolderOpen(false)}>取消</Button>
            <Button onClick={handleBatchCreateFolders} disabled={!folderPrefix || folderCount < 1}>选择目录并创建</Button>
          </div>
        </DialogContent>
      </Dialog>
      {/* 窗口设置二级弹窗 */}
      <Dialog open={windowSettingsOpen} onOpenChange={setWindowSettingsOpen}>
        <DialogContent className="max-w-xs max-h-[85vh] overflow-y-auto"><DialogHeader><DialogTitle className="text-base">窗口设置</DialogTitle></DialogHeader>
          <div className="space-y-3 py-3">
            <div className="rounded-lg border border-border p-3 space-y-3">
              <div className="flex items-center justify-between gap-2">
                <div><p className="text-xs font-medium">桌面快捷文件夹</p><p className="text-xs text-muted-foreground">轻量悬浮图标，点击展开快捷窗口</p></div>
                <Switch checked={desktopAccess.enabled} onCheckedChange={enabled => updateDesktopAccess({ enabled })} className="scale-75" />
              </div>
              {desktopAccess.enabled && <>
                <label className="block text-xs">闲置时不透明度 {desktopAccess.opacity}%
                  <input aria-label="桌面快捷文件夹不透明度" type="range" min="20" max="100" value={desktopAccess.opacity} onChange={event => updateDesktopAccess({ opacity: Number(event.target.value) })} className="mt-2 w-full" />
                </label>
                <label className="flex justify-between items-center text-xs">使用后自动收起<Switch checked={desktopAccess.autoHide} onCheckedChange={autoHide => updateDesktopAccess({ autoHide })} className="scale-75" /></label>
                <Button variant="outline" size="sm" className="w-full" onClick={() => void invoke('set_quick_access_desktop', { enabled: true }).catch(error => setDesktopAccessError(String(error)))}>显示 / 找回桌面面板</Button>
                <p className="text-xs text-muted-foreground">拖动图标摆放，靠边半隐藏；点击展开。与常用文件入口共用列表。</p>
              </>}
              {desktopAccessError && <p role="alert" className="text-xs text-destructive">{desktopAccessError}</p>}
            </div>
            {[{ k:"窗口置顶", d:"始终显示在最上层", v:alwaysOnTop, fn:(v:boolean)=>{if(v&&desktopSticker)setDesktopSticker(false);setAlwaysOnTop(v)} },
              { k:"常用文件入口", d:"在置顶旁显示本地文件快捷按钮", v:quickAccessEnabled, fn:setQuickAccessEnabled },
              { k:"桌面贴纸", d:"贴在桌面上，避免误触", v:desktopSticker, fn:(v:boolean)=>{if(v&&alwaysOnTop)setAlwaysOnTop(false);setDesktopSticker(v)} },
              { k:"透明度自适应", d:"鼠标离开时降低透明度", v:autoOpacity, fn:setAutoOpacity },
              { k:"显示分类数量", d:"在分类标签旁显示数量", v:showCategoryCount, fn:setShowCategoryCount },
              { k:"智能隐藏", d:"无操作后自动隐藏", v:smartHide, fn:setSmartHide },
            ].map(item => (
              <div key={item.k} className="flex items-center justify-between">
                <div><p className="text-xs font-medium">{item.k}</p><p className="text-xs text-muted-foreground">{item.d}</p></div>
                <Switch checked={item.v} onCheckedChange={item.fn} className="scale-75" />
              </div>
            ))}
            {smartHide && (
              <div className="flex items-center justify-between pl-4">
                <span className="text-xs text-muted-foreground">无操作后隐藏</span>
                <select value={smartHideDelay} onChange={e => setSmartHideDelay(parseInt(e.target.value))} className="bg-secondary/50 text-xs rounded px-1.5 py-0.5 border-0 outline-none">
                  <option value={5}>5分钟</option><option value={10}>10分钟</option><option value={15}>15分钟</option><option value={30}>30分钟</option>
                </select>
              </div>
            )}
            <div className="border-t border-border/50 pt-2 mt-1">
              <p className="text-xs text-muted-foreground/60 uppercase tracking-wider mb-1.5">全局快捷键</p>
              <div className="flex items-center justify-between py-1.5"><span className="text-xs">选中文字反查项目与客商</span><ShortcutInput value={shortcutLookup} onChange={v => { void updateShortcut("business_lookup", v) }}/></div>
              {!shortcutLookup && <p className="text-[10px] text-muted-foreground">反查快捷键未启用或被占用，可重新设置</p>}
              <div className="space-y-2">
                <div className="flex items-center justify-between">
                  <div><span className="text-xs">唤起/隐藏窗口</span><p className="text-[9px] text-muted-foreground/40 leading-tight">快速从后台唤出主界面</p></div>
                  <ShortcutInput value={shortcutToggle} onChange={v => { void updateShortcut("toggle", v) }} />
                </div>
                <div className="flex items-center justify-between">
                  <div><span className="text-xs">截图</span><p className="text-[9px] text-muted-foreground/40 leading-tight">框选、标注、复制</p></div>
                  <span className="text-xs font-mono text-muted-foreground">Ctrl+Alt+左键单击</span>
                </div>
                <div className="flex items-center justify-between">
                  <span className="text-xs text-muted-foreground">键盘备用键</span>
                  <ShortcutInput value={shortcutScreenshot} onChange={v => { void updateShortcut("screenshot", v) }} />
                </div>
                {preferredScreenshot !== shortcutScreenshot && (
                  <p className="text-xs text-amber-600 dark:text-amber-400" role="status">
                    {shortcutScreenshot
                      ? `键盘备用键 ${preferredScreenshot} 已被占用，当前使用 ${shortcutScreenshot}`
                      : `键盘备用键 ${preferredScreenshot} 及候选键均不可用，请重新设置`}
                  </p>
                )}
                <div className="flex items-center justify-between">
                  <div><span className="text-xs">关闭屏幕</span><p className="text-[9px] text-muted-foreground/40 leading-tight">仅关闭显示器，不锁屏、不休眠；移动鼠标或按键即可唤醒</p></div>
                  <ShortcutInput value={shortcutDisplayOff} onChange={v => { void updateShortcut("display_off", v) }} />
                </div>
                <p className="text-[9px] text-muted-foreground/50 leading-tight">
                  {shortcutDisplayOff ? `当前生效：${shortcutDisplayOff}（留空即关闭该快捷键）` : "关闭屏幕快捷键已关闭"}
                </p>
                <div className="flex items-center justify-between">
                  <div><span className="text-xs">AI 处理</span><p className="text-[9px] text-muted-foreground/40 leading-tight">复制文字后按此键打开三种回复</p></div>
                  <ShortcutInput value={shortcutAiReply} onChange={v => { void updateShortcut("ai_reply", v) }} />
                </div>
                <p className="text-[9px] text-muted-foreground/50 leading-tight">
                  {shortcutAiReply ? `当前生效：${shortcutAiReply}（留空即关闭该快捷键）` : "AI 处理快捷键已关闭"}
                </p>
                <label className="flex items-center justify-between gap-2">
                  <div><span className="text-xs">显示剪贴板“AI 处理”回复选项</span><p className="text-[9px] text-muted-foreground/40 leading-tight">只影响历史列表中的回复选项，不影响快捷键和其他文字处理</p></div>
                  <input type="checkbox" checked={aiEntryOn} onChange={event => {
                    setAiEntryOn(event.target.checked)
                    localStorage.setItem("clipboard-ai-entry", event.target.checked ? "1" : "0")
                    window.dispatchEvent(new Event("clipboard-ai-entry-changed"))
                  }} />
                </label>
                {shortcutError && <p className="text-xs text-destructive" role="alert">{shortcutError}</p>}
              </div>
            </div>
            <div className="border-t border-border/50 pt-2 mt-1">
              <p className="text-xs text-muted-foreground mb-1">剪贴板</p>
              <div className="flex items-center justify-between">
                <span className="text-xs text-muted-foreground">最大保留条数</span>
                <select value={clipboardMaxItems} onChange={e => setClipboardMaxItems(parseInt(e.target.value))} className="bg-secondary/50 text-xs rounded px-1.5 py-0.5 border-0 outline-none">
                  <option value={50}>50条</option><option value={100}>100条</option><option value={200}>200条</option><option value={500}>500条</option>
                </select>
              </div>
              <div className="flex items-center justify-between mt-1">
                <span className="text-xs text-muted-foreground">保留天数</span>
                <select value={clipboardRetentionDays} onChange={e => setClipboardRetentionDays(parseInt(e.target.value))} className="bg-secondary/50 text-xs rounded px-1.5 py-0.5 border-0 outline-none">
                  <option value={7}>7天</option><option value={14}>14天</option><option value={30}>30天</option><option value={90}>90天</option>
                </select>
              </div>
            </div>
          </div>
        </DialogContent>
      </Dialog>
      <TaskReminder />
      <AISettingsPanel open={aiSettingsOpen} onClose={() => setAiSettingsOpen(false)} />
      <AboutDialog open={aboutOpen} onOpenChange={setAboutOpen} />
    </div>
  )
}
