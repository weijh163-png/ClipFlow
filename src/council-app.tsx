import { Component, useCallback, useEffect, useMemo, useRef, useState, type ErrorInfo, type ReactNode } from "react"
import { listen } from "@tauri-apps/api/event"
import { save } from "@tauri-apps/plugin-dialog"
import { writeTextFile } from "@tauri-apps/plugin-fs"
import {
  Plus, RefreshCw, Settings2, Download, Pause, Play, XCircle,
  MessageSquare, Layers, Scale, ChevronRight, FlaskConical, History, Trash2,
} from "lucide-react"
import {
  api, STAGES, STATUS_LABEL, STATUS_TONE, timeAgo,
  type Bundle, type ModelStatus, type SessionRow, type Stage,
} from "./components/council/api"
import { Cockpit } from "./components/council/cockpit"
import { ChatView } from "./components/council/chat-view"
import { EvidenceView } from "./components/council/evidence-view"
import { ReportView } from "./components/council/report-view"
import { AuditView } from "./components/council/audit-view"
import { DualLensView } from "./components/council/dual-lens-view"
import { NewSessionDialog, RolesDialog, EvalDialog, ModelDialog } from "./components/council/dialogs"
import "./components/council/council.css"

type Tab = "cockpit" | "chat" | "evidence" | "history"

const TABS: { key: Tab; label: string; icon: typeof Layers }[] = [
  { key: "cockpit", label: "决策结论", icon: Layers },
  { key: "chat", label: "专家群聊", icon: MessageSquare },
  { key: "history", label: "双镜鉴复议", icon: History },
  { key: "evidence", label: "证据与审计", icon: Scale },
]

function listOf<T>(value: unknown): T[] {
  return Array.isArray(value) ? value as T[] : []
}

// SQLite migrations and older desktop builds can leave optional collection
// fields absent. Never let a partial refresh take down the whole committee UI.
function normalizeBundle(data: Bundle): Bundle {
  return {
    ...data,
    messages: listOf<Bundle["messages"][number]>(data?.messages),
    plans: listOf<Bundle["plans"][number]>(data?.plans),
    evidence: listOf<Bundle["evidence"][number]>(data?.evidence),
    disputes: listOf<Bundle["disputes"][number]>(data?.disputes),
    reviews: listOf<Bundle["reviews"][number]>(data?.reviews),
    reports: listOf<Bundle["reports"][number]>(data?.reports),
    discussion_runs: listOf<NonNullable<Bundle["discussion_runs"]>[number]>(data?.discussion_runs),
    discussion_participants: listOf<NonNullable<Bundle["discussion_participants"]>[number]>(data?.discussion_participants),
    discussion_run_participants: listOf<NonNullable<Bundle["discussion_run_participants"]>[number]>(data?.discussion_run_participants),
    approvals: listOf<Bundle["approvals"][number]>(data?.approvals),
    api_calls: listOf<Bundle["api_calls"][number]>(data?.api_calls),
    stages: listOf<Stage>(data?.stages),
  }
}

type CouncilBoundaryProps = { children: ReactNode; onRetry: () => void }
type CouncilBoundaryState = { error: Error | null }

class CouncilErrorBoundary extends Component<CouncilBoundaryProps, CouncilBoundaryState> {
  state: CouncilBoundaryState = { error: null }

  static getDerivedStateFromError(error: Error): CouncilBoundaryState {
    return { error }
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("[AI 决策委员会] 界面渲染异常：", error.message, info.componentStack?.slice(0, 600))
  }

  retry = () => {
    this.setState({ error: null })
    this.props.onRetry()
  }

  render() {
    if (!this.state.error) return this.props.children
    return <main className="flex h-screen items-center justify-center bg-background p-6 text-foreground">
      <section className="max-w-md rounded-xl border border-border bg-card p-6 text-center shadow-sm">
        <h1 className="text-base font-semibold">本次讨论记录暂时无法展示</h1>
        <p className="mt-2 text-sm leading-6 text-muted-foreground">讨论数据已保留。请重新加载；若仍有异常，可切换其他议题后再回来。</p>
        <button className="council-primary mx-auto mt-4 w-auto" onClick={this.retry}>重新加载讨论</button>
      </section>
    </main>
  }
}

