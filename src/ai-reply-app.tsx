import { useCallback, useEffect, useRef, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { emit, listen } from "@tauri-apps/api/event"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { Check, Copy, Loader2, RefreshCw, X } from "lucide-react"

interface Payload { text: string; source: string; noteId?: string | null; action?: string | null }
interface ReplyVersion { kind: string; label: string; text: string }
interface ReplyResult { target: string; scene: string; versions: ReplyVersion[]; risks: string[]; how_to_say: string; model: string }
interface NoteResult { output: string; model: string }

const TARGETS = ["领导", "同事", "客户", "供应商", "合作伙伴", "朋友", "陌生人", "未知"]
const NOTE_LABELS: Record<string, string> = { note_key_points: "要点总结", note_actions: "行动建议" }
function withTimeout<T>(request: Promise<T>, ms = 210_000): Promise<T> {
  let timer = 0
  return Promise.race([request, new Promise<never>((_, reject) => { timer = window.setTimeout(() => reject(new Error("AI 请求超时，请稍后重试或切换模型")), ms) })]).finally(() => window.clearTimeout(timer))
}

export default function AiReplyApp() {
  const [payload, setPayload] = useState<Payload | null>(null)
  const [text, setText] = useState("")
  const [target, setTarget] = useState("")
  const [result, setResult] = useState<ReplyResult | null>(null)
  const [noteResult, setNoteResult] = useState<NoteResult | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [copied, setCopied] = useState("")
  const [showHow, setShowHow] = useState(false)
  const [consent, setConsent] = useState(() => { try { return localStorage.getItem("ai-reply-consent") === "1" } catch { return false } })
  const [sourceOpen, setSourceOpen] = useState(false)
  const [loadFailed, setLoadFailed] = useState(false)
  const requestId = useRef(0)
  const activeRequest = useRef(0)





  const noteMode = payload?.source === "note"
  const noteAction = payload?.action ?? "note_key_points"

  const generate = useCallback(async (hint?: string, override?: string, overrideTarget?: string) => {
    const source = (override ?? text).trim()
    if (!source) { setError("当前没有可处理的文字"); return }
    const id = ++requestId.current
    activeRequest.current = id
    setBusy(true); setError("")
    try {
      if (noteMode) {
        const value = await withTimeout(invoke<{ output: string; model: string }>("note_ai_transform", { action: noteAction, text: source }))
        if (!value || typeof value.output !== "string" || !value.output.trim()) throw new Error("AI 未返回可用的便签结果")
        if (id === requestId.current) setNoteResult({ output: value.output, model: value.model })
      } else {
        const value = await withTimeout(invoke<ReplyResult>("ai_reply", { text: source, target: (overrideTarget ?? target) || null, hint: hint ?? null, requestId: id }))
        if (!value || !Array.isArray(value.versions) || value.versions.length !== 3 || value.versions.some(v => typeof v?.text !== "string" || !v.text.trim())) throw new Error("AI 回复格式不完整，请重试或切换模型")
        if (id === requestId.current) {
          setResult({ ...value, risks: Array.isArray(value.risks) ? value.risks : [], how_to_say: value.how_to_say || "", target: value.target || "未知", versions: value.versions.map((v, index) => ({ kind: ["natural", "eq", "pro"][index], label: ["自然版", "高情商版", "专业版"][index], text: v.text })) })
          setTarget(value.target || "未知")
        }
      }
    } catch (exception) {
      if (id === requestId.current) setError(String(exception).replace(/^Error:\s*/, ""))
    } finally {
      if (id === requestId.current) { setBusy(false); activeRequest.current = 0 }
    }
  }, [text, target, noteMode, noteAction])

  const load = useCallback(async () => {
    // 偶发竞态：窗口可能在 payload 写入前完成加载，重试几次再判定失败
    let lastError = ""
    for (let attempt = 0; attempt < 5; attempt += 1) {
      let value: Payload | null = null
      try { value = await withTimeout(invoke<Payload | null>("ai_reply_payload"), 5_000) } catch (cause) { lastError = String(cause) }
      if (value && typeof value.text === "string") {
        setPayload(value)
        setText(value.text)
        setResult(null); setNoteResult(null); setError(""); setTarget("")
        setLoadFailed(false)
        return
      }
      if (value) lastError = "回复窗口收到的数据格式不正确"
      await new Promise(resolve => window.setTimeout(resolve, 250))
    }
    setLoadFailed(true)
    setError(lastError || "回复窗口尚未收到剪贴板文字")
    try {
      const { writeTextFile } = await import("@tauri-apps/plugin-fs")
      const { appDataDir } = await import("@tauri-apps/api/path")
      await writeTextFile(`${await appDataDir()}ai-reply-error.log`, `[${new Date().toISOString()}] ai_reply_payload 连续 5 次返回空；最后一次错误：${lastError || "（返回 null，无错误）"}\n`, { append: true })
    } catch { /* 忽略诊断日志失败 */ }
  }, [])

  useEffect(() => {
    void load()
    let unlisten: (() => void) | undefined
    let disposed = false
    try { void listen("ai-reply-payload", () => { void load() }).then(fn => { if (disposed) fn(); else unlisten = fn }).catch(cause => setError(`窗口事件连接失败：${String(cause)}`)) }
    catch (cause) { setError(`窗口事件连接失败：${String(cause)}`) }
    return () => { disposed = true; try { unlisten?.() } catch { /* 窗口关闭时事件桥可能已经断开 */ } }
  }, [load])

  // 有文本且已同意外发时自动生成（Alt+Z 直达结果）
  useEffect(() => {
    if (!payload || !consent) return
    const trimmed = payload.text.trim()
    if (!trimmed) return
    void generate(undefined, trimmed)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [payload, consent])

  const copy = async (value: string, key: string) => {
    try {
      await navigator.clipboard.writeText(value)
      setCopied(key)
      window.setTimeout(() => setCopied(""), 1400)
      void emit("clipboard-recorded", {}).catch(() => {})
    } catch (cause) { setError(`复制失败：${String(cause)}`) }
  }

  const close = () => { try { void getCurrentWindow().close().catch(() => window.close()) } catch { window.close() } }

  /** 取消本次生成：通知 Rust 丢弃结果并不再发起纠正重试，界面立即可用。 */
  const cancel = () => {
    const id = activeRequest.current
    if (!id) return
    void invoke("ai_reply_cancel", { id }).catch(() => {})
    activeRequest.current = 0
    requestId.current += 1
    setBusy(false)
    setError("已取消本次生成，可修改文字后重新生成")
  }

  const acceptConsent = () => { try { localStorage.setItem("ai-reply-consent", "1") } catch { /* 本次仍允许处理 */ } setConsent(true) }

  if (!payload) return <div className="flex h-screen w-screen flex-col items-center justify-center gap-3 bg-background p-6 text-center text-xs text-muted-foreground">
    <p>{loadFailed ? `没能读取到要处理的文字。${error}` : "正在打开…"}</p>
    <div className="flex gap-2">
      <button className="rounded-md border border-border px-3 py-1" onClick={() => void load()}>重试</button>
      <button className="rounded-md border border-border px-3 py-1" onClick={close}>关闭</button>
    </div>
  </div>

  if (!consent) return <div className="flex h-screen w-screen flex-col bg-background text-foreground">
    <header data-tauri-drag-region className="flex h-9 shrink-0 items-center justify-between border-b border-border/60 px-3">
      <span className="text-xs font-medium">AI 处理前请确认</span>
      <button className="rounded p-1 hover:bg-secondary" aria-label="关闭" onClick={close}><X className="h-3.5 w-3.5" /></button>
    </header>
    <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-4 text-xs leading-5">
      <p>以下文字将通过你配置的模型服务处理，仅发送本次内容，不会上传剪贴板历史或其他便签。</p>
      <pre className="max-h-40 overflow-auto whitespace-pre-wrap break-words rounded-lg border border-border/60 bg-card p-2 text-[11px]">{payload.text.slice(0, 1200) || "（空）"}</pre>
      <p className="text-muted-foreground">金额、日期等事实会原样保留；结果只用于复制，不会自动发送或改写便签。</p>
      <div className="flex gap-2">
        <button className="rounded-md bg-primary px-3 py-1.5 text-primary-foreground" onClick={acceptConsent}>继续</button>
        <button className="rounded-md border border-border px-3 py-1.5" onClick={close}>取消</button>
      </div>
    </div>
  </div>

  return <div className="flex h-screen w-screen flex-col bg-background text-foreground">
    <header data-tauri-drag-region className="flex h-9 shrink-0 items-center justify-between border-b border-border/60 px-3">
      <span className="text-xs font-medium">{noteMode ? `便签 · ${NOTE_LABELS[noteAction] ?? "AI 处理"}` : "AI 处理"}</span>
      <div className="flex items-center gap-1">
        {busy && <button className="rounded p-1 hover:bg-secondary" title="取消本次生成" aria-label="取消本次生成"
          onClick={cancel}><X className="h-3.5 w-3.5" /></button>}
        <button className="rounded p-1 hover:bg-secondary" title="重新生成" aria-label="重新生成"
          onClick={() => void generate()} disabled={busy}><RefreshCw className={`h-3.5 w-3.5 ${busy ? "animate-spin" : ""}`} /></button>
        <button className="rounded p-1 hover:bg-secondary" title="关闭" aria-label="关闭" onClick={close}><X className="h-3.5 w-3.5" /></button>
      </div>
    </header>

    <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-3">
      <section className="rounded-lg border border-border/60 bg-card">
        <button className="flex w-full items-center justify-between px-2 py-1.5 text-[11px] text-muted-foreground"
          onClick={() => setSourceOpen(open => !open)}>
          <span>{noteMode ? "便签内容" : "原始文字"} · {text.trim().length} 字</span>
          <span>{sourceOpen ? "收起" : "展开"}</span>
        </button>
        {sourceOpen && <textarea value={text} onChange={event => setText(event.target.value)}
          className="h-28 w-full resize-none border-t border-border/60 bg-transparent p-2 text-[11px] leading-5 outline-none" />}
      </section>

      {!noteMode && <div className="flex flex-wrap items-center gap-1 text-[11px]">
        <span className="text-muted-foreground">沟通对象</span>
        {["", ...TARGETS].map(item => <button key={item || "auto"}
          className={`rounded-full px-2 py-0.5 ${target === item ? "bg-primary text-primary-foreground" : "bg-secondary text-muted-foreground"}`}
          onClick={() => { setTarget(item); void generate(undefined, text, item) }}>
          {item || `自动${result ? `（${result.target}）` : ""}`}</button>)}
      </div>}

      {error && <p role="alert" className="rounded-md bg-destructive/10 p-2 text-[11px] text-destructive">{error}</p>}
      {busy && <p className="flex items-center gap-1 text-[11px] text-muted-foreground"><Loader2 className="h-3 w-3 animate-spin" />正在处理…</p>}

      {!noteMode && result && <>
        {result.versions.map((version, index) => <article key={version.kind + index} className="rounded-lg border border-border/60 bg-card p-2.5">
          <div className="mb-1 flex items-center justify-between">
            <span className="text-[11px] font-medium">{version.label}</span>
            <div className="flex items-center gap-1">
              <button className="rounded p-1 hover:bg-secondary" title="单条重新生成" aria-label={`重新生成${version.label}`}
                onClick={() => void generate(undefined, text)}><RefreshCw className="h-3 w-3" /></button>
              <button className="flex items-center gap-1 rounded px-1.5 py-1 text-[11px] hover:bg-secondary" aria-label={`复制${version.label}`}
                onClick={() => void copy(version.text, version.kind)}>
                {copied === version.kind ? <Check className="h-3 w-3" /> : <Copy className="h-3 w-3" />}
                {copied === version.kind ? "已复制" : "复制"}
              </button>
            </div>
          </div>
          <p className="whitespace-pre-wrap break-words text-[13px] leading-6">{version.text}</p>
        </article>)}

        {result.risks.length > 0 && <p className="rounded-md bg-amber-500/10 p-2 text-[11px] leading-5 text-amber-700">
          提示：{result.risks.join("；")}
        </p>}

        <details className="rounded-lg border border-border/60 bg-card p-2 text-[11px]" open={showHow}
          onToggle={event => setShowHow((event.target as HTMLDetailsElement).open)}>
          <summary className="cursor-pointer text-muted-foreground">帮我想想怎么说</summary>
          <p className="mt-1 whitespace-pre-wrap break-words leading-5">{result.how_to_say || "本次没有额外建议。"}</p>
        </details>

        <div className="flex flex-wrap gap-1 text-[11px]">
          {[["shorter", "再简短一点"], ["boundary", "有边界回复"], ["polish", "润色"], ["tighten", "精简"]].map(([hint, label]) =>
            <button key={hint} className="rounded-md border border-border px-2 py-1 hover:bg-secondary"
              onClick={() => void generate(hint, text)} disabled={busy}>{label}</button>)}
        </div>
        <p className="text-[10px] text-muted-foreground">对象：{result.target} · 场景：{result.scene} · 模型：{result.model}</p>
      </>}

      {noteMode && <>
        {noteResult && <article className="rounded-lg border border-border/60 bg-card p-2.5">
          <div className="mb-1 flex items-center justify-between">
            <span className="text-[11px] font-medium">{NOTE_LABELS[noteAction] ?? "AI 处理"}</span>
            <button className="flex items-center gap-1 rounded px-1.5 py-1 text-[11px] hover:bg-secondary"
              onClick={() => void copy(noteResult.output, "note")}>
              {copied === "note" ? <Check className="h-3 w-3" /> : <Copy className="h-3 w-3" />}
              {copied === "note" ? "已复制" : "复制"}
            </button>
          </div>
          <p className="whitespace-pre-wrap break-words text-[13px] leading-6">{noteResult.output}</p>
          <p className="mt-1 text-[10px] text-muted-foreground">模型：{noteResult.model} · 不会改写便签</p>
        </article>}
        <p className="text-[10px] text-muted-foreground">只处理当前便签的这段文字；结果仅供复制，不会自动写回便签或创建待办。</p>
      </>}
    </div>
  </div>
}
