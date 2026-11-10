import { useCallback, useEffect, useRef, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { emit, listen } from "@tauri-apps/api/event"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { Check, Columns2, Copy, Loader2, RefreshCw, X } from "lucide-react"
import { ActionAdviceView } from "@/components/action-advice"
import { normalizeActionAdvice, type ActionAdvice } from "@/lib/action-advice"
import { getNote } from "@/lib/notes"
import { loadTasks, saveTask } from "@/lib/db"
import type { Task } from "@/components/task-card"

interface Payload { text: string; source: string; noteId?: string | null; action?: string | null; noteSnapshot?: string | null; result?: { output: string; model: string; advice?: unknown } | null }
interface ReplyVersion { kind: string; label: string; text: string }
type ReplyStance = "cooperate" | "firm" | "compromise"
type ReplyStyle = "natural" | "empathetic" | "professional"
type ReplyGrid = Record<ReplyStance, Partial<Record<ReplyStyle, string | null>>>
interface ReplyResult { target: string; scene: string; versions: ReplyVersion[]; risks: string[]; how_to_say: string; model: string; advice: ActionAdvice | null; replies?: ReplyGrid | null; recommended_stance?: ReplyStance | null; recommendation_reason?: string | null; action_advice?: string | null; single_reply?: string | null }
interface NoteResult { output: string; model: string; advice: ActionAdvice | null }

const TARGETS = ["领导", "同事", "客户", "供应商", "合作伙伴", "朋友", "陌生人", "未知"]
const STANCES: [ReplyStance, string][] = [["cooperate", "理解配合"], ["firm", "坚持要求"], ["compromise", "折中协调"]]
const NOTE_LABELS: Record<string, string> = { note_key_points: "要点总结", note_actions: "行动建议" }
function withTimeout<T>(request: Promise<T>, ms = 210_000): Promise<T> {
  let timer = 0
  return Promise.race([request, new Promise<never>((_, reject) => { timer = window.setTimeout(() => reject(new Error("AI 请求超时，请稍后重试或切换模型")), ms) })]).finally(() => window.clearTimeout(timer))
}

export default function AiReplyApp() {
  const [payload, setPayload] = useState<Payload | null>(null)
  const [text, setText] = useState("")
  const [target, setTarget] = useState("")
  const [clipboardMode, setClipboardMode] = useState<"incoming" | "polish" | "actions">("incoming")
  const [selectedReplyKind, setSelectedReplyKind] = useState("natural")
  const [selectedStance, setSelectedStance] = useState<ReplyStance>("cooperate")
  const [result, setResult] = useState<ReplyResult | null>(null)
  const [noteResult, setNoteResult] = useState<NoteResult | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [copied, setCopied] = useState("")
  const [showHow, setShowHow] = useState(false)
  const [consent, setConsent] = useState(() => { try { return localStorage.getItem("ai-reply-consent") === "1" } catch { return false } })
  const [sourceOpen, setSourceOpen] = useState(false)
  const [loadFailed, setLoadFailed] = useState(false)
  const [todoDraft, setTodoDraft] = useState<string | null>(null)
  const [todoDate, setTodoDate] = useState("")
  const [todoBusy, setTodoBusy] = useState(false)
  const [todoNotice, setTodoNotice] = useState("")
  const [arranged, setArranged] = useState(false)
  const requestId = useRef(Date.now() * 1000)
  const activeRequest = useRef(0)
  const dispatchedRequest = useRef(0)
  const mounted = useRef(true)
  const loadId = useRef(0)
  const noteSnapshot = useRef<string | null>(null)
  const todoBusyRef = useRef(false)
  const noteMode = payload?.source === "note"
  const noteAction = payload?.action ?? "note_key_points"
  const stanceReplies = result?.replies?.[selectedStance]

  const invalidate = useCallback(() => {
    const id = activeRequest.current
    if (id && dispatchedRequest.current === id) void invoke("ai_reply_cancel", { id }).catch(() => {})
    if (dispatchedRequest.current === id) dispatchedRequest.current = 0
    requestId.current += 1
    activeRequest.current = 0
  }, [])

  const generate = useCallback(async (hint?: string, override?: string, overrideTarget?: string, overrideMode?: "incoming" | "polish" | "actions") => {
    const source = (override ?? text).trim()
    if (!source) { setError("当前没有可处理的文字"); return }
    if (activeRequest.current) return
    const id = ++requestId.current
    activeRequest.current = id
    setBusy(true); setError(""); setResult(null); setNoteResult(null); setTodoDraft(null); setTodoNotice(""); setArranged(false)
    if (noteMode && noteAction === "note_actions") void getCurrentWindow().hide().catch(() => {})
    try {
      const mode = overrideMode ?? clipboardMode
      if (noteMode || mode === "actions") {
        const saved = noteMode && payload?.noteId ? await getNote(payload.noteId) : null
        if (payload?.noteSnapshot != null && saved?.content !== payload.noteSnapshot) throw new Error("便签内容已改变，请从便签重新发起")
        noteSnapshot.current = saved?.content ?? null
        if (id !== requestId.current || !mounted.current) return
        dispatchedRequest.current = id
        const value = await withTimeout(invoke<{ output: string; model: string; advice?: unknown }>("note_ai_transform", { action: noteMode ? noteAction : "clipboard_actions", text: source, requestId: id }))
        if (!value || typeof value.output !== "string" || !value.output.trim()) throw new Error("AI 未返回可用的便签结果")
        if (payload?.noteId && (await getNote(payload.noteId)).content !== noteSnapshot.current) throw new Error("生成期间便签内容已改变，请从便签重新发起")
        if (id === requestId.current && mounted.current) setNoteResult({ output: value.output, model: value.model, advice: normalizeActionAdvice(value.advice) })
      } else {
        dispatchedRequest.current = id
        const value = await withTimeout(invoke<ReplyResult>("ai_reply", { text: source, target: (overrideTarget ?? target) || null, hint: hint ?? null, mode, stance: null, style: null, requestId: id }))
        if (!value || (mode === "incoming" ? !value.replies || !Object.values(value.replies).some(row => Object.values(row ?? {}).some(cell => typeof cell === "string" && cell.trim())) : !Array.isArray(value.versions) || value.versions.length !== 3 || value.versions.some(v => typeof v?.text !== "string" || !v.text.trim()))) throw new Error("AI 回复格式不完整，请重试或切换模型")
        if (id === requestId.current && mounted.current) {
          const initialStance = mode === "incoming" && value.recommended_stance ? value.recommended_stance : "cooperate"
          setSelectedStance(initialStance)
          if (mode === "incoming") setSelectedReplyKind("natural")
          setResult({ ...value, advice: normalizeActionAdvice(value.advice), risks: Array.isArray(value.risks) ? value.risks : [], how_to_say: value.how_to_say || "", target: value.target || "未知", versions: value.versions.map((v, index) => ({ kind: ["natural", "eq", "pro"][index], label: v.label || ["自然版", "委婉版", "专业版"][index], text: v.text })) })
          setTarget(value.target || "未知")
        }
      }
    } catch (exception) {
      if (String(exception).includes("超时") && id === requestId.current) void invoke("ai_reply_cancel", { id }).catch(() => {})
      if (id === requestId.current && mounted.current) setError(String(exception).replace(/^Error:\s*/, ""))
    } finally {
      if (dispatchedRequest.current === id) dispatchedRequest.current = 0
      if (id === requestId.current && mounted.current) { setBusy(false); activeRequest.current = 0 }
    }
  }, [text, target, noteMode, noteAction, payload, clipboardMode])

  const load = useCallback(async () => {
    invalidate()
    const ticket = ++loadId.current
    noteSnapshot.current = null
    if (mounted.current) { setBusy(false); setTodoDraft(null); setTodoNotice("") }
    // 偶发竞态：窗口可能在 payload 写入前完成加载，重试几次再判定失败
    let lastError = ""
    for (let attempt = 0; attempt < 5; attempt += 1) {
      let value: Payload | null = null
      try { value = await withTimeout(invoke<Payload | null>("ai_reply_payload"), 5_000) } catch (cause) { lastError = String(cause) }
      if (value && typeof value.text === "string") {
        if (!mounted.current || ticket !== loadId.current) return
        setPayload(value)
        setClipboardMode(value.action === "clipboard_actions" ? "actions" : value.action === "clipboard_polish" ? "polish" : "incoming")
        setText(value.text)
        setResult(null)
        setNoteResult(value.result && typeof value.result.output === "string"
          ? { output: value.result.output, model: value.result.model, advice: normalizeActionAdvice(value.result.advice) }
          : null)
        setError(""); setTarget(""); setArranged(false)
        setLoadFailed(false)
        return
      }
      if (value) lastError = "回复窗口收到的数据格式不正确"
      await new Promise(resolve => window.setTimeout(resolve, 250))
    }
    if (!mounted.current || ticket !== loadId.current) return
    setLoadFailed(true)
    setError(lastError || "回复窗口尚未收到剪贴板文字")
    try {
      const { writeTextFile } = await import("@tauri-apps/plugin-fs")
      const { appDataDir } = await import("@tauri-apps/api/path")
      await writeTextFile(`${await appDataDir()}ai-reply-error.log`, `[${new Date().toISOString()}] ai_reply_payload 连续 5 次返回空；最后一次错误：${lastError || "（返回 null，无错误）"}\n`, { append: true })
    } catch { /* 忽略诊断日志失败 */ }
  }, [invalidate])

  useEffect(() => {
    mounted.current = true
    void load()
    let unlisten: (() => void) | undefined
    let disposed = false
    try { void listen("ai-reply-payload", () => { void load() }).then(fn => { if (disposed) fn(); else unlisten = fn }).catch(cause => { if (!disposed) setError(`窗口事件连接失败：${String(cause)}`) }) }
    catch (cause) { setError(`窗口事件连接失败：${String(cause)}`) }
    return () => { disposed = true; mounted.current = false; loadId.current += 1; invalidate(); try { unlisten?.() } catch { /* 窗口关闭时事件桥可能已经断开 */ } }
  }, [load, invalidate])

  // 有文本且已同意外发时自动生成（Alt+Z 直达结果）
  useEffect(() => {
    if (!payload || !consent) return
    if (payload.result) return
    const trimmed = payload.text.trim()
    if (!trimmed) return
    const mode = payload.action === "clipboard_actions" ? "actions" : payload.action === "clipboard_polish" ? "polish" : "incoming"
    void generate(undefined, trimmed, undefined, mode)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [payload, consent])

  useEffect(() => {
    if (!payload || !noteMode || noteAction !== "note_actions") return
    const window = getCurrentWindow()
    if (!consent || (!busy && (noteResult || error))) {
      void window.show().then(() => window.setFocus()).catch(() => {})
    }
  }, [payload, noteMode, noteAction, consent, busy, noteResult, error])

  useEffect(() => {
    if (!noteMode || !payload?.noteId) return
    let disposed = false
    let unlisten: (() => void) | undefined
    const noteId = payload.noteId
    void listen<string>("notes-changed", event => {
      if (event.payload !== noteId && event.payload !== "*") return
      if (noteSnapshot.current === null) return
      void getNote(noteId).then(note => {
        if (disposed || note.content === noteSnapshot.current) return
        invalidate(); noteSnapshot.current = null
        setBusy(false); setNoteResult(null); setTodoDraft(null)
        setError("便签内容已改变，请从便签重新发起建议")
      }).catch(() => {
        if (!disposed) { invalidate(); setBusy(false); setNoteResult(null); setTodoDraft(null); setError("便签已不可用，请重新打开") }
      })
    }).then(off => { if (disposed) off(); else unlisten = off }).catch(() => {})
    return () => { disposed = true; unlisten?.() }
  }, [noteMode, payload?.noteId, invalidate])

  const copy = async (value: string, key: string) => {
    try {
      await navigator.clipboard.writeText(value)
      if (mounted.current) setCopied(key)
      window.setTimeout(() => { if (mounted.current) setCopied("") }, 1400)
      void emit("clipboard-recorded", {}).catch(() => {})
    } catch (cause) { if (mounted.current) setError(`复制失败：${String(cause)}`) }
  }

  const close = () => { invalidate(); try { void getCurrentWindow().close().catch(() => window.close()) } catch { window.close() } }

  /** 取消本次生成：通知 Rust 丢弃结果并不再发起纠正重试，界面立即可用。 */
  const cancel = () => {
    if (!activeRequest.current) return
    invalidate()
    setBusy(false)
    setError("已取消本次生成，可修改文字后重新生成")
  }

  const createTodo = async () => {
    const title = (todoDraft || "").trim()
    if (!payload?.noteId || !title || todoBusyRef.current) return
    todoBusyRef.current = true
    const generation = requestId.current
    const snapshot = noteSnapshot.current
    setTodoBusy(true); setError("")
    try {
      if (snapshot === null || (await getNote(payload.noteId)).content !== snapshot) throw new Error("便签已改变，请重新生成建议")
      const date = todoDate ? new Date(todoDate) : null
      if (date && Number.isNaN(date.getTime())) throw new Error("请选择有效的时间")
      const sourceKey = `note-advice:${payload.noteId}:${title.toLowerCase().slice(0, 160)}`
      if ((await loadTasks()).some(task => !task.completed && task.sourceKey === sourceKey)) throw new Error("已有相同的未完成待办，请先查看待办列表")
      if (!mounted.current || generation !== requestId.current || (await getNote(payload.noteId)).content !== snapshot) throw new Error("便签已改变，请重新生成建议")
      const task: Task = { id: crypto.randomUUID(), title, description: "来自便签的行动建议", deadline: date,
        deadlineDateOnly: false, completed: false, category: "general", createdAt: new Date(), sourceKey,
        ...(date ? { reminder: { enabled: true, time: date } } : {}) }
      await saveTask(task)
      if (mounted.current && generation === requestId.current) { setTodoDraft(null); setTodoDate(""); setTodoNotice("已加入待办") }
    } catch (cause) { if (mounted.current && generation === requestId.current) setError(String(cause).replace(/^Error:\s*/, "")) }
    finally { todoBusyRef.current = false; if (mounted.current) setTodoBusy(false) }
  }

  const acceptConsent = () => {
    try { localStorage.setItem("ai-reply-consent", "1") } catch { /* 本次仍允许处理 */ }
    if (noteMode && noteAction === "note_actions") void getCurrentWindow().hide().catch(() => {})
    setConsent(true)
  }

  const arrangeButton = noteMode && noteAction === "note_actions" && noteResult
    ? <button type="button" title="与主界面并排，并调整为相同大小" aria-label="与主界面并排展示，并调整为相同大小"
      className="inline-flex h-6 items-center gap-1 rounded-md border border-border/70 bg-card/90 px-1.5 text-[10px] text-muted-foreground hover:bg-secondary hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      onClick={() => { setError(""); void invoke("arrange_note_action_result").then(() => setArranged(true)).catch(cause => setError(String(cause).replace(/^Error:\s*/, ""))) }}>
      <Columns2 className="h-3 w-3" />{arranged ? "已并排" : "并排"}
    </button>
    : null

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
      <span className="text-xs font-medium">{noteMode ? `便签 · ${NOTE_LABELS[noteAction] ?? "AI 处理"}` : "剪贴板 · " + (clipboardMode === "incoming" ? "回复对方" : clipboardMode === "polish" ? "润色草稿" : "一键研判")}</span>
      <div className="flex items-center gap-1">
        {busy && <button className="rounded p-1 hover:bg-secondary" title="取消本次生成" aria-label="取消本次生成"
          onClick={cancel}><X className="h-3.5 w-3.5" /></button>}
        <button className="rounded p-1 hover:bg-secondary" title="重新生成" aria-label="重新生成"
          onClick={() => void generate()} disabled={busy}><RefreshCw className={`h-3.5 w-3.5 ${busy ? "animate-spin" : ""}`} /></button>
        <button className="rounded p-1 hover:bg-secondary" title="关闭" aria-label="关闭" onClick={close}><X className="h-3.5 w-3.5" /></button>
      </div>
    </header>

    {!noteMode && <nav className="flex shrink-0 gap-1 border-b border-border/60 p-2" aria-label="剪贴板 AI 功能">
      {([["incoming", "回复对方"], ["polish", "润色草稿"], ["actions", "一键研判"]] as const).map(([mode, label]) => <button key={mode}
        className={`flex-1 rounded-lg px-2 py-2 text-xs font-medium ${clipboardMode === mode ? "bg-primary text-primary-foreground" : "bg-secondary text-muted-foreground hover:text-foreground"}`}
        aria-pressed={clipboardMode === mode} onClick={() => { if (mode === clipboardMode) return; invalidate(); setBusy(false); setClipboardMode(mode); void generate(undefined, text, undefined, mode) }}>{label}</button>)}
    </nav>}
    <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-3">
      <section className="rounded-lg border border-border/60 bg-card">
        <button className="flex w-full items-center justify-between px-2 py-1.5 text-[11px] text-muted-foreground"
          onClick={() => setSourceOpen(open => !open)}>
          <span>{noteMode ? "便签内容" : clipboardMode === "incoming" ? "对方消息" : clipboardMode === "polish" ? "我的草稿" : "待分析内容"} · {text.trim().length} 字</span>
          <span>{sourceOpen ? "收起" : "展开"}</span>
        </button>
        {!sourceOpen && clipboardMode === "incoming" && !noteMode && <p className="line-clamp-3 whitespace-pre-wrap break-words px-2 pb-2 text-xs leading-5 text-muted-foreground">{text || "（空）"}</p>}
        {sourceOpen && <textarea value={text} onChange={event => {
          invalidate(); setBusy(false); setResult(null); setNoteResult(null); setTodoDraft(null); setTodoNotice("")
          setText(event.target.value)
        }}
          className="h-28 w-full resize-none border-t border-border/60 bg-transparent p-2 text-[11px] leading-5 outline-none" />}
      </section>

      {!noteMode && clipboardMode !== "actions" && <div className="flex flex-wrap items-center gap-1 text-[11px]">
        <span className="text-muted-foreground">沟通对象</span>
        {["", ...TARGETS].map(item => <button key={item || "auto"}
          className={`rounded-full px-2 py-0.5 ${target === item ? "bg-primary text-primary-foreground" : "bg-secondary text-muted-foreground"}`}
          disabled={busy} onClick={() => { setTarget(item); void generate(undefined, text, item) }}>
          {item || `自动${result ? `（${result.target}）` : ""}`}</button>)}
      </div>}

      {error && <div role="alert" className="rounded-md bg-destructive/10 p-2 text-[11px] text-destructive">{error}
        {!busy && <button className="ml-2 underline" onClick={() => void generate()}>重试</button>}</div>}
      {busy && <p role="status" className="flex items-center gap-1 text-[11px] text-muted-foreground"><Loader2 className="h-3 w-3 animate-spin motion-reduce:animate-none" />正在处理…</p>}

      {!noteMode && clipboardMode !== "actions" && result && <>
        {clipboardMode === "incoming" && result.replies ? <>
          <section className="rounded-xl border border-primary/20 bg-card p-2.5" aria-label="回复立场">
            <div className="mb-2 flex items-center gap-2"><h2 className="shrink-0 text-xs font-semibold">回复立场</h2><span className="text-[10px] leading-4 text-muted-foreground">{result.recommendation_reason || "可按需要调整"}</span></div>
            <div className="flex gap-1">{[...STANCES].sort(([a], [b]) => Number(b === (result.recommended_stance ?? "cooperate")) - Number(a === (result.recommended_stance ?? "cooperate"))).map(([key, label]) => <button key={key} className={`flex-1 rounded-lg px-1 py-1.5 text-[11px] ${selectedStance === key ? "bg-primary text-primary-foreground" : "bg-secondary text-muted-foreground hover:text-foreground"}`} aria-pressed={selectedStance === key} onClick={() => setSelectedStance(key)}>{label}{key === (result.recommended_stance ?? "cooperate") ? " · 推荐" : ""}</button>)}</div>
          </section>
          <div className="space-y-2" aria-label="三种表达版本">{([ ["natural", "自然"], ["professional", "专业"], ["empathetic", "高情商"] ] as const).map(([style, label]) => {
            const reply = stanceReplies?.[style]
            const key = `incoming-${selectedStance}-${style}`
            return <article key={style} className="rounded-xl border border-border/70 bg-card p-2.5">
              <div className="mb-1.5 flex items-center justify-between"><span className="text-[11px] font-semibold">{label}</span>
                <button className="flex items-center gap-1 rounded px-1.5 py-1 text-[11px] text-muted-foreground hover:bg-secondary hover:text-foreground disabled:opacity-40" disabled={!reply} onClick={() => reply && void copy(reply, key)}>
                  {copied === key ? <Check className="h-3 w-3" /> : <Copy className="h-3 w-3" />}{copied === key ? "已复制" : "复制"}</button></div>
              {reply ? <p className="whitespace-pre-wrap break-words text-[13px] leading-5">{reply}</p> : <p className="text-[11px] text-muted-foreground">此版本暂未生成</p>}
            </article>
          })}</div>
          <section className="rounded-xl border border-border/60 bg-secondary/35 p-3"><h2 className="mb-1 text-xs font-semibold">下一步建议</h2>{result.action_advice ? <p className="whitespace-pre-wrap break-words text-xs leading-5">{result.action_advice}</p> : result.advice ? <ActionAdviceView advice={result.advice} mode="communication" onCopy={value => void copy(value, "advice")} /> : <p className="text-xs leading-5 text-muted-foreground">本次未返回行动建议。</p>}</section>
          {result.risks.length > 0 && <details className="rounded-lg border border-amber-500/20 bg-amber-500/[0.04] p-2 text-[11px]"><summary className="cursor-pointer text-amber-700">风险提醒</summary><p className="mt-1 leading-5">{result.risks.join("；")}</p></details>}
        </> : <>
        <div className="flex items-baseline justify-between px-0.5"><h2 className="text-xs font-semibold">润色结果</h2><span className="text-[10px] text-muted-foreground">3 种润色版本，选一条复制</span></div>
        {result.versions.map((version, index) => <article key={version.kind + index}
          className={selectedReplyKind === version.kind ? "rounded-lg border border-primary/35 bg-primary/[0.035] p-2.5" : "rounded-lg border border-border/60 bg-card p-2.5"}>
          <div className="mb-1 flex items-center justify-between">
            <span className="text-[11px] font-medium">{version.label}</span>
            <div className="flex items-center gap-1">
              <button className="rounded p-1 hover:bg-secondary" title="单条重新生成" aria-label={`重新生成${version.label}`}
                disabled={busy} onClick={() => void generate(undefined, text, undefined, clipboardMode)}><RefreshCw className="h-3 w-3" /></button>
              <button className="flex items-center gap-1 rounded px-1.5 py-1 text-[11px] hover:bg-secondary" aria-label={`复制${version.label}`}
                onClick={() => { setSelectedReplyKind(version.kind); void copy(version.text, version.kind) }}>
                {copied === version.kind ? <Check className="h-3 w-3" /> : <Copy className="h-3 w-3" />}
                {copied === version.kind ? "已复制" : "复制"}
              </button>
            </div>
          </div>
          <textarea aria-label={`编辑${version.label}`} value={version.text} rows={2}
            onFocus={() => setSelectedReplyKind(version.kind)}
            onClick={() => setSelectedReplyKind(version.kind)}
            className="w-full resize-y rounded border border-transparent bg-transparent p-1 text-[13px] leading-6 outline-none focus-visible:border-primary"
            onChange={event => setResult(current => current ? { ...current, versions: current.versions.map((item, i) => i === index ? { ...item, text: event.target.value } : item) } : current)} />
        </article>)}

        {result.risks.length > 0 && <p className="rounded-md bg-amber-500/10 p-2 text-[11px] leading-5 text-amber-700">
          提示：{result.risks.join("；")}
        </p>}

        <details className="rounded-lg border border-border/60 bg-card p-2 text-[11px]" open={showHow}
          onToggle={event => setShowHow((event.target as HTMLDetailsElement).open)}>
          <summary className="cursor-pointer text-muted-foreground">{clipboardMode === "incoming" ? "表达提示与可能的误解" : "润色说明与表达风险"}</summary>
          <p className="mt-1 whitespace-pre-wrap break-words leading-5">{result.how_to_say || "暂无额外提示。"}</p>
        </details>

        <div className="flex flex-wrap gap-1 text-[11px]">
          {(clipboardMode === "incoming"
            ? [["shorter", "再简短一点"], ["boundary", "有边界回复"], ["polish", "更委婉"], ["tighten", "精简"]]
            : [["shorter", "更简短"], ["boundary", "更有边界"], ["polish", "更自然"], ["tighten", "精简草稿"]]).map(([hint, label]) =>
            <button key={hint} className="rounded-md border border-border px-2 py-1 hover:bg-secondary"
              onClick={() => void generate(hint, text, undefined, clipboardMode)} disabled={busy}>{label}</button>)}
        </div>
        <p className="text-[10px] text-muted-foreground">对象：{result.target} · 场景：{result.scene} · 模型：{result.model}</p>
        </>}
      </>}

      {(noteMode || clipboardMode === "actions") && <>
        {noteResult?.advice && (!noteMode || noteAction === "note_actions") && <ActionAdviceView advice={noteResult.advice} mode={noteMode ? "note" : "action"}
          onCopy={value => void copy(value, "script")} onTodo={noteMode && payload.noteId ? title => { setTodoDraft(title); setTodoDate(""); setTodoNotice("") } : undefined}
          actionSlot={arrangeButton} />}
        {todoDraft !== null && <section className="rounded-xl border border-border bg-card p-3 text-xs" aria-label="确认待办草稿">
          <p className="font-medium">确认待办草稿</p>
          <label className="mt-2 block">事项<input className="mt-1 w-full rounded-md border border-border bg-background px-2 py-1.5" value={todoDraft} onChange={event => setTodoDraft(event.target.value)} /></label>
          <label className="mt-2 block text-muted-foreground">提醒时间（可选）<input type="datetime-local" className="mt-1 w-full rounded-md border border-border bg-background px-2 py-1.5 text-foreground" value={todoDate} onChange={event => setTodoDate(event.target.value)} /></label>
          <div className="mt-3 flex gap-2"><button className="rounded-md bg-primary px-2 py-1.5 text-primary-foreground" disabled={todoBusy || !todoDraft.trim()} onClick={() => void createTodo()}>确认加入待办</button>
            <button className="rounded-md border border-border px-2 py-1.5" disabled={todoBusy} onClick={() => setTodoDraft(null)}>取消</button></div>
        </section>}
        {todoNotice && <p role="status" className="text-xs text-primary">{todoNotice}</p>}
        {noteResult && <article className="rounded-lg border border-border/60 bg-card p-2.5">
          <div className="mb-1 flex items-center justify-between">
            <span className="text-[11px] font-medium">{noteMode ? (NOTE_LABELS[noteAction] ?? "AI 处理") : "一键研判"}</span>
            <div className="flex items-center gap-1">{!noteResult.advice && arrangeButton}<button className="flex items-center gap-1 rounded px-1.5 py-1 text-[11px] hover:bg-secondary"
              onClick={() => void copy(noteResult.output, "note")}>
              {copied === "note" ? <Check className="h-3 w-3" /> : <Copy className="h-3 w-3" />}
              {copied === "note" ? "已复制" : "复制"}
            </button></div>
          </div>
          {!noteResult.advice && (!noteMode || noteAction === "note_actions"
            ? <details><summary className="cursor-pointer text-xs text-muted-foreground">未能整理出优先行动，查看模型原文</summary><p className="mt-2 whitespace-pre-wrap break-words text-[13px] leading-6">{noteResult.output}</p></details>
            : <p className="whitespace-pre-wrap break-words text-[13px] leading-6">{noteResult.output}</p>)}
          <p className="mt-1 text-[10px] text-muted-foreground">模型：{noteResult.model} · 不会改写便签</p>
        </article>}
        <p className="text-[10px] text-muted-foreground">结果仅供参考，不会自动修改原文或创建待办。</p>
      </>}
    </div>
  </div>
}
