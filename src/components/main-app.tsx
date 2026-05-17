import { useState } from "react"
import { motion, AnimatePresence } from "framer-motion"
import { invoke } from "@tauri-apps/api/core"
import {
  ClipboardList, CheckSquare, Settings, Sparkles, X,
  Download, Upload, Palette, Check, ChevronDown, Pin, Wrench, FolderPlus, Power, Info,
  Layout, ChevronRight, Bell, Package,
} from "lucide-react"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { save, open } from "@tauri-apps/plugin-dialog"
import { writeTextFile, readTextFile, mkdir } from "@tauri-apps/plugin-fs"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Sheet, SheetContent, SheetHeader, SheetTitle, SheetTrigger } from "@/components/ui/sheet"
import { Switch } from "@/components/ui/switch"
import { ClipboardHistory } from "@/components/clipboard-history"
import TaskManager from "@/components/task-manager"
import { exportAllData, importAllData } from "@/lib/db"
import { useTheme, themes, type ThemeName } from "@/lib/theme-context"
import { useSettings } from "@/lib/settings-context"
import { AboutDialog } from "@/components/about-dialog"
import { APP_INFO } from "@/lib/app-info"
import { useSmartHide } from "@/hooks/use-smart-hide"
import { TaskReminder } from "@/components/task-reminder"
import { useEdgeAutoHide } from "@/hooks/use-edge-auto-hide"

type ActiveModule = "clipboard" | "todo"

