import { invoke } from "@tauri-apps/api/core"

// ── 与 Rust 命令一一对应的轻封装。所有数据都在本地 SQLite，
//    这里的调用不会把内容发到除模型接口以外的任何地方。

export type Stage =
  | "CREATED" | "TRIAGE" | "EVIDENCE_PREP" | "INDEPENDENT_PROPOSALS"
  | "AUDIT" | "TARGETED_CHALLENGE" | "REVISE" | "SYNTHESIZE"
  | "REPORT_REVIEW" | "AWAIT_HUMAN" | "DONE"

export const STAGES: { key: Stage; label: string }[] = [
  { key: "CREATED", label: "建立议题" },
  { key: "TRIAGE", label: "议题分诊" },
  { key: "EVIDENCE_PREP", label: "证据准备" },
  { key: "INDEPENDENT_PROPOSALS", label: "独立提案" },
  { key: "AUDIT", label: "独立审查" },
  { key: "TARGETED_CHALLENGE", label: "定向质询" },
  { key: "REVISE", label: "方案修订" },
  { key: "SYNTHESIZE", label: "综合决策" },
  { key: "REPORT_REVIEW", label: "报告复核" },
  { key: "AWAIT_HUMAN", label: "人工裁决" },
]

export const STATUS_LABEL: Record<string, string> = {
  DRAFT: "待启动",
  RUNNING: "讨论中",
  PAUSED: "已暂停",
  AWAIT_HUMAN: "待你裁决",
  APPROVED: "已批准",
  APPROVED_WITH_EDITS: "修改后批准",
  NEEDS_EVIDENCE: "要求补证",
  PILOT_FIRST: "先试点",
  DEFERRED: "暂缓",
  REJECTED: "已驳回",
  CANCELLED: "已取消",
  FAILED: "已中止",
  EVAL_DONE: "评测完成",
}

export type SessionRow = {
  id: string
  title: string
  status: string
  stage: string
  triage: string | null
  progress: string | null
  failure: string | null
  paused: number
  created_at: number
  updated_at: number
  message_count: number
  evidence_count: number
  report_version: number | null
}

export type Evidence = {
  id: string
  kind: string
  title: string
  content: string | null
  source: string | null
  source_date: string | null
  url: string | null
  hash: string | null
  status: string
  limitations: string | null
  created_by: string
  created_at: number
}

export type Plan = {
  id: string
  plan_key: string
  version: number
  angle: string | null
  title: string | null
  summary: string | null
  body: Record<string, any>
  change_reason: string | null
  role_id: string | null
  model: string | null
  created_at: number
}

export type Message = {
  id: string
  seq: number
  role_id: string | null
  role_name: string | null
  phase: string
  kind: string
  content: string
  model: string | null
  meta: any
  created_at: number
}

export type Bundle = {
  session: SessionRow & { issue_text: string; entry_mode: string; cancelled: number }
  contract: any
  messages: Message[]
  plans: Plan[]
  evidence: Evidence[]
  evidence_summary: { total: number; verified: number; unverified: number; conflicted: number; note: string }
  disputes: any[]
  reviews: any[]
  report: { id: string; version: number; content: any; markdown: string; status: string; created_at: number } | null
  approvals: any[]
  api_calls: any[]
  role_snapshot: any
  consent: boolean
  stages: Stage[]
}

export type Role = {
  id: string
  kind: string
  name: string
  duty: string
  capability: string | null
  phases: string | null
  enabled: number
  system_prompt: string
  prompt_version: string
  model_override: string | null
  builtin: number
}

export type ModelStatus = {
  provider?: string
  usable?: boolean
  message?: string
  key_ok?: boolean
  quota_exhausted?: boolean
  checked?: boolean
  usage?: number
  limit?: number
  routes?: string[]
  active_model?: string
  error?: string
  data_policy?: string
  paid_guard?: string
}