export default function CouncilApp() {
  const [sessions, setSessions] = useState<SessionRow[]>([])
  const [currentId, setCurrentId] = useState<string | null>(null)
  const [bundle, setBundle] = useState<Bundle | null>(null)
  const [tab, setTab] = useState<Tab>("cockpit")
  const [model, setModel] = useState<ModelStatus | null>(null)
  const [newOpen, setNewOpen] = useState(false)
  const [rolesOpen, setRolesOpen] = useState(false)
  const [evalOpen, setEvalOpen] = useState(false)
  const [modelOpen, setModelOpen] = useState(false)
  const [live, setLive] = useState<string>("")
  const [drafts, setDrafts] = useState<Record<string, string>>({})
  const [toast, setToast] = useState<{ tone: "info" | "error" | "ok"; text: string } | null>(null)
  const [loading, setLoading] = useState(false)
  const [traceMessageId, setTraceMessageId] = useState("")
  const currentIdRef = useRef<string | null>(null)
  currentIdRef.current = currentId

  const notify = useCallback((text: string, tone: "info" | "error" | "ok" = "info") => {
    setToast({ tone, text })
    window.setTimeout(() => setToast(null), tone === "error" ? 7000 : 4000)
  }, [])

  const loadSessions = useCallback(async () => {
    try {
      const rows = await api.listSessions()
      setSessions(rows)
      if (!currentIdRef.current && rows.length > 0) setCurrentId(rows[0].id)
      return rows
    } catch (error) {
      notify(`读取会话列表失败：${String(error)}`, "error")
      return []
    }
  }, [notify])

  const loadBundle = useCallback(async (id: string) => {
    try {
      const data = await api.getSession(id)
      // 防止切换会话后旧请求覆盖新会话
      if (currentIdRef.current && currentIdRef.current !== id) return
      setBundle(normalizeBundle(data))
    } catch (error) {
      notify(`读取会话失败：${String(error)}`, "error")
    }
  }, [notify])

  const refreshAll = useCallback(async () => {
    const rows = await loadSessions()
    const id = currentIdRef.current ?? rows[0]?.id
    if (id) await loadBundle(id)
  }, [loadSessions, loadBundle])

  // 首屏
  useEffect(() => {
    void refreshAll()
    api.modelStatus().then(setModel).catch(() => setModel({ usable: false, message: "无法读取模型状态" }))
  }, [refreshAll])

  // 事件订阅：必须在卸载时解绑，避免重复监听导致重复刷新/重复发言（V6.0 §6.5）
  useEffect(() => {
    const unlistenPromise = listen<any>("dc-progress", event => {
      const payload = event.payload || {}
      if (payload.session_id && currentIdRef.current && payload.session_id !== currentIdRef.current) {
        // 其它会话的进度：只刷新列表，不打断当前阅读
        void loadSessions()
        return
      }
      if (payload.message) setLive(String(payload.message))
      if (payload.status === "STREAMING" && payload.role_id && payload.delta) {
        const role = String(payload.role_id); const delta = String(payload.delta)
        setDrafts(current => ({ ...current, [role]: `${current[role] || ""}${delta}`.slice(-6000) }))
      }
      if ((payload.status === "STREAM_COMPLETE" || payload.status === "STREAM_FAILED") && payload.role_id) {
        const role = String(payload.role_id)
        setDrafts(current => { const next = { ...current }; delete next[role]; return next })
      }
      if (payload.status === "FAILED" && payload.message) notify(String(payload.message), "error")
      void loadSessions()
      if (currentIdRef.current) void loadBundle(currentIdRef.current)
    })
    return () => {
      void unlistenPromise.then(unlisten => unlisten())
    }
  }, [loadSessions, loadBundle, notify])

  // 运行中兜底轮询：事件丢失时仍能看到真实进度
  useEffect(() => {
    if (!currentId || !bundle) return
    const running = bundle.session.status === "RUNNING" || bundle.session.status === "PAUSED"
      || bundle.discussion_runs?.some(item => item.status === "RUNNING")
    if (!running) return
    const timer = window.setInterval(() => {
      void loadBundle(currentId)
      void loadSessions()
    }, 3500)
    return () => window.clearInterval(timer)
  }, [currentId, bundle?.session.status, bundle?.discussion_runs, loadBundle, loadSessions])

  useEffect(() => {
    if (!currentId) { setBundle(null); return }
    setLive("")
    setDrafts({})
    setTraceMessageId("")
    void loadBundle(currentId)
  }, [currentId, loadBundle])

  const active = useMemo(
    () => sessions.find(row => row.id === currentId) || null,
    [sessions, currentId],
  )

  const stageIndex = useMemo(() => {
    if (!bundle) return -1
    if (["COMPLETED", "APPROVED", "APPROVED_WITH_EDITS", "NEEDS_EVIDENCE", "PILOT_FIRST", "DEFERRED", "REJECTED"].includes(bundle.session.status)) return STAGES.length
    return STAGES.findIndex(item => item.key === (bundle.session.stage as Stage))
  }, [bundle])

  const run = async (label: string, action: () => Promise<void>) => {
    setLoading(true)
    try {
      await action()
      notify(`${label}已提交`)
      await refreshAll()
    } catch (error) {
      notify(String(error), "error")
    } finally {
      setLoading(false)
    }
  }

  const handleExport = async () => {
    if (!currentId) return
    try {
      const markdown = await api.exportMarkdown(currentId)
      const target = await save({
        defaultPath: `${(active?.title || "决策报告").replace(/[\\/:*?"<>|]/g, "_")}.md`,
        filters: [{ name: "Markdown", extensions: ["md"] }],
      })
      if (!target) return
      await writeTextFile(target, markdown)
      notify("已导出 Markdown", "ok")
    } catch (error) {
      notify(`导出失败：${String(error)}`, "error")
    }
  }

  const startDiscussion = (kind: "EXPERT_CONTINUE" | "LENS_HANDOFF" | "JOINT_GROUP", focus: string, rounds: number,
    options: { replyToMessageId?: string; targetRoleId?: string } = {}) => {
    if (!currentId) return
    void run("新一轮讨论", () => api.startDiscussion(currentId, kind, focus, rounds, options).then(() => {}))
  }

  const deleteCurrentSession = () => {
    if (!currentId || !bundle) return
    const hasActiveDiscussion = bundle.session.status === "RUNNING" || bundle.session.status === "PAUSED"
      || (Array.isArray(bundle.discussion_runs) && bundle.discussion_runs.some(run => run.status === "RUNNING"))
    if (hasActiveDiscussion) {
      notify("请先停止或取消正在进行的讨论，再删除议题。", "error")
      return
    }
    const title = bundle.session.title || "当前议题"
    if (!window.confirm(`确定永久删除“${title}”吗？\n\n该议题的讨论记录、报告、证据、模型调用审计和续议记录都会从本机删除，无法恢复。`)) return
    const deletingId = currentId
    void (async () => {
      setLoading(true)
      try {
        await api.remove(deletingId)
        const rows = await api.listSessions()
        setSessions(rows)
        const next = rows[0]?.id ?? null
        setBundle(null)
        setCurrentId(next)
        setTab(next ? (rows[0].status === "RUNNING" ? "chat" : "cockpit") : "cockpit")
        notify("议题及其委员会记录已从本机删除", "ok")
      } catch (error) {
        notify(`删除议题失败：${String(error)}`, "error")
      } finally {
        setLoading(false)
      }
    })()
  }

  return (
    <CouncilErrorBoundary onRetry={() => { setBundle(null); void refreshAll() }}>
    <div className="council-root">
      {/* 侧栏：会话与设置 */}
      <aside className="council-sidebar">
        <div className="px-4 pt-4 pb-3 border-b border-border/60">
          <div className="flex items-center gap-2">
            <span className="council-mark">决</span>
            <div className="min-w-0">
              <p className="text-sm font-semibold leading-tight">AI 决策委员会</p>
              <p className="text-[10px] text-muted-foreground leading-tight mt-0.5">多专家讨论 · 证据审查 · 决策建议</p>
            </div>
          </div>
          <button className="council-primary mt-3" onClick={() => setNewOpen(true)}>
            <Plus className="h-3.5 w-3.5" /> 新建议题
          </button>
        </div>

        <div className="flex-1 overflow-y-auto px-2 py-2">
          {sessions.length === 0 && (
            <p className="px-2 py-6 text-[11px] leading-relaxed text-muted-foreground">
              还没有议题。点「新建议题」用一句话开始，委员会会自动挑选真正不同的分析角度。
            </p>
          )}
          {sessions.map(row => {
            const selected = row.id === currentId
            return (
              <button
                key={row.id}
                onClick={() => { setCurrentId(row.id); setTab(row.status === "RUNNING" ? "chat" : "cockpit") }}
                className={`council-session ${selected ? "is-active" : ""}`}
              >
                <div className="flex items-start justify-between gap-1">
                  <span className="text-[12px] font-medium leading-snug line-clamp-2">{row.title}</span>
                  <StatusDot status={row.status} />
                </div>
                <div className="mt-1 flex items-center gap-1.5 text-[10px] text-muted-foreground">
                  <span>{STATUS_LABEL[row.status] || row.status}</span>
                  <span className="opacity-40">·</span>
                  <span>{timeAgo(row.updated_at)}</span>
                  {row.message_count > 0 && <><span className="opacity-40">·</span><span>{row.message_count} 条</span></>}
                </div>
              </button>
            )
          })}
        </div>

        <div className="border-t border-border/60 p-2 space-y-1">
          <button className="council-ghost" onClick={() => setModelOpen(true)}>
            <span className={`h-1.5 w-1.5 rounded-full ${model?.usable ? "bg-emerald-500" : "bg-amber-500"}`} />
            模型连接状态
          </button>
          <button className="council-ghost" onClick={() => setRolesOpen(true)}>
            <Settings2 className="h-3 w-3" /> 角色设置
          </button>
          <button className="council-ghost" onClick={() => setEvalOpen(true)}>
            <FlaskConical className="h-3 w-3" /> 对照评测
          </button>
          <button className="council-ghost" onClick={() => { void refreshAll() }}>
            <RefreshCw className="h-3 w-3" /> 刷新
          </button>
        </div>
      </aside>

      {/* 主区 */}
      <main className="council-main">
        {!bundle ? (
          <div className="flex h-full items-center justify-center">
            <div className="max-w-sm text-center">
              <p className="text-sm font-medium">还没有选中议题</p>
              <p className="mt-2 text-xs leading-relaxed text-muted-foreground">
                委员会不是聊天机器人：它先立证据，再让不同角度的专家独立提案，互相质询后修订，
                最后由议长给出一份明确首选，供你判断和执行。
              </p>
              <button className="council-primary mx-auto mt-4" onClick={() => setNewOpen(true)}>
                <Plus className="h-3.5 w-3.5" /> 新建议题
              </button>
            </div>
          </div>
        ) : (
          <>
            <header className="council-header">
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-2">
                  <h1 className="truncate text-[15px] font-semibold">{bundle.session.title}</h1>
                  <span className={`council-badge ${statusTone(bundle.session.status)}`}>
                    {STATUS_LABEL[bundle.session.status] || bundle.session.status}
                  </span>
                  {bundle.session.triage && (
                    <span className="council-badge border-border/60 bg-secondary/60 text-muted-foreground">
                      {triageLabel(bundle.session.triage)}
                    </span>
                  )}
                </div>
                <p className="mt-1 truncate text-[11px] text-muted-foreground">
                  {live || bundle.session.progress || bundle.session.failure || "尚未开始"}
                </p>
              </div>
              <div className="flex shrink-0 items-center gap-1.5">
                {(bundle.session.status === "DRAFT" || bundle.session.status === "FAILED"
                  || bundle.session.status === "CANCELLED" || bundle.session.status === "EVAL_DONE") && (
                  <button
                    className="council-primary"
                    disabled={loading}
                    onClick={() => { setTab("chat"); void run("开始讨论", () => api.start(bundle.session.id)) }}
                  >
                    <Play className="h-3 w-3" /> 开始讨论
                  </button>
                )}
                {bundle.session.status === "RUNNING" && (
                  <button className="council-action" disabled={loading} onClick={() => run("暂停", () => api.pause(bundle.session.id))}>
                    <Pause className="h-3 w-3" /> 暂停
                  </button>
                )}
                {bundle.session.status === "PAUSED" && (
                  <button className="council-action" disabled={loading} onClick={() => run("恢复", () => api.resume(bundle.session.id))}>
                    <Play className="h-3 w-3" /> 恢复
                  </button>
                )}
                {(bundle.session.status === "RUNNING" || bundle.session.status === "PAUSED") && (
                  <button
                    className="council-action council-danger"
                    disabled={loading}
                    onClick={() => run("取消", () => api.cancel(bundle.session.id))}
                  >
                    <XCircle className="h-3 w-3" /> 取消
                  </button>
                )}
                {bundle.discussion_runs?.some(item => item.status === "RUNNING") && (
                  <button className="council-action council-danger" disabled={loading}
                    onClick={() => run("停止续议", () => api.cancelDiscussion(bundle.session.id))}>
                    <XCircle className="h-3 w-3" /> 停止续议
                  </button>
                )}
                <button className="council-action" onClick={handleExport}>
                  <Download className="h-3 w-3" /> 导出
                </button>
                <button className="council-action council-danger" disabled={loading} onClick={deleteCurrentSession}>
                  <Trash2 className="h-3 w-3" /> 删除议题
                </button>
              </div>
            </header>

            <StageBar bundle={bundle} stageIndex={stageIndex} />

            <nav className="council-tabs">
              {TABS.map(item => {
                const Icon = item.icon
                return (
                  <button
                    key={item.key}
                    className={`council-tab ${tab === item.key ? "is-active" : ""}`}
                    onClick={() => setTab(item.key)}
                  >
                    <Icon className="h-3.5 w-3.5" />
                    {item.label}
                    {item.key === "evidence" && <span className="council-count">{bundle.evidence.length}</span>}
                    {item.key === "cockpit" && bundle.report && <span className="council-count">v{bundle.report.version}</span>}
                  </button>
                )
              })}
            </nav>

            <div className={`council-body ${tab === "chat" ? "is-chat" : ""}`}>
              {tab === "cockpit" && !bundle.report && (
                <Cockpit
                  bundle={bundle}
                  stageIndex={stageIndex}
                  onGoto={dest => setTab(dest === "report" ? "cockpit" : dest === "audit" ? "evidence" : dest)}
                  onRecheck={(focus, roleId) => run("定向复议", () => api.recheck(bundle.session.id, focus, roleId))}
                  notify={notify}
                />
              )}
              {tab === "cockpit" && bundle.report && (
                <ReportView bundle={bundle}
                  onApprove={payload => run("记录裁决", () => api.approve({ ...payload, session_id: bundle.session.id }))}
                  onExport={handleExport} onStartDiscussion={startDiscussion} notify={notify}
                  onTraceMessage={messageId => { setTraceMessageId(messageId); setTab("chat") }} />
              )}
              {tab === "chat" && (
                <ChatView
                  bundle={bundle}
                  liveDrafts={drafts}
                  focusMessageId={traceMessageId}
                  onStartDiscussion={startDiscussion}
                  onInviteRole={roleId => run("邀请专家", () => api.inviteDiscussionRole(bundle.session.id, roleId))}
                  onSay={(text, options) => run("留言", () => api.say(bundle.session.id, text, options))}
                  onRecheck={(focus, roleId) => run("定向复议", () => api.recheck(bundle.session.id, focus, roleId))}
                  notify={notify}
                />
              )}
              {tab === "evidence" && (
                <div className="space-y-3"><EvidenceView
                  bundle={bundle}
                  onAdd={payload => run("新增证据", async () => { await api.addEvidence({ ...payload, session_id: bundle.session.id }) })}
                  onMark={(id, note) => run("标记已核对", () => api.markEvidence(id, note))}
                  onCalc={(expression, label) => run("本地计算", async () => {
                    const result = await api.calc(bundle.session.id, expression, label)
                    notify(`已验算：${result.result.formatted}（已登记为已验算证据）`, "ok")
                  })}
                  notify={notify}
                /><details className="cv-cockpit-details"><summary>模型调用与过程审计</summary><AuditView bundle={bundle} /></details></div>
              )}
              {tab === "history" && (
                <DualLensView bundle={bundle} notify={notify}
                  onRemoveLens={roleId => run("移出后续讨论", () => api.removeDiscussionLens(bundle.session.id, roleId))} />
              )}
            </div>
          </>
        )}
      </main>

      {toast && (
        <div className={`council-toast ${toast.tone}`} role="status">
          {toast.text}
        </div>
      )}

      <NewSessionDialog
        open={newOpen}
        onClose={() => setNewOpen(false)}
        onCreated={async id => {
          setNewOpen(false)
          await loadSessions()
          setCurrentId(id)
          setTab("cockpit")
          notify("议题已建立，请确认外发内容后开始", "ok")
        }}
        notify={notify}
      />
      <RolesDialog open={rolesOpen} onClose={() => setRolesOpen(false)} notify={notify} />
      <EvalDialog open={evalOpen} onClose={() => setEvalOpen(false)} notify={notify} />
      <ModelDialog open={modelOpen} status={model} onClose={() => setModelOpen(false)} onRefresh={() => api.modelStatus().then(setModel).catch(() => {})} />
    </div>
    </CouncilErrorBoundary>
  )
}

