import { useState, useEffect, useCallback } from "react"
import { motion, AnimatePresence } from "framer-motion"
import { Copy, FileText, Image as ImageIcon, Trash2, Pin, Clock, Search, MoreHorizontal, X, FileIcon, Sparkles, ExternalLink } from "lucide-react"
import { listen } from "@tauri-apps/api/event"
import { loadClipboard, saveClipboardItem, deleteClipboardItem, deleteClipboardItemByContent, checkTaskExists } from "@/lib/db"
import { saveTask } from "@/lib/db"
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Badge } from "@/components/ui/badge"
import { Checkbox } from "@/components/ui/checkbox"
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu"
import { ScrollArea } from "@/components/ui/scroll-area"
import { useSettings } from "@/lib/settings-context"

// ─── 类型 ──────────────────────────────────────────

interface SmartFormData {
  taskType: string; deadline: number | null
  relatedUrls: Array<{ title: string; url: string }>
  description: string; requirements: string[]
  completed: boolean; createdAt: number; rawText: string
}

interface ClipboardItem {
  id: string; content: string; type: "text" | "image" | "file" | "form"
  timestamp: Date; pinned: boolean
  filePath?: string; fileName?: string; fileSize?: number
  smartForm?: SmartFormData
}

interface ClipboardEventPayload { type: "text" | "image"; content: string }

type FilterType = "all" | "text" | "image" | "file" | "form"

// ─── 智能表单引擎 ────────────────────────────────

const TRIGGER_KEYWORDS = [
  "截止时间", "截止日期", "下午", "上午", "周", "点",
  "填写", "核对", "反馈", "上报", "提交", "打包发我", "更新", "添加", "补充",
  "腾讯文档", "金山文档", "共享表格", "在线表格",
  "@全体成员", "@所有人",
  "审计", "税金计提", "资金预计使用", "纳税调整", "平账", "社保", "借款明细", "汇算清缴",
  // 财务/办公场景扩展
  "表格", "附件", "请查收", "请确认", "请回复", "请处理", "请完成",
  "数据", "统计", "汇总", "台账", "明细", "清单",
  "发票", "凭证", "报销", "预算", "支出", "收入",
  "纳税", "申报", "缴款", "退税", "备案",
  "excel", "sheet", "doc", "pdf",
  "请各位", "各位同事", "大家好", "通知",
]

function shouldTriggerSmartForm(text: string): boolean {
  if (TRIGGER_KEYWORDS.some(k => text.toLowerCase().includes(k.toLowerCase()))) return true
  // URL + 一段文字 → 大概率是任务
  const urls = text.match(/https?:\/\/[^\s]+/g)
  const cleaned = text.replace(/https?:\/\/[^\s]+/g, '').trim()
  if (urls && urls.length > 0 && cleaned.length > 20) return true
  return false
}

function parseDeadline(text: string): number | null {
  const now = new Date()
  const cnNum: Record<string, number> = { "零":0,"一":1,"二":2,"两":2,"三":3,"四":4,"五":5,"六":6,"七":7,"八":8,"九":9,"十":10,"十一":11,"十二":12,"十三":13,"十四":14,"十五":15,"十六":16,"十七":17,"十八":18,"十九":19,"二十":20,"二十一":21,"二十二":22,"二十三":23,"二十四":24 }
  function toNum(s: string) { return cnNum[s] ?? parseInt(s) }
  let m: RegExpMatchArray | null
  m = text.match(/(\d{1,2})[月.](\d{1,2})[日号]?\s*(下午|上午)?\s*(\d{1,2})[点:时](\d{1,2})?分?/)
  if (m) { let hr = parseInt(m[4]); if (m[3]==="下午"&&hr<12) hr+=12; return new Date(now.getFullYear(),parseInt(m[1])-1,parseInt(m[2]),hr,parseInt(m[5]||"0")).getTime() }
  m = text.match(/今天(下午|上午)?(\d{1,2}|[一二三四五六七八九十]+)点/)
  if (m) { let hr = toNum(m[2]); if (m[1]==="下午"&&hr<12) hr+=12; return new Date(now.getFullYear(),now.getMonth(),now.getDate(),hr,0).getTime() }
  m = text.match(/明天(下午|上午)?(\d{1,2}|[一二三四五六七八九十]+)点/)
  if (m) { let hr = toNum(m[2]); if (m[1]==="下午"&&hr<12) hr+=12; const d=new Date(now); d.setDate(d.getDate()+1); return new Date(d.getFullYear(),d.getMonth(),d.getDate(),hr,0).getTime() }
  m = text.match(/周([一二三四五六日天])(上午|下午)?(\d{1,2}|[一二三四五六七八九十]+)?点?/)
  if (m) { const dm: Record<string,number>={"一":1,"二":2,"三":3,"四":4,"五":5,"六":6,"日":0,"天":0}; let days=dm[m[1]]-now.getDay(); if(days<=0) days+=7; const hr=m[3]?toNum(m[3]):10; const d=new Date(now); d.setDate(d.getDate()+days); return new Date(d.getFullYear(),d.getMonth(),d.getDate(),m[2]==="下午"&&hr<12?hr+12:hr,0).getTime() }
  if (text.includes("下班前")) return new Date(now.getFullYear(),now.getMonth(),now.getDate(),18,0).getTime()
  return null
}

