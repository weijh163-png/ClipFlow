import { useEffect, useRef, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { Copy, Loader2, Sparkles } from "lucide-react"
import { toast } from "sonner"
import { Button } from "@/components/ui/button"
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog"

export type ClipboardAiAction = "table" | "extract" | "reply" | "redact" | "form"

export const clipboardAiLabels: Record<ClipboardAiAction, string> = {
  table: "整理成表格",
  extract: "提取金额和日期",
  reply: "生成简短回复",
  redact: "去除敏感信息",
  form: "AI 填表助手",
}

interface Result { output: string; model: string; locally_masked: boolean }

export function ClipboardAiDialog({ action, source, onClose }: { action: ClipboardAiAction | null; source: string; onClose: () => void }) {
  const [fields, setFields] = useState("单位名称\n联系人\n日期\n金额\n项目\n备注")
  const [result, setResult] = useState("")
  const [model, setModel] = useState("")
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const requestId = useRef(0)

  useEffect(() => { requestId.current++; setResult(""); setModel(""); setError(""); setBusy(false) }, [action, source])

  const run = async () => {
    if (!action || busy) return
    const currentRequest = ++requestId.current
    setBusy(true); setError(""); setResult(""); setModel("")
    try {
      const response = await invoke<Result>("clipboard_ai_transform", { action, text: source, fields: action === "form" ? fields : null })
      if (requestId.current === currentRequest) { setResult(response.output); setModel(response.model) }
    } catch (cause) { if (requestId.current === currentRequest) setError(String(cause)) }
    finally { if (requestId.current === currentRequest) setBusy(false) }
  }

  return <Dialog open={!!action} onOpenChange={open => { if (!open) onClose() }}>
    <DialogContent className="w-[min(520px,calc(100vw-24px))] max-h-[90vh] overflow-y-auto">
      <DialogHeader><DialogTitle className="flex items-center gap-2 text-sm"><Sparkles className="h-4 w-4 text-primary" />{action ? clipboardAiLabels[action] : "AI 效率工具"}</DialogTitle></DialogHeader>
      <div className="space-y-3 text-xs">
        <div><p className="mb-1 text-muted-foreground">当前材料</p><div className="max-h-24 overflow-y-auto whitespace-pre-wrap break-all rounded-lg bg-secondary/40 p-2">{source}</div></div>
        {action === "form" && <div><label htmlFor="clipboard-ai-fields" className="text-muted-foreground">需要填写的字段（每行一个，可修改）</label><textarea id="clipboard-ai-fields" className="mt-1 min-h-24 w-full rounded-lg border bg-background p-2 outline-none focus:ring-1 focus:ring-primary" value={fields} onChange={event => setFields(event.target.value)} /></div>}
        <p className="text-muted-foreground">点击后将当前材料发送给已配置的 AI 服务。结果仅生成草稿，不会自动创建待办或填写表单。{action === "redact" && " 常见号码和邮箱会先在本地遮盖，仍请检查材料中的其他敏感内容。"}</p>
        <div className="flex justify-end"><Button size="sm" disabled={busy || (action === "form" && !fields.trim())} onClick={() => void run()}>{busy ? <><Loader2 className="mr-1 h-3.5 w-3.5 animate-spin" />处理中</> : result ? "重新生成" : "开始处理"}</Button></div>
        {error && <p role="alert" className="rounded-lg bg-destructive/10 p-2 text-destructive">{error}</p>}
        {result && <div className="space-y-1.5"><div className="flex items-center justify-between"><label htmlFor="clipboard-ai-output" className="text-muted-foreground">结果（可编辑）{model && ` · ${model}`}</label><Button variant="ghost" size="sm" className="h-7" onClick={() => { void navigator.clipboard.writeText(result).then(() => toast.success("结果已复制")).catch(() => toast.error("复制失败")) }}><Copy className="mr-1 h-3 w-3" />复制结果</Button></div><textarea id="clipboard-ai-output" className="min-h-48 w-full resize-y rounded-lg border bg-background p-2 font-mono text-xs leading-relaxed outline-none focus:ring-1 focus:ring-primary" value={result} onChange={event => setResult(event.target.value)} /></div>}
      </div>
    </DialogContent>
  </Dialog>
}
