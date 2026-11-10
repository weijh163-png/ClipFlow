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
]

export const STATUS_LABEL: Record<string, string> = {
  DRAFT: "待启动",
  RUNNING: "讨论中",
  PAUSED: "已暂停",
  COMPLETED: "报告已生成",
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
  reports: { id: string; version: number; content: any; markdown: string; status: string; created_at: number }[]
  discussion_runs: { id: string; kind: string; status: string; rounds: number; source_version: number; output_version: number | null; error: string | null; started_at: number; finished_at: number | null }[]
  discussion_participants: { role_id: string; active: number; joined_at: number; left_at: number | null }[]
  discussion_run_participants: { run_id: string; role_id: string; status: string; last_error: string | null; updated_at: number }[]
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
  dispatch_mode: "AUTO" | "MANUAL"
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

/** 免费端点实测结果：哪些端点真的能调通。 */
export type ModelProbe = {
  verified: string[]
  assigned: string[]
  from_cache: boolean
  probes: { model: string; ok: boolean; detail: string }[]
  note: string
}

/** 外发预览：将要交给免费模型的内容。 */
export type OutboundPreview = {
  session_id: string
  provider: string
  evidence_count: number
  total_chars: number
  redacted_chars: number
  redaction_notes: string[]
  items: {
    id: string
    title: string
    kind: string
    status: string
    status_label: string
    source: string
    source_date: string
    locality: string | null
    effective_date: string | null
    applies_to: string | null
    hash: string | null
    limitations: string
    chars: number
    preview: string
    redactions: string[]
  }[]
  history: {
    stage: string
    provider: string
    model: string
    excerpt_count: number
    redacted_chars: number
    total_chars: number
    redaction_note: string
    created_at: number
  }[]
  consent_hint: string
}

/** 搜索能力：明确告知能否联网，以及不能联网时的替代路径。 */
export type SearchCapability = {
  available: boolean
  provider: string
  note: string
  fallback: string | null
}

/** 真实进度详情（V6.1 P0-3）：全部来自 `dc_api_calls` 实际调用记录。 */
export type ProgressDetail = {
  current_role: string
  current_model: string
  current_phase: string
  done_stages: number
  total_stages: number
  total_calls: number
  failed_calls: number
  retry_calls: number
  last_status: string
  stages: { phase: string; calls: number; failed: number; done: boolean }[]
}


// ── 「历史抉择镜鉴」V6.2 ──────────────────────────────────────

export type HistoryMode = "auto" | "on" | "off"

/** 历史案例卡：对应口径 §4 的 30 个字段。 */
export type HistoryCase = {
  case_id: string
  title: string
  work_title: string
  /** V6.8 正典范围：shiji_tongjian（两书史料候选）/ extended（扩展候选）/ 空（旧库未标注） */
  canon_scope?: string
  volume_or_chapter: string
  characters: string
  event_period: string
  source_url: string
  edition_note: string
  exact_quote: string
  quote_location: string
  retrieval_time: string
  quote_verification_state: string
  historical_context: string
  information_available_at_decision_time: string
  objectives: string
  options_documented: string
  options_inferred: string
  actual_choice: string
  stated_reasons: string
  observed_outcome: string
  explicit_costs: string
  inferred_hidden_costs: string
  alternative_counterfactuals: string
  mechanism_similarity: string
  material_differences: string
  transferable_lessons: string
  warnings: string
  confidence_notes: string
  references: unknown[]
  _field_kinds?: Record<string, string>
  _conflict_note?: string
  conflict_note?: string
  sources_count?: number
  review_note?: string
}

export type HistoryState = {
  session_id: string
  mode: HistoryMode
  last_decision: {
    enabled: boolean
    reason: string
    category: string
    origin: string
    issue_digest: string
    decided_at: number
  } | null
}

export type HistoryResult = {
  enabled: boolean
  mode?: HistoryMode
  reason: string
  category?: string
  origin?: string
  kernel?: Record<string, unknown>
  cases: HistoryCase[]
  verifications: {
    state: string
    source_url: string
    quote_location: string
    retrieval_time: string
    edition_note: string
    snippet_hash: string
    detail: string
    conflict_note: string
  }[]
  degraded: boolean
  degraded_reason?: string
}

export const api = {
  // 「历史抉择镜鉴」V6.2
  historyState: (sessionId: string) => invoke<HistoryState>("dc_history_state", { sessionId }),
  historySetMode: (sessionId: string, mode: HistoryMode) =>
    invoke<HistoryState>("dc_history_set_mode", { sessionId, mode }),
  historyRun: (sessionId: string, issue: string) =>
    invoke<HistoryResult>("dc_history_run", { sessionId, issue }),
  historyCases: (sessionId: string) =>
    invoke<{ cases: HistoryCase[] }>("dc_history_cases", { sessionId }),
  historyReverify: (sessionId: string, caseId: string) =>
    invoke<{
      case_id: string
      state: string
      source_url: string
      quote_location: string
      retrieval_time: string
      edition_note: string
      snippet_hash: string
      detail: string
      conflict_note: string
    }>("dc_history_reverify", { sessionId, caseId }),
  historyCache: (action: "stats" | "clear", sessionId?: string) =>
    invoke<{ total?: number; expired?: number; ttl_days?: number; removed?: number }>(
      "dc_history_cache",
      { action, sessionId },
    ),
  /** 委员会审查历史案例（证据核验官 → 监察官/质疑官 → 议长结论）。 */
  historyReview: (sessionId: string, issue: string) =>
    invoke<{
      reviewed: number
      cases: { case_id: string; title: string; quote_verification_state: string; review_note: string }[]
      verdicts: { case_id: string; verdict: string; severity: string; issue: string; detail: string }[]
      notes: string
    }>("dc_history_review", { sessionId, issue }),
  modelStatus: () => invoke<ModelStatus>("dc_model_status"),
  getPreferences: () => invoke<Record<string, string>>("dc_get_preferences"),
  setPreference: (key: string, value: string) => invoke<void>("dc_set_preference", { key, value }),
  listRoles: () => invoke<Role[]>("dc_list_roles"),
  saveRole: (payload: Record<string, any>) => invoke<void>("dc_save_role", { payload }),
  deleteRole: (id: string) => invoke<void>("dc_delete_role", { id }),
  listSessions: () => invoke<SessionRow[]>("dc_list_sessions"),
  createSession: (payload: Record<string, any>) => invoke<string>("dc_create_session", { payload }),
  getSession: (sessionId: string) => invoke<Bundle>("dc_get_session", { sessionId }),
  setConsent: (sessionId: string, consent: boolean) => invoke<void>("dc_set_consent", { sessionId, consent }),
  start: (sessionId: string) => invoke<void>("dc_start", { sessionId }),
  startDiscussion: (sessionId: string, kind: "EXPERT_CONTINUE" | "LENS_HANDOFF" | "JOINT_GROUP", focus: string, rounds: number,
    options: { replyToMessageId?: string; targetRoleId?: string } = {}) =>
    invoke<string>("dc_start_discussion", { sessionId, kind, focus, rounds,
      replyToMessageId: options.replyToMessageId || null, targetRoleId: options.targetRoleId || null }),
  inviteDiscussionRole: (sessionId: string, roleId: string) => invoke<void>("dc_invite_discussion_role", { sessionId, roleId }),
  removeDiscussionLens: (sessionId: string, roleId: string) => invoke<void>("dc_remove_discussion_lens", { sessionId, roleId }),
  cancelDiscussion: (sessionId: string) => invoke<void>("dc_cancel_discussion", { sessionId }),
  pause: (sessionId: string) => invoke<void>("dc_pause", { sessionId }),
  resume: (sessionId: string) => invoke<void>("dc_resume", { sessionId }),
  cancel: (sessionId: string) => invoke<void>("dc_cancel", { sessionId }),
  remove: (sessionId: string) => invoke<void>("dc_delete_session", { sessionId }),
  say: (sessionId: string, text: string, options: { replyToMessageId?: string; targetRoleId?: string } = {}) =>
    invoke<void>("dc_user_message_with_target", { sessionId, text,
      replyToMessageId: options.replyToMessageId || null, targetRoleId: options.targetRoleId || null }),
  addEvidence: (payload: Record<string, any>) => invoke<string>("dc_add_evidence", { payload }),
  markEvidence: (evidenceId: string, note: string) => invoke<void>("dc_mark_evidence", { evidenceId, note }),
  calc: (sessionId: string, expression: string, label: string) =>
    invoke<{ evidence_id: string; result: any }>("dc_calc", { sessionId, expression, label }),
  recheck: (sessionId: string, focus: string, roleId: string) =>
    invoke<void>("dc_request_recheck", { sessionId, focus, roleId }),

  // ── V6.8 双镜鉴 ──
  setDecisionMode: (sessionId: string, mode: string) =>
    invoke<string>("dc_set_decision_mode", { sessionId, mode }),
  decisionModes: (sessionId: string) =>
    invoke<{ current: string; options: { id: string; name: string; desc: string }[] }>(
      "dc_decision_modes", { sessionId }),
  skillSources: () =>
    invoke<{ total: number; items: any[] }>("dc_skill_sources"),
  lensRuns: (sessionId: string) =>
    invoke<{ total: number; runs: any[] }>("dc_list_lens_runs", { sessionId }),
  approve: (payload: Record<string, any>) => invoke<void>("dc_submit_approval", { payload }),
  updateContract: (sessionId: string, payload: Record<string, any>) =>
    invoke<void>("dc_update_contract", { sessionId, payload }),
  exportMarkdown: (sessionId: string) => invoke<string>("dc_export_markdown", { sessionId }),
  evalCases: () => invoke<any[]>("dc_eval_cases"),
  evalRun: (caseId: string, mode: string) => invoke<void>("dc_eval_run", { caseId, mode }),
  evalResults: () => invoke<any[]>("dc_eval_results"),
  probeModels: (refresh: boolean) => invoke<ModelProbe>("dc_probe_models", { refresh }),
  previewOutbound: (sessionId: string) => invoke<OutboundPreview>("dc_preview_outbound", { sessionId }),
  qualityGates: (sessionId: string) => invoke<any[]>("dc_quality_gates", { sessionId }),
  progressDetail: (sessionId: string) => invoke<ProgressDetail>("dc_progress_detail", { sessionId }),
  searchCapability: () => invoke<SearchCapability>("dc_search_capability"),
  addPastedSource: (payload: Record<string, any>) => invoke<string>("dc_add_pasted_source", { payload }),
  readSheet: (path: string, maxRows: number) => invoke<any>("dc_read_sheet", { path, maxRows }),
  locateInSheet: (evidenceId: string, needle: string) => invoke<any>("dc_locate_in_sheet", { evidenceId, needle }),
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
  practice_strategy_advisor: "bg-sky-700",
  historical_decision_researcher: "bg-indigo-700",
  chair: "bg-[var(--primary)]",
  first_principles_analyst: "bg-sky-700",
  steelman_debate_expert: "bg-amber-700",
  minimum_experiment_designer: "bg-emerald-700",
  cross_domain_innovation_advisor: "bg-fuchsia-700",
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