function StatusDot({ status }: { status: string }) {
  const tone =
    status === "AWAIT_HUMAN" ? "bg-amber-500"
      : status === "RUNNING" ? "bg-emerald-500 animate-pulse"
        : status === "FAILED" ? "bg-rose-500"
          : status === "APPROVED" || status === "APPROVED_WITH_EDITS" ? "bg-emerald-600"
            : status === "CANCELLED" ? "bg-stone-400"
              : "bg-muted-foreground/40"
  return <span className={`mt-1 h-1.5 w-1.5 shrink-0 rounded-full ${tone}`} />
}

function statusTone(status: string): string {
  switch (status) {
    case "AWAIT_HUMAN": return "border-amber-200 bg-amber-50 text-amber-800"
    case "RUNNING": return "border-emerald-200 bg-emerald-50 text-emerald-800"
    case "APPROVED": case "APPROVED_WITH_EDITS": return "border-emerald-200 bg-emerald-50 text-emerald-800"
    case "FAILED": case "REJECTED": return "border-rose-200 bg-rose-50 text-rose-800"
    case "PAUSED": return "border-sky-200 bg-sky-50 text-sky-800"
    default: return "border-border/60 bg-secondary/60 text-muted-foreground"
  }
}

function triageLabel(triage: string): string {
  const map: Record<string, string> = {
    SIMPLE: "简单问答",
    DATA_CHECK: "数据核查",
    COUNCIL: "多专家会诊",
    MAJOR: "重大决策",
    EVAL: "评测",
  }
  return map[triage] || triage
}