export const api = {
  modelStatus: () => invoke<ModelStatus>("dc_model_status"),
  listRoles: () => invoke<Role[]>("dc_list_roles"),
  saveRole: (payload: Record<string, any>) => invoke<void>("dc_save_role", { payload }),
  deleteRole: (id: string) => invoke<void>("dc_delete_role", { id }),
  listSessions: () => invoke<SessionRow[]>("dc_list_sessions"),
  createSession: (payload: Record<string, any>) => invoke<string>("dc_create_session", { payload }),
  getSession: (sessionId: string) => invoke<Bundle>("dc_get_session", { sessionId }),
  setConsent: (sessionId: string, consent: boolean) => invoke<void>("dc_set_consent", { sessionId, consent }),
  start: (sessionId: string) => invoke<void>("dc_start", { sessionId }),
  pause: (sessionId: string) => invoke<void>("dc_pause", { sessionId }),
  resume: (sessionId: string) => invoke<void>("dc_resume", { sessionId }),
  cancel: (sessionId: string) => invoke<void>("dc_cancel", { sessionId }),
  remove: (sessionId: string) => invoke<void>("dc_delete_session", { sessionId }),
  say: (sessionId: string, text: string) => invoke<void>("dc_user_message", { sessionId, text }),
  addEvidence: (payload: Record<string, any>) => invoke<string>("dc_add_evidence", { payload }),
  markEvidence: (evidenceId: string, note: string) => invoke<void>("dc_mark_evidence", { evidenceId, note }),
  calc: (sessionId: string, expression: string, label: string) =>
    invoke<{ evidence_id: string; result: any }>("dc_calc", { sessionId, expression, label }),
  recheck: (sessionId: string, focus: string, roleId: string) =>
    invoke<void>("dc_request_recheck", { sessionId, focus, roleId }),
  approve: (payload: Record<string, any>) => invoke<void>("dc_submit_approval", { payload }),
  updateContract: (sessionId: string, payload: Record<string, any>) =>
    invoke<void>("dc_update_contract", { sessionId, payload }),
  exportMarkdown: (sessionId: string) => invoke<string>("dc_export_markdown", { sessionId }),
  evalCases: () => invoke<any[]>("dc_eval_cases"),
  evalRun: (caseId: string, mode: string) => invoke<void>("dc_eval_run", { caseId, mode }),
  evalResults: () => invoke<any[]>("dc_eval_results"),
}

export function timeAgo(seconds: number): string {
  const diff = Math.max(0, Math.floor(Date.now() / 1000) - seconds)
  if (diff < 60) return "刚刚"
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`
  if (diff < 86400 * 7) return `${Math.floor(diff / 86400)} 天前`
  return new Date(seconds * 1000).toLocaleDateString("zh-CN")
}

export function clock(seconds: number): string {
  const d = new Date(seconds * 1000)
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`
}

export const ROLE_TONE: Record<string, string> = {
  orchestrator: "bg-slate-500",
  leader: "bg-[var(--primary)]",
  planner_a: "bg-teal-600",
  planner_b: "bg-cyan-600",
  auditor: "bg-amber-600",
  devil: "bg-rose-600",
  evidence_reviewer: "bg-indigo-600",
  reporter: "bg-stone-500",
  report_reviewer: "bg-emerald-600",
  finance_tax: "bg-emerald-700",
  tech_arch: "bg-sky-700",
  cost_benefit: "bg-orange-600",
  legal: "bg-violet-700",
  business: "bg-fuchsia-700",
  supply_market: "bg-lime-700",
  user: "bg-[var(--foreground)]",
  system: "bg-muted-foreground",
}

export const STATUS_TONE: Record<string, string> = {
  SOURCE_PRESENT: "bg-sky-100 text-sky-800 border-sky-200",
  SOURCE_CHECKED: "bg-emerald-100 text-emerald-800 border-emerald-200",
  CALC_VERIFIED: "bg-emerald-100 text-emerald-800 border-emerald-200",
  USER_ASSERTED: "bg-stone-100 text-stone-700 border-stone-200",
  INFERRED: "bg-violet-100 text-violet-800 border-violet-200",
  UNVERIFIED: "bg-amber-100 text-amber-900 border-amber-200",
  CONFLICTED: "bg-rose-100 text-rose-800 border-rose-200",
}

export const STATUS_TEXT: Record<string, string> = {
  SOURCE_PRESENT: "已取得",
  SOURCE_CHECKED: "来源已核对",
  CALC_VERIFIED: "计算已验算",
  USER_ASSERTED: "用户自述",
  INFERRED: "AI 推论",
  UNVERIFIED: "未核验",
  CONFLICTED: "资料冲突",
}

export const KIND_LABEL: Record<string, string> = {
  triage: "分诊",
  evidence_pack: "证据包",
  proposal: "独立提案",
  review: "审查意见",
  failure_mode: "失效条件",
  challenge: "质询回应",
  revision: "方案修订",
  synthesis: "综合结论",
  report_review: "报告复核",
  repair: "复核修正",
  recheck: "定向复议",
  user_message: "你的补充",
  recheck_request: "复议要求",
  error: "中止",
  notice: "系统提示",
}