function extractUrls(text: string): Array<{ title: string; url: string }> {
  return (text.match(/https?:\/\/[^\s<>"{}|\\^`\[\]]+/g) || []).map(url => {
    let title = "在线文档"
    if (url.includes("docs.qq.com")) title = "腾讯文档"
    else if (url.includes("kdocs.cn")||url.includes("wps.cn")) title = "金山文档"
    else if (url.includes("shimo.im")) title = "石墨文档"
    else if (url.includes("feishu.cn")) title = "飞书文档"
    return { title, url }
  })
}

function detectTaskType(text: string): string {
  const p: Array<[RegExp, string]> = [
    [/审计初稿|审计/, "核对审计初稿"], [/资金预计使用|资金使用/, "填写资金预计使用"],
    [/补充资料|补充材料/, "补充资料"], [/税金计提|计提/, "税金计提"],
    [/纳税调整/, "纳税调整"], [/社保/, "社保相关"], [/借款明细/, "借款明细"],
    [/汇算清缴/, "汇算清缴"], [/平账/, "平账"], [/填写|核对|反馈|上报|提交/, "填报任务"],
  ]
  for (const [re, type] of p) { if (re.test(text)) return type }
  return "其他任务"
}

function extractRequirements(text: string): string[] {
  const kw = ["填写","核对","反馈","上报","提交","打包","更新","添加","补充"]
  return text.split(/[。\n]/).filter(s => kw.some(k => s.includes(k))).slice(0, 5)
}

function processSmartForm(text: string): SmartFormData {
  return { taskType: detectTaskType(text), deadline: parseDeadline(text), relatedUrls: extractUrls(text), description: text, requirements: extractRequirements(text), completed: false, createdAt: Date.now(), rawText: text }
}

function detectFilePath(content: string): { filePath: string; fileName: string } | null {
  const m = content.trim().match(/^([A-Za-z]:\\[^\n\r*?"<>|]+\.\w+)$/)
  if (m) { const p = m[1]; return { filePath: p, fileName: p.split(/[/\\]/).pop() || "未知文件" } }
  return null
}

function formatFileSize(bytes: number): string {
  if (bytes===0) return "0 B"; const k=1024; const i=Math.floor(Math.log(bytes)/Math.log(k)); return `${(bytes/Math.pow(k,i)).toFixed(1)} ${["B","KB","MB","GB"][i]}`
}

const filterLabels: Record<FilterType, string> = { all: "全部", text: "文本", image: "图片", file: "文件", form: "智能表单" }

async function copyImageToClipboard(dataUrl: string) {
  const r = await fetch(dataUrl); const blob = await r.blob()
  await navigator.clipboard.write([new ClipboardItem({ [blob.type]: blob })])
}

function formatTimeAgo(date: Date): string {
  const diff = Date.now() - date.getTime(); const m = Math.floor(diff/60000); const h = Math.floor(diff/3600000)
  if (m < 1) return "刚刚"; if (m < 60) return `${m} 分钟前`; if (h < 24) return `${h} 小时前`
  return date.toLocaleDateString("zh-CN")
}

// ─── 智能表单弹窗 ─────────────────────────────────

function SmartFormDialog({ open, onClose, smartForm, onConfirm }: { open: boolean; onClose: () => void; smartForm: SmartFormData; onConfirm: (d: SmartFormData) => void }) {
  const [deadline, setDeadline] = useState<number | null>(smartForm.deadline)
  const [checkedUrls, setCheckedUrls] = useState<Set<string>>(new Set(smartForm.relatedUrls.map(u=>u.url)))
  const quickTimes: [string, () => number][] = [
    ["1小时后", () => Date.now()+3600000], ["4小时后", () => Date.now()+14400000],
    ["明天上午", () => { const d=new Date(); d.setDate(d.getDate()+1); d.setHours(9,0,0,0); return d.getTime() }],
    ["本周五", () => { const d=new Date(); d.setDate(d.getDate()+((5-d.getDay()+7)%7||7)); d.setHours(18,0,0,0); return d.getTime() }],
    ["不设置", () => 0],
  ]
  return (
    <Dialog open={open} onOpenChange={onClose}>
      <DialogContent className="max-w-sm"><DialogHeader><DialogTitle className="flex items-center gap-2"><Sparkles className="h-4 w-4 text-primary" />智能填报提醒</DialogTitle></DialogHeader>
        <div className="space-y-3">
          <div><label className="text-xs font-medium text-foreground">任务类型</label><Input value={smartForm.taskType} readOnly className="mt-1 h-8 text-sm" /></div>
          <div><label className="text-xs font-medium text-foreground">截止时间</label>
            <div className="flex flex-wrap gap-1.5 mt-1">{quickTimes.map(([l,fn])=>(<Button key={l} variant="outline" size="sm" className="h-7 text-xs px-2" onClick={()=>setDeadline(fn()||null)}>{l}</Button>))}</div>
            {deadline ? <p className="text-xs text-muted-foreground mt-1">{new Date(deadline).toLocaleString("zh-CN")}</p> : null}
          </div>
          {smartForm.relatedUrls.length>0 && <div><label className="text-xs font-medium text-foreground">关联表格</label>
            <div className="space-y-1.5 mt-1">{smartForm.relatedUrls.map((u,i)=>(<div key={i} className="flex items-center gap-2"><Checkbox checked={checkedUrls.has(u.url)} onCheckedChange={c=>{const n=new Set(checkedUrls); c?n.add(u.url):n.delete(u.url); setCheckedUrls(n)}} /><span className="text-xs flex-1 truncate">{u.title}</span><ExternalLink className="h-3.5 w-3.5 text-muted-foreground cursor-pointer hover:text-primary shrink-0" onClick={()=>{import('@tauri-apps/plugin-shell').then(m=>m.open(u.url))}} /></div>))}</div></div>}
          {smartForm.requirements.length>0 && <div><label className="text-xs font-medium text-foreground">填报要求</label><div className="text-xs text-muted-foreground mt-1 space-y-0.5">{smartForm.requirements.map((r,i)=><p key={i}>· {r}</p>)}</div></div>}
          <div><label className="text-xs font-medium text-foreground">原始消息</label><div className="text-xs text-muted-foreground mt-1 bg-secondary/30 rounded-lg p-2 max-h-24 overflow-y-auto whitespace-pre-wrap break-all">{smartForm.rawText}</div></div>
          <div className="flex gap-2 justify-end pt-1"><Button variant="outline" size="sm" onClick={onClose}>取消</Button><Button size="sm" onClick={()=>onConfirm({...smartForm,deadline,relatedUrls:smartForm.relatedUrls.filter(u=>checkedUrls.has(u.url))})}>创建提醒</Button></div>
        </div>
      </DialogContent>
    </Dialog>
  )
}

// ─── 主组件 ───────────────────────────────────────

export function ClipboardHistory() {
  const [items, setItems] = useState<ClipboardItem[]>([])
  const [searchQuery, setSearchQuery] = useState("")
  const [filter, setFilter] = useState<FilterType>("all")
  const [dbLoaded, setDbLoaded] = useState(false)
  const [previewImage, setPreviewImage] = useState<string | null>(null)
  const [formDialog, setFormDialog] = useState<{ open: boolean; smartForm: SmartFormData; itemId: string }>({ open: false, smartForm: null as unknown as SmartFormData, itemId: "" })
  const { showCategoryCount } = useSettings()

  useEffect(() => { loadClipboard().then(rows => { if (rows.length > 0) setItems(rows.map(r=>({ id: r.id, content: r.content, type: (r.type==="text"||r.type==="image"||r.type==="file"||r.type==="form")?r.type:"text", timestamp: new Date(r.timestamp), pinned: r.pinned, filePath: r.filePath, fileName: r.fileName, fileSize: r.fileSize, smartForm: r.smartForm?JSON.parse(r.smartForm):undefined }))); setDbLoaded(true) }).catch(e => { console.error("Clipboard load failed:", e); setDbLoaded(true) }) }, [])

  const persist = useCallback((item: ClipboardItem) => { saveClipboardItem({ id: item.id, content: item.content, type: item.type, timestamp: item.timestamp.getTime(), pinned: item.pinned, filePath: item.filePath, fileName: item.fileName, fileSize: item.fileSize, smartForm: item.smartForm?JSON.stringify(item.smartForm):undefined }).catch(()=>{}) }, [])

  const addItem = useCallback((content: string, eventType: "text" | "image") => {
    if (!content.trim()) return
    // 剪贴板去重：删除历史相同内容
    deleteClipboardItemByContent(content).catch(() => {})
    const id = Date.now().toString() + Math.random().toString(36).slice(2, 7)
    if (eventType === "image") {
      const item: ClipboardItem = { id, content, type: "image", timestamp: new Date(), pinned: false }
      setItems(prev => [item, ...prev.filter(i => i.content !== content)].slice(0, 100)); persist(item); return
    }
    const file = detectFilePath(content)
    if (file) {
      const item: ClipboardItem = { id, content, type: "file", timestamp: new Date(), pinned: false, fileName: file.fileName, filePath: file.filePath }
      setItems(prev => [item, ...prev.filter(i => i.content !== content)].slice(0, 100)); persist(item); return
    }
    if (shouldTriggerSmartForm(content)) {
      const sf = processSmartForm(content)
      const item: ClipboardItem = { id, content, type: "form", timestamp: new Date(), pinned: false, smartForm: sf }
      setItems(prev => [item, ...prev.filter(i => i.content !== content)].slice(0, 100)); persist(item)
      const now = Date.now()
      const deadlineTime = sf.deadline
      // 有明确截止日且在未来 → 静默自动创建
      if (deadlineTime && deadlineTime > now) {
        checkTaskExists(sf.taskType, sf.relatedUrls.length > 0 ? sf.relatedUrls : undefined).then(exists => {
          if (!exists) {
            saveTask({ id: Date.now().toString(), title: sf.taskType, description: sf.requirements.join("；") || sf.description, deadline: new Date(deadlineTime), completed: false, category: "table-task", links: sf.relatedUrls, createdAt: new Date(), isImportant: false, isUrgent: false }).then(() => console.log("任务已自动创建:", sf.taskType)).catch(err => console.error("创建任务失败:", err))
          }
        })
      } else {
        // 无明确截止日 → 自动用明天17:00静默创建，不弹横幅
        const defaultDl = new Date(); defaultDl.setDate(defaultDl.getDate() + 1); defaultDl.setHours(17, 0, 0, 0)
        checkTaskExists(sf.taskType, sf.relatedUrls.length > 0 ? sf.relatedUrls : undefined).then(exists => {
          if (!exists) {
            saveTask({ id: Date.now().toString(), title: sf.taskType, description: sf.requirements.join("；") || sf.description, deadline: defaultDl, completed: false, category: "table-task", links: sf.relatedUrls, createdAt: new Date(), isImportant: false, isUrgent: false }).then(() => console.log("任务已自动创建(默认):", sf.taskType)).catch(err => console.error("创建任务失败:", err))
          }
        })
      }
      return
    }
    const item: ClipboardItem = { id, content, type: "text", timestamp: new Date(), pinned: false }
    setItems(prev => [item, ...prev.filter(i => i.content !== content)].slice(0, 100)); persist(item)
  }, [persist])

  useEffect(() => { const unlisten = listen<ClipboardEventPayload>("clipboard-change", e => addItem(e.payload.content, e.payload.type)); return () => { unlisten.then(f => f()) } }, [addItem])

  const handleDelete = (id: string) => { setItems(prev => prev.filter(i => i.id !== id)); deleteClipboardItem(id).catch(() => {}) }
  const handleTogglePin = (id: string) => { setItems(prev => prev.map(i => { if (i.id !== id) return i; const u = { ...i, pinned: !i.pinned }; persist(u); return u })) }
  const handleCopy = async (item: ClipboardItem) => { if (item.type === "image") await copyImageToClipboard(item.content); else await navigator.clipboard.writeText(item.content) }

  const handleSmartFormConfirm = async (data: SmartFormData) => {
    setItems(prev => prev.map(i => { if (i.id !== formDialog.itemId) return i; const u = { ...i, smartForm: data }; persist(u); return u }))
    setFormDialog({ open: false, smartForm: null as unknown as SmartFormData, itemId: "" })
    const dl = data.deadline ? new Date(data.deadline) : (() => { const t = new Date(); t.setDate(t.getDate() + 1); t.setHours(17, 0, 0, 0); return t })()
    saveTask({ id: Date.now().toString(), title: data.taskType, description: data.requirements.join("；") || data.description, deadline: dl, completed: false, category: "table-task", links: data.relatedUrls, createdAt: new Date() }).catch(() => {})
  }

  const filteredItems = items.filter(item => {
    if (searchQuery && !item.content.toLowerCase().includes(searchQuery.toLowerCase())) return false
    if (filter === "all") return true; if (filter === "form") return !!item.smartForm; return item.type === filter
  }).sort((a, b) => { if (a.pinned !== b.pinned) return a.pinned ? -1 : 1; return b.timestamp.getTime() - a.timestamp.getTime() })

  const counts = { all: items.length, text: items.filter(i=>i.type==="text"&&!i.smartForm).length, image: items.filter(i=>i.type==="image").length, file: items.filter(i=>i.type==="file").length, form: items.filter(i=>!!i.smartForm).length }

  return (
    <div className="flex h-full flex-col">
      <div className="mb-2 relative"><Search className="absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground" /><Input placeholder="搜索剪切板..." value={searchQuery} onChange={e => setSearchQuery(e.target.value)} className="pl-9 bg-secondary/50 border-0 focus-visible:ring-1" /></div>
      {false && (
        <div className="mb-2 bg-orange-500 text-white px-3 py-2 rounded-lg flex items-center gap-2 animate-in slide-in-from-top-1">
          <Sparkles className="h-3.5 w-3.5" />
          <span className="text-xs flex-1">检测到任务：<strong>{taskPrompt.smartForm.taskType}</strong></span>
          <Button size="sm" variant="secondary" className="h-6 text-[10px]" onClick={async () => {
            const sf = taskPrompt.smartForm!; const exists = await checkTaskExists(sf.taskType, sf.relatedUrls.length > 0 ? sf.relatedUrls : undefined)
            if (!exists) { const t = new Date(); t.setDate(t.getDate() + 1); t.setHours(17, 0, 0, 0); saveTask({ id: Date.now().toString(), title: sf.taskType, description: sf.requirements.join("；") || sf.description, deadline: t, completed: false, category: "table-task", links: sf.relatedUrls, createdAt: new Date() }).catch(() => {}) }
            else { console.log("任务已存在，跳过创建:", sf.taskType) }
            setTaskPrompt({ show: false, smartForm: null as unknown as SmartFormData, itemId: "" })
          }}>创建任务</Button>
          <Button size="sm" variant="ghost" className="h-6 text-[10px] text-white hover:bg-white/20" onClick={() => setTaskPrompt({ show: false, smartForm: null as unknown as SmartFormData, itemId: "" })}>忽略</Button>
        </div>
      )}
      <div className="flex gap-1.5 mb-2 flex-wrap">{(Object.keys(filterLabels) as FilterType[]).map(ft => (<Button key={ft} variant={filter===ft?"default":"ghost"} size="sm" onClick={()=>setFilter(ft)} className="h-7 text-xs px-2.5">{filterLabels[ft]}{showCategoryCount&&<Badge variant="secondary" className="h-4 text-[10px] px-1 ml-1">{counts[ft]}</Badge>}</Button>))}</div>
      <ScrollArea className="flex-1 -mx-1 px-1">
        <AnimatePresence mode="popLayout">
          {filteredItems.map(item => (
            <motion.div key={item.id} initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, scale: 0.95 }} transition={{ duration: 0.15 }} className="group mb-2">
              <div onClick={() => handleCopy(item)} className={`relative rounded-xl p-2.5 transition-all cursor-pointer ${item.pinned ? "bg-primary/5 border border-primary/20" : "bg-card hover:bg-secondary/50 border border-transparent hover:border-border"}`}>
                {item.pinned && <div className="absolute -top-1 -right-1"><div className="h-2 w-2 rounded-full bg-primary" /></div>}
                <div className="mb-1.5 flex items-center justify-between">
                  <div className="flex items-center gap-1.5">
                    <div className="flex h-5 w-5 items-center justify-center rounded-md bg-secondary text-muted-foreground">{item.type==="image"?<ImageIcon className="h-3.5 w-3.5"/>:item.type==="file"?<FileIcon className="h-3.5 w-3.5"/>:<FileText className="h-3.5 w-3.5"/>}</div>
                    {item.smartForm && <Badge className="h-4 text-[10px] gap-0.5 cursor-pointer hover:bg-primary/20" onClick={e=>{e.stopPropagation();setFormDialog({open:true,smartForm:item.smartForm!,itemId:item.id})}}><Sparkles className="h-2.5 w-2.5"/>{item.smartForm.taskType}</Badge>}
                  </div>
                  <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 transition-opacity">
                    <Button variant="ghost" size="icon" className="h-6 w-6" onClick={e=>{e.stopPropagation();handleTogglePin(item.id)}}><Pin className={`h-3 w-3 ${item.pinned?"fill-primary text-primary":""}`}/></Button>
                    <Button variant="ghost" size="icon" className="h-6 w-6" onClick={e=>{e.stopPropagation();handleCopy(item)}}><Copy className="h-3 w-3"/></Button>
                    <DropdownMenu><DropdownMenuTrigger asChild onClick={e=>e.stopPropagation()}><Button variant="ghost" size="icon" className="h-6 w-6"><MoreHorizontal className="h-3 w-3"/></Button></DropdownMenuTrigger><DropdownMenuContent align="end"><DropdownMenuItem onClick={()=>handleDelete(item.id)}><Trash2 className="mr-2 h-3.5 w-3.5 text-destructive"/>删除</DropdownMenuItem></DropdownMenuContent></DropdownMenu>
                  </div>
                </div>
                {item.type==="image" ? <div className="rounded-lg overflow-hidden border border-border/50 cursor-pointer hover:opacity-80" onClick={e=>{e.stopPropagation();setPreviewImage(item.content)}} onContextMenu={e=>e.preventDefault()}><img src={item.content} alt="" className="w-full h-28 object-cover" loading="lazy" onContextMenu={e=>e.preventDefault()}/></div>
                : item.type==="file" ? <div className="flex items-center gap-2.5 text-sm"><FileIcon className="h-5 w-5 text-muted-foreground shrink-0"/><div className="min-w-0"><p className="truncate text-foreground/80">{item.fileName}</p>{item.fileSize?<p className="text-[10px] text-muted-foreground">{formatFileSize(item.fileSize)}</p>:null}</div></div>
                : <p className="text-sm leading-relaxed line-clamp-2 text-foreground/80">{item.content.slice(0,150)}</p>}
                <div className="mt-1.5 flex items-center gap-1 text-[10px] text-muted-foreground"><Clock className="h-3 w-3"/> {formatTimeAgo(item.timestamp)}</div>
              </div>
            </motion.div>
          ))}
        </AnimatePresence>
        {filteredItems.length===0 && <div className="flex flex-col items-center justify-center py-12 text-muted-foreground"><Copy className="mb-3 h-10 w-10 opacity-30"/><p className="text-sm">暂无剪切板记录</p></div>}
      </ScrollArea>
      {previewImage && <div className="fixed inset-0 z-[9999] bg-black/90 flex items-center justify-center" onClick={()=>setPreviewImage(null)} onContextMenu={e=>e.preventDefault()}><Button variant="ghost" size="icon" className="absolute top-4 right-4 z-10 bg-white/10 hover:bg-white/20 text-white rounded-full h-10 w-10" onClick={()=>setPreviewImage(null)}><X className="h-5 w-5"/></Button><img src={previewImage} alt="" className="max-w-[95vw] max-h-[95vh] object-contain select-none" onContextMenu={e=>e.preventDefault()} onClick={e=>e.stopPropagation()}/></div>}
      <Dialog open={!!previewImage} onOpenChange={()=>setPreviewImage(null)}><DialogContent className="max-w-4xl max-h-[90vh] p-0 overflow-hidden bg-black/80"><Button variant="ghost" size="icon" className="absolute top-2 right-2 z-10 bg-black/50 hover:bg-black/70 text-white" onClick={()=>setPreviewImage(null)}><X className="h-4 w-4"/></Button>{previewImage&&<img src={previewImage} alt="" className="w-full h-auto max-h-[85vh] object-contain"/>}</DialogContent></Dialog>
      {formDialog.open && formDialog.smartForm && <SmartFormDialog open={formDialog.open} onClose={()=>setFormDialog({open:false,smartForm:null as unknown as SmartFormData,itemId:""})} smartForm={formDialog.smartForm} onConfirm={handleSmartFormConfirm}/>}
    </div>
  )
}