export default function MainApp() {
  const [activeModule, setActiveModule] = useState<ActiveModule>("todo")
  const [settingsOpen, setSettingsOpen] = useState(false)
  const [skinOpen, setSkinOpen] = useState(false)
  const [aboutOpen, setAboutOpen] = useState(false)
  const [windowSettingsOpen, setWindowSettingsOpen] = useState(false)
  const [shutdownTime, setShutdownTime] = useState("")
  const [shutdownScheduled, setShutdownScheduled] = useState(false)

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
  const [toolsOpen, setToolsOpen] = useState(false)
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
  const { taxAutoReminder, setTaxAutoReminder, alwaysOnTop, setAlwaysOnTop, autoLaunch, setAutoLaunch, autoOpacity, setAutoOpacity, desktopSticker, setDesktopSticker, showCategoryCount, setShowCategoryCount, smartHide, setSmartHide, smartHideDelay, setSmartHideDelay } = useSettings()
  const { onMouseLeave, onMouseEnter } = useEdgeAutoHide({ autoOpacity })

  useSmartHide({ enabled: smartHide, delayMinutes: smartHideDelay,
    onIdle: () => getCurrentWindow().hide(),
    onActive: () => { getCurrentWindow().show(); getCurrentWindow().setFocus() },
  })

  const themeColors: Record<ThemeName, string> = {
    light: "bg-slate-100 ring-slate-400",
    metal: "bg-slate-200 ring-slate-400",
    fresh: "bg-sky-200 ring-sky-400",
    sunny: "bg-amber-200 ring-amber-400",
    sand: "bg-amber-100 ring-amber-400",
    forest: "bg-emerald-800 ring-emerald-500",
    transparent: "bg-white/10 ring-white/20",
  }

  const handleExport = async () => {
    const filePath = await save({
      defaultPath: `backup-${new Date().toISOString().slice(0, 10)}.json`,
      filters: [{ name: "JSON", extensions: ["json"] }],
    })
    if (!filePath) return
    const json = await exportAllData()
    await writeTextFile(filePath, json)
  }

  const handleImport = async () => {
    const filePath = await open({
      filters: [{ name: "JSON", extensions: ["json"] }],
    })
    if (!filePath) return
    const text = await readTextFile(filePath as string)
    await importAllData(text)
    window.location.reload()
  }

  return (
    <div className="h-screen flex flex-col bg-background transition-colors duration-300 overflow-hidden"
      onMouseLeave={onMouseLeave} onMouseEnter={onMouseEnter}>
      {/* 自定义标题栏 */}
      <div
        data-tauri-drag-region
        className="flex items-center justify-between h-9 px-3 select-none shrink-0"
      >
        <div className="flex items-center gap-2">
          <Sparkles className="h-3.5 w-3.5 text-primary" />
          <span className="text-xs font-medium text-foreground">效率工具</span>
        </div>
        <div className="flex items-center gap-0.5">
          {/* 窗口置顶 */}
          <button
            onClick={() => setAlwaysOnTop(!alwaysOnTop)}
            className={`h-7 w-7 rounded-full flex items-center justify-center transition-all duration-300 ${
              alwaysOnTop
                ? "bg-accent/15 text-accent"
                : "text-foreground/35 hover:text-foreground/60"
            }`}
            title={alwaysOnTop ? "取消置顶" : "窗口置顶"}>
            <Pin className={`h-3.5 w-3.5 transition-all duration-300 ${alwaysOnTop ? "opacity-100" : "opacity-35"}`} />
          </button>
          <Sheet open={settingsOpen} onOpenChange={setSettingsOpen}>
            <SheetTrigger asChild>
              <Button
                variant="ghost"
                size="icon"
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
              <div className="mt-6 space-y-2">
                <p className="text-xs text-muted-foreground">外观</p>
                <Button
                  variant="outline"
                  size="sm"
                  className="w-full justify-start gap-2"
                  onClick={() => setSkinOpen(!skinOpen)}
                >
                  <Palette className="h-4 w-4" />
                  换肤
                  <span className="flex-1 text-left text-xs text-muted-foreground">{themes[theme].name}</span>
                  <motion.span animate={{ rotate: skinOpen ? 180 : 0 }} transition={{ duration: 0.2 }}>
                    <ChevronDown className="h-3.5 w-3.5 text-muted-foreground" />
                  </motion.span>
                </Button>
                <AnimatePresence initial={false}>
                  {skinOpen && (
                    <motion.div
                      initial={{ height: 0, opacity: 0 }}
                      animate={{ height: "auto", opacity: 1 }}
                      exit={{ height: 0, opacity: 0 }}
                      transition={{ duration: 0.28, ease: [0.25, 0.1, 0.25, 1] }}
                      className="overflow-hidden"
                    >
                      <div className="space-y-1 pt-1">
                        {(Object.keys(themes) as ThemeName[]).map((t) => {
                          const active = theme === t
                          const color = themeColors[t]
                          return (
                            <motion.button
                              key={t}
                              whileTap={{ scale: 0.97 }}
                              onClick={() => setTheme(t)}
                              className={`w-full flex items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-sm transition-colors
                                ${active ? "bg-primary/10" : "hover:bg-secondary"}`}
                            >
                              <span className={`h-3.5 w-3.5 rounded-full border ${color.split(" ")[0]} ring-1 ${color.split(" ")[1] || "ring-transparent"}`} />
                              <span className="flex-1 text-foreground">{themes[t].name}</span>
                              {active && <Check className="h-3.5 w-3.5 text-primary" />}
                            </motion.button>
                          )
                        })}
                      </div>
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>
              {/* 锦囊 */}
              <div className="mt-4 space-y-2">
                <p className="text-xs text-muted-foreground">锦囊</p>
                <Button variant="outline" size="sm" className="w-full justify-start gap-2"
                  onClick={() => setToolsOpen(!toolsOpen)}>
                  <Wrench className="h-4 w-4" />锦囊
                  <span className="flex-1 text-left text-xs text-muted-foreground">2件妙计</span>
                  <motion.span animate={{ rotate: toolsOpen ? 180 : 0 }} transition={{ duration: 0.2 }}>
                    <ChevronDown className="h-3.5 w-3.5 text-muted-foreground" />
                  </motion.span>
                </Button>
                <AnimatePresence initial={false}>
                  {toolsOpen && (
                    <motion.div initial={{ height: 0, opacity: 0 }} animate={{ height: "auto", opacity: 1 }}
                      exit={{ height: 0, opacity: 0 }} transition={{ duration: 0.28, ease: [0.25, 0.1, 0.25, 1] }}
                      className="overflow-hidden">
                      <div className="space-y-1 pt-1">
                        {/* 定时关机 */}
                        <div className="rounded-lg px-2.5 py-2 hover:bg-secondary/50 transition-colors">
                          <div className="flex items-center gap-2 mb-2">
                            <Power className="h-4 w-4 text-orange-500" />
                            <span className="text-sm font-medium">定时关机</span>
                          </div>
                          <div className="flex items-center gap-2">
                            <input type="datetime-local" value={shutdownTime}
                              onFocus={e => { if (!shutdownTime) { const now = new Date(); setShutdownTime(now.getFullYear() + '-' + String(now.getMonth()+1).padStart(2,'0') + '-' + String(now.getDate()).padStart(2,'0') + 'T' + String(now.getHours()).padStart(2,'0') + ':' + String(now.getMinutes()).padStart(2,'0')) }}}
                              onChange={e => setShutdownTime(e.target.value)}
                              className="flex-1 bg-secondary/50 text-xs text-foreground rounded-md px-2 py-1.5 border border-border/50 outline-none focus:ring-1 focus:ring-primary/50 [color-scheme:dark]" />
                            {shutdownScheduled ? (
                              <Button variant="ghost" size="sm" className="h-7 text-xs text-destructive shrink-0"
                                onClick={handleCancelShutdown}>取消</Button>
                            ) : (
                              <Button variant="default" size="sm" className="h-7 text-xs shrink-0"
                                onClick={handleScheduleShutdown} disabled={!shutdownTime}>设定</Button>
                            )}
                          </div>
                          {shutdownScheduled && <p className="text-[10px] text-muted-foreground mt-1.5">已设定关机时间</p>}
                        </div>
                        {/* 批量创建文件夹 */}
                        <div className="rounded-lg px-2.5 py-2 hover:bg-secondary/50 transition-colors">
                          <div className="flex items-center gap-2 mb-2">
                            <FolderPlus className="h-4 w-4 text-blue-500" />
                            <span className="text-sm font-medium">批量创建文件夹</span>
                          </div>
                          <Button variant="outline" size="sm" className="w-full text-xs"
                            onClick={() => setBatchFolderOpen(true)}>打开工具</Button>
                        </div>
                      </div>
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>
              {/* 窗口设置入口 */}
              <Button variant="outline" size="sm" className="w-full justify-start gap-2 h-8" onClick={() => setWindowSettingsOpen(true)}>
                <Layout className="h-3.5 w-3.5" /><span className="flex-1 text-left text-xs">窗口</span><span className="text-[10px] text-muted-foreground">置顶、贴纸…</span><ChevronRight className="h-3 w-3 text-muted-foreground" />
              </Button>
              {/* 提醒 */}
              <div className="mt-4 space-y-1">
                <p className="text-xs text-muted-foreground px-1">提醒</p>
                <div className="flex items-center justify-between rounded-lg px-2.5 py-2 hover:bg-secondary/50 transition-colors">
                  <div className="flex-1 min-w-0">
                    <span className="text-sm">税务申报自动提醒</span>
                    <p className="text-[10px] text-muted-foreground mt-0.5 leading-tight">依据税总办最新通知，自动生成月度税务待办（离线可用）</p>
                  </div>
                  <Switch checked={taxAutoReminder} onCheckedChange={setTaxAutoReminder} className="ml-2 shrink-0" />
                </div>
                <div className="flex items-center justify-between rounded-lg px-2.5 py-2 hover:bg-secondary/50 transition-colors">
                  <div className="flex-1 min-w-0">
                    <span className="text-sm">开机自动启动</span>
                    <p className="text-[10px] text-muted-foreground mt-0.5 leading-tight">系统启动时自动打开小秘书</p>
                  </div>
                  <Switch checked={autoLaunch} onCheckedChange={setAutoLaunch} className="ml-2 shrink-0" />
                </div>
              </div>
              <div className="mt-4 space-y-2">
                <p className="text-xs text-muted-foreground">数据备份</p>
                <Button variant="outline" size="sm" className="w-full justify-start gap-2" onClick={handleExport}>
                  <Download className="h-4 w-4" />导出数据
                </Button>
                <Button variant="outline" size="sm" className="w-full justify-start gap-2" onClick={handleImport}>
                  <Upload className="h-4 w-4" />导入数据
                </Button>
                <p className="text-[10px] text-muted-foreground/50">换电脑时可用导出/导入迁移数据</p>
              </div>
              <div className="mt-4 pt-4 border-t border-border/50">
                <Button variant="ghost" size="sm" className="w-full justify-start gap-2 text-muted-foreground hover:text-foreground"
                  onClick={() => setAboutOpen(true)}>
                  <Info className="h-4 w-4" />关于 {APP_INFO.name}
                </Button>
              </div>
            </SheetContent>
          </Sheet>
          <Button
            variant="ghost"
            size="icon"
            onClick={() => getCurrentWindow().close()}
            className="h-7 w-7 rounded-lg hover:bg-destructive/10 hover:text-destructive [&:not(:hover)]:opacity-50 transition-opacity"
          >
            <X className="h-3.5 w-3.5" />
          </Button>
        </div>
      </div>

      {/* 模块切换标签 */}
      <div className="px-3 pb-2 shrink-0">
        <div className="inline-flex w-full rounded-xl bg-secondary/50 p-1 backdrop-blur-sm border border-border/50">
          <Button
            variant="ghost"
            size="sm"
            onClick={() => setActiveModule("clipboard")}
            className={`flex-1 gap-1.5 rounded-lg text-xs transition-all
              ${activeModule === "clipboard"
                ? "bg-background text-foreground shadow-sm"
                : "text-muted-foreground hover:text-foreground"
              }`}
          >
            <ClipboardList className="h-3.5 w-3.5" />
            剪切板
          </Button>
          <Button
            variant="ghost"
            size="sm"
            onClick={() => setActiveModule("todo")}
            className={`flex-1 gap-1.5 rounded-lg text-xs transition-all
              ${activeModule === "todo"
                ? "bg-background text-foreground shadow-sm"
                : "text-muted-foreground hover:text-foreground"
              }`}
          >
            <CheckSquare className="h-3.5 w-3.5" />
            待办
          </Button>
        </div>
      </div>

      {/* 主内容区 */}
      <div className="flex-1 overflow-hidden px-3 pb-3">
        <AnimatePresence mode="wait">
          {activeModule === "clipboard" ? (
            <motion.div
              key="clipboard"
              initial={{ opacity: 0, x: -20 }}
              animate={{ opacity: 1, x: 0 }}
              exit={{ opacity: 0, x: 20 }}
              transition={{ duration: 0.15 }}
              className="h-full rounded-xl border border-border/50 bg-card/50 p-3 backdrop-blur-sm shadow-sm overflow-hidden"
            >
              <ClipboardHistory />
            </motion.div>
          ) : (
            <motion.div
              key="todo"
              initial={{ opacity: 0, x: 20 }}
              animate={{ opacity: 1, x: 0 }}
              exit={{ opacity: 0, x: -20 }}
              transition={{ duration: 0.15 }}
              className="h-full overflow-auto"
            >
              <TaskManager />
            </motion.div>
          )}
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
              <p className="text-[10px] text-muted-foreground">将创建：{folderPrefix || "项目"}1、{folderPrefix || "项目"}2...</p>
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
        <DialogContent className="max-w-xs"><DialogHeader><DialogTitle className="text-base">窗口设置</DialogTitle></DialogHeader>
          <div className="space-y-3 py-3">
            {[{ k:"窗口置顶", d:"始终显示在最上层", v:alwaysOnTop, fn:(v:boolean)=>{if(v&&desktopSticker)setDesktopSticker(false);setAlwaysOnTop(v)} },
              { k:"桌面贴纸", d:"贴在桌面上，避免误触", v:desktopSticker, fn:(v:boolean)=>{if(v&&alwaysOnTop)setAlwaysOnTop(false);setDesktopSticker(v)} },
              { k:"透明度自适应", d:"鼠标离开时降低透明度", v:autoOpacity, fn:setAutoOpacity },
              { k:"显示分类数量", d:"在分类标签旁显示数量", v:showCategoryCount, fn:setShowCategoryCount },
              { k:"智能隐藏", d:"无操作后自动隐藏", v:smartHide, fn:setSmartHide },
            ].map(item => (
              <div key={item.k} className="flex items-center justify-between">
                <div><p className="text-xs font-medium">{item.k}</p><p className="text-[10px] text-muted-foreground">{item.d}</p></div>
                <Switch checked={item.v} onCheckedChange={item.fn} className="scale-75" />
              </div>
            ))}
            {smartHide && (
              <div className="flex items-center justify-between pl-4">
                <span className="text-[10px] text-muted-foreground">无操作后隐藏</span>
                <select value={smartHideDelay} onChange={e => setSmartHideDelay(parseInt(e.target.value))} className="bg-secondary/50 text-[10px] rounded px-1.5 py-0.5 border-0 outline-none">
                  <option value={5}>5分钟</option><option value={10}>10分钟</option><option value={15}>15分钟</option><option value={30}>30分钟</option>
                </select>
              </div>
            )}
          </div>
        </DialogContent>
      </Dialog>
      <TaskReminder />
      <AboutDialog open={aboutOpen} onOpenChange={setAboutOpen} />
    </div>
  )
}