const READING_STAGES = ["理解议题", "专家提案", "交叉讨论", "修订方案", "主席定稿"]
function readerStage(bundle: Bundle, stageIndex: number) {
  if (stageIndex >= STAGES.length) return 5
  const stage = bundle.session.stage
  if (["CREATED", "TRIAGE", "EVIDENCE_PREP"].includes(stage)) return 0
  if (stage === "INDEPENDENT_PROPOSALS") return 1
  if (["AUDIT", "TARGETED_CHALLENGE", "DISCUSSION"].includes(stage) || bundle.discussion_runs?.some(run => run.status === "RUNNING")) return 2
  if (stage === "REVISE") return 3
  if (["SYNTHESIZE", "REPORT_REVIEW", "AWAIT_HUMAN", "DONE"].includes(stage)) return 4
  return Math.max(0, Math.min(4, Math.floor(stageIndex / 2)))
}
function StageBar({ bundle, stageIndex }: { bundle: Bundle; stageIndex: number }) {
  const current = readerStage(bundle, stageIndex)
  const proposalCount = bundle.plans?.length || 0
  const turnCount = bundle.messages.filter(message => message.kind === "discussion_turn").length
  const activeDetail = current === 0 ? `${bundle.evidence.length} 条证据待核对`
    : current === 1 ? `已形成 ${proposalCount} 份候选方案`
      : current === 2 ? `已保存 ${turnCount} 条专家发言`
        : current === 3 ? `${bundle.reviews.length} 条审查记录参与修订`
          : bundle.report ? `已生成第 ${bundle.report.version} 版结论` : "正在汇总真实发言"
  return (
    <div className="council-stagebar council-reader-stagebar" aria-label={`会议进度：${READING_STAGES[Math.min(current, 4)]}，${activeDetail}`}>
      <div className="council-reader-stage-track" aria-hidden="true"><span style={{ width: `${Math.min(100, (current / (READING_STAGES.length - 1)) * 100)}%` }} /></div>
      <div className="council-reader-stage-list">{READING_STAGES.map((label, index) => {
        const done = index < current || current >= READING_STAGES.length
        const active = index === Math.min(current, READING_STAGES.length - 1)
        return <div key={label} className={`council-stage ${done ? "is-done" : ""} ${active ? "is-active" : ""}`}>
          <span className="council-stage-dot">{done ? "✓" : index + 1}</span><span className="council-stage-label">{label}</span>
          {index < READING_STAGES.length - 1 && <ChevronRight className="council-stage-arrow" />}
        </div>
      })}</div>
      <p className="council-reader-stage-detail" aria-live="polite">{activeDetail}</p>
      {bundle.session.status === "AWAIT_HUMAN" && <span className="council-stage-gate">旧版议题等待裁决</span>}
    </div>
  )
}
