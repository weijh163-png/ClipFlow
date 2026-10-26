import { useMemo, useState } from "react"
import { Beaker, CheckCheck, Download, FileWarning, Gavel, RotateCcw, ThumbsDown, TimerOff } from "lucide-react"
import { STATUS_TEXT, STATUS_TONE, type Bundle } from "./api"

type Props = {
  bundle: Bundle
  onApprove: (payload: Record<string, any>) => void
  onExport: () => void
  notify: (text: string, tone?: "info" | "error" | "ok") => void
}

type Action = { key: string; label: string; icon: typeof CheckCheck; hint: string; primary?: boolean }

const ACTIONS: Action[] = [
  { key: "APPROVED", label: "批准", icon: CheckCheck, hint: "按报告执行", primary: true },
  { key: "APPROVED_WITH_EDITS", label: "修改后批准", icon: FileWarning, hint: "提交你改过的正文" },
  { key: "NEEDS_EVIDENCE", label: "要求补证", icon: Gavel, hint: "先去核实关键事实" },
  { key: "PILOT_FIRST", label: "先试点", icon: Beaker, hint: "小范围验证再放大" },
  { key: "DEFERRED", label: "暂缓", icon: TimerOff, hint: "暂不决策" },
  { key: "REJECTED", label: "驳回", icon: ThumbsDown, hint: "必须写原因" },
]

export function ReportView({ bundle, onApprove, onExport, notify }: Props) {
  const report = bundle.report
  const payload = report?.content || {}
  const rec = payload.recommendation || {}
  const [comment, setComment] = useState("")
  const [edited, setEdited] = useState("")
  const [mode, setMode] = useState<null | string>(null)
  const [showRaw, setShowRaw] = useState(false)
  // V6.8 第十二章：简明 / 标准 / 完整三档阅读，默认标准。
  const [level, setLevel] = useState<"brief" | "standard" | "full">("standard")
  const detailed = level !== "brief"
  const full = level === "full"

  const status = bundle.session.status
  const decided = ["APPROVED", "APPROVED_WITH_EDITS", "REJECTED", "NEEDS_EVIDENCE", "PILOT_FIRST", "DEFERRED"].includes(status)
  // V6.8 第十一章：报告生成即发布，不再挂在「待人工审批」上。
  // 标旗仍然要认：PUBLISHED_AUTO_FLAGGED = 复核提了 HIGH 或闸门抓到问题；
  // DRAFT_FLAGGED 是旧库里遗留的状态，同样不能当成通过。
  const flagged = report?.status === "PUBLISHED_AUTO_FLAGGED"
    || report?.status === "DRAFT_PENDING_HUMAN_REVIEW_FLAGGED"
    || report?.status === "DRAFT_FLAGGED"

  const steps: any[] = Array.isArray(rec.steps) ? rec.steps : []
  const evidenceItems: any[] = Array.isArray(payload.evidence?.items) ? payload.evidence.items : []
  const reviews: any[] = Array.isArray(payload.reviews) ? payload.reviews : []
  const disputes: any[] = Array.isArray(payload.disputes) ? payload.disputes : []
  const plans: any[] = Array.isArray(payload.plans) ? payload.plans : []
  const approvals: any[] = Array.isArray(bundle.approvals) ? bundle.approvals : []

  const checklist = useMemo(() => {
    const items = [
      { label: "原目标覆盖", ok: Boolean(payload.contract?.goal || bundle.contract?.goal) },
      { label: "证据映射", ok: evidenceItems.length > 0 },
      { label: "可执行步骤", ok: steps.length > 0 },
      { label: "保留反对意见", ok: Boolean(payload.dissent?.text) },
      { label: "条件与失效边界", ok: (payload.failure_conditions?.length || 0) > 0 },
      // 标旗状态一律不算"复核通过"——闸门拦截或复核提了 HIGH 都不是通过。
      { label: "独立复核通过", ok: report?.status === "PUBLISHED_AUTO" || report?.status === "DRAFT_PENDING_HUMAN_REVIEW" },
    ]
    return items
  }, [payload, evidenceItems.length, steps.length, report?.status, bundle.contract])

  if (!report) {
    return <p className="cv-sub cv-muted">还没有报告。</p>
  }

  const submit = (action: string) => {
    if (action === "APPROVED_WITH_EDITS" && !edited.trim()) {
      notify("修改后批准需要先提交修改后的正文", "error")
      return
    }
    if (action === "REJECTED" && !comment.trim()) {
      notify("驳回必须写明原因", "error")
      return
    }
    onApprove({ action, comment: comment.trim(), edited_report: action === "APPROVED_WITH_EDITS" ? edited : "" })
    setMode(null)
    setComment("")
  }

  const lens = payload.lens || null

  return (
    <div className="space-y-3 cv-report">
      <div className="flex items-center justify-between gap-2">
        <div className="flex gap-1">
          {([["brief", "简明"], ["standard", "标准"], ["full", "完整"]] as const).map(([key, label]) => (
            <button
              key={key}
              className={`cv-btn ${level === key ? "cv-btn-primary" : ""}`}
              onClick={() => setLevel(key)}
              title={key === "brief" ? "只看结论、步骤和下一步" : key === "standard" ? "结论 + 依据 + 风险 + 证据" : "全部章节，含逐字记录与原文"}
            >
              {label}
            </button>
          ))}
        </div>
        <span className="cv-sub cv-muted">
          {level === "brief" ? "只看要做什么" : level === "standard" ? "结论与依据" : "逐字记录全展开"}
        </span>
      </div>

      {flagged && (
        <div className="cv-card" style={{ borderColor: "color-mix(in oklab, var(--warning) 50%, var(--border))", background: "color-mix(in oklab, var(--warning) 8%, var(--card))" }}>
          <p className="cv-h mb-0" style={{ color: "color-mix(in oklab, var(--warning) 75%, var(--foreground))" }}>
            <FileWarning className="h-3 w-3" /> 这份报告没有通过独立复核
          </p>
          <p className="cv-sub">
            报告审核官给出了高危缺陷，或复核本身没跑完。内容仍然可读，但请把下面的「复核记录」当成必读项，
            不要直接按首屏建议执行。
          </p>
        </div>
      )}

      <div className="cv-card is-focus">
        <div className="flex items-start justify-between gap-3">
          <div className="min-w-0">
            <p className="cv-eyebrow">报告 v{report.version} · {report.status === "PUBLISHED_AUTO" ? "已生成，可直接查看" : report.status === "PUBLISHED_AUTO_FLAGGED" ? "已生成但有标旗，请先看复核记录" : report.status}</p>
            <p className="cv-title">{rec.title || "未命名方案"}</p>
          </div>
          <div className="flex shrink-0 gap-1.5">
            <span className="council-badge border-border/60 bg-secondary/60 text-muted-foreground">置信度 {rec.confidence || "未标注"}</span>
            <button className="cv-btn" onClick={onExport}><Download className="h-3 w-3" /> 导出</button>
          </div>
        </div>
        <p className="cv-sub">{rec.summary}</p>

        {/* 双镜鉴复议后的最终建议：用户的第一屏必须看到统一结论 */}
        {lens?.final_recommendation && (
          <div className="mt-2 border-t border-border/60 pt-2">
            <p className="cv-h mb-0.5">双镜鉴复议后的最终建议</p>
            <p className="whitespace-pre-wrap text-[11.5px] leading-relaxed">{lens.final_recommendation}</p>
            {lens.changed === false && lens.keep_reason && (
              <p className="mt-1 text-[10.5px] leading-relaxed text-muted-foreground">维持原方案：{lens.keep_reason}</p>
            )}
            {lens.changed === true && (
              <p className="mt-1 text-[10.5px] leading-relaxed text-muted-foreground">
                与原专家方案有实质修改，原方案保留在本报告下方与前一版本中。
              </p>
            )}
          </div>
        )}

        <div className="mt-3 grid grid-cols-6 gap-1.5 border-t border-border/60 pt-2.5">
          {checklist.map(item => (
            <div key={item.label} className={`rounded-md border px-1.5 py-1 text-[9.5px] leading-tight ${item.ok ? "border-emerald-200 bg-emerald-50 text-emerald-800" : "border-amber-200 bg-amber-50 text-amber-900"}`}>
              {item.ok ? "✓" : "!"} {item.label}
            </div>
          ))}
        </div>
      </div>

      {detailed && (<>
      <div className="cv-grid2">
        <div className="cv-card">
          <p className="cv-h">执行步骤</p>
          {steps.length === 0 ? <p className="cv-sub cv-muted">未给出步骤</p> : (
            <ol className="ml-4 list-decimal space-y-1">
              {steps.map((step, index) => (
                <li key={index} className="text-[11.5px] leading-relaxed">
                  {step.action}
                  <span className="text-muted-foreground">（{step.owner || "—"}；完成判据：{step.checkpoint || "—"}）</span>
                </li>
              ))}
            </ol>
          )}
        </div>
        <div className="cv-card">
          <p className="cv-h">前提与失效边界</p>
          <ListBlock title="前提" items={rec.conditions} />
          <ListBlock title="预警阈值" items={rec.warning_thresholds} />
          <ListBlock title="失效条件" items={payload.failure_conditions} />
        </div>
      </div>

      <div className="cv-card">
        <p className="cv-h"><Gavel className="h-3 w-3" /> 最强反对意见</p>
        {payload.dissent?.text ? (
          <div className="cv-quote">
            {payload.dissent.text}
            <div className="mt-1 text-[10.5px] text-muted-foreground">
              —— {payload.dissent.held_by || "未标注"}{payload.dissent.valid_when ? `；成立条件：${payload.dissent.valid_when}` : ""}
            </div>
          </div>
        ) : <p className="cv-sub cv-muted">本轮未保留实质反对意见。</p>}
      </div>

      <div className="cv-card">
        <p className="cv-h">证据清单（{evidenceItems.length}）</p>
        <p className="mb-1.5 text-[10px] leading-relaxed text-muted-foreground">
          {payload.evidence?.summary?.note || "本模块未配置联网检索。"}
        </p>
        <table className="cv-table">
          <thead><tr><th style={{ width: 74 }}>编号</th><th>内容</th><th style={{ width: 88 }}>状态</th><th style={{ width: 120 }}>来源</th></tr></thead>
          <tbody>
            {evidenceItems.map(item => (
              <tr key={item.id}>
                <td className="cv-mono">{item.id}</td>
                <td>{item.title}</td>
                <td><span className={`council-badge ${STATUS_TONE[item.status] || ""}`}>{STATUS_TEXT[item.status] || item.status}</span></td>
                <td className="cv-muted">{item.source || "未标注"}</td>
              </tr>
            ))}
            {evidenceItems.length === 0 && <tr><td colSpan={4} className="cv-muted">本场没有登记证据，结论应视为假设</td></tr>}
          </tbody>
        </table>
      </div>

      <div className="cv-grid2">
        <div className="cv-card">
          <p className="cv-h">候选方案与修订</p>
          {plans.length === 0 && <p className="cv-sub cv-muted">无</p>}
          {plans.map(plan => (
            <div key={`${plan.plan_key}`} className="border-b border-dashed border-border/50 py-1.5 last:border-0">
              <p className="text-[11.5px] font-medium">{plan.plan_key} · {plan.title} <span className="cv-chip">v{plan.version}</span></p>
              <p className="text-[10.5px] leading-relaxed text-muted-foreground">{plan.summary}</p>
              {plan.change_reason && <p className="mt-0.5 text-[10px] leading-relaxed text-muted-foreground/80">修订：{String(plan.change_reason).replace(/\n/g, "；")}</p>}
            </div>
          ))}
        </div>
        <div className="cv-card">
          <p className="cv-h">争议与裁决</p>
          {disputes.length === 0 && <p className="cv-sub cv-muted">无</p>}
          {disputes.map((dispute, index) => (
            <div key={index} className="border-b border-dashed border-border/50 py-1.5 last:border-0">
              <p className="text-[11.5px] font-medium">{dispute.topic}</p>
              <p className="text-[10px] text-muted-foreground">状态：{dispute.status}</p>
              {dispute.resolution && <p className="text-[10.5px] leading-relaxed text-muted-foreground">{dispute.resolution}</p>}
            </div>
          ))}
        </div>
      </div>

      {lens && (
        <div className="cv-card">
          <p className="cv-h">双镜鉴复议过程（{lens.mode === "DUAL_LENS_ONLY" ? "双镜鉴独立决策" : lens.mode === "EXPERT_PLUS_DUAL_REVIEW" ? "专家 + 双镜鉴复议" : lens.mode}）</p>
          {lens.partial && (
            <p className="mb-1.5 rounded-md border border-amber-200 bg-amber-50 px-2 py-1 text-[10.5px] leading-relaxed text-amber-900">
              本次有辅助环节没跑完，以下是部分完成的结果；已拿到的部分照常可用，未跑完的在下面如实列出。
            </p>
          )}
          <LensSkillList lens={lens} role="practice_strategy_advisor" label="毛选方法论视角本次用到的方法" />
          <LensSkillList lens={lens} role="historical_decision_researcher" label="历史抉择视角本次用到的方法" />
          <LensRoundsTable lens={lens} />
          {Array.isArray(lens.failures) && lens.failures.length > 0 && (
            <div className="mt-2">
              <p className="text-[10px] text-muted-foreground">未跑完的环节</p>
              <ul className="space-y-0.5">
                {lens.failures.map((f: string, i: number) => <li key={i} className="text-[11px] leading-relaxed text-muted-foreground">· {f}</li>)}
              </ul>
            </div>
          )}
        </div>
      )}
      </>)}

      {full && (<>
      <div className="cv-card">
        <p className="cv-h">审查与复核记录（{reviews.length}）</p>
        {reviews.length === 0 && <p className="cv-sub cv-muted">本轮没有审查记录 —— 缺少交叉质询，可靠性应打折。</p>}
        {reviews.map((review, index) => (
          <div key={index} className="border-b border-dashed border-border/50 py-1.5 last:border-0">
            <p className="text-[11px]">
              <span className="font-medium">{review.reviewer_name || review.reviewer_id}</span>
              <span className="cv-chip ml-1.5">{review.verdict}</span>
              {review.severity && <span className="cv-chip ml-1">{review.severity}</span>}
              <span className="ml-1.5 text-[10px] text-muted-foreground">针对 {review.target_id || review.target_type}</span>
            </p>
            <p className="mt-0.5 whitespace-pre-wrap text-[10.5px] leading-relaxed text-muted-foreground">{review.content}</p>
          </div>
        ))}
      </div>

      {approvals.length > 0 && (
        <div className="cv-card">
          <p className="cv-h">审批痕迹</p>
          {approvals.map((approval, index) => (
            <p key={index} className="text-[11px] leading-relaxed">
              · {new Date(approval.created_at * 1000).toLocaleString("zh-CN")} — <b>{approval.action}</b>
              {approval.comment ? `：${approval.comment}` : ""}
            </p>
          ))}
        </div>
      )}

      {showRaw && (
        <div className="cv-card">
          <p className="cv-h">Markdown 原文（导出内容）</p>
          <pre className="cv-mono max-h-80 overflow-auto whitespace-pre-wrap rounded-lg bg-secondary/40 p-2.5 leading-relaxed">
            {report.markdown}
          </pre>
        </div>
      )}
      <button className="cv-btn cv-btn-ghost" onClick={() => setShowRaw(value => !value)}>
        {showRaw ? "收起 Markdown 原文" : "查看 Markdown 原文"}
      </button>
      </>)}

      {/* 裁决记录区（V6.8 第十一章：报告已自动发布，这里只是留痕，不再阻塞使用） */}
      <div className="cv-card is-focus">
        <p className="cv-h"><Gavel className="h-3 w-3" /> 记录你的裁决（可选）</p>
        {decided ? (
          <p className="cv-sub">
            本场已裁决为「{status}」。如需新的结论，请发起定向复议并重新裁决；旧报告与审批痕迹会保留。
          </p>
        ) : (
          <>
            <p className="cv-sub cv-muted">
              报告已经自动生成并可以直接使用。这里只是把你的判断留痕，不记录也不影响查看和执行。
            </p>
            <div className="mt-2 flex flex-wrap gap-1.5">
              {ACTIONS.map(action => {
                const Icon = action.icon
                return (
                  <button
                    key={action.key}
                    className={`cv-btn ${action.primary ? "cv-btn-primary" : ""}`}
                    onClick={() => {
                      if (action.key === "APPROVED") submit("APPROVED")
                      else setMode(mode === action.key ? null : action.key)
                    }}
                    title={action.hint}
                  >
                    <Icon className="h-3 w-3" /> {action.label}
                  </button>
                )
              })}
              <button
                className="cv-btn"
                onClick={() => {
                  const text = comment.trim()
                  if (!text) { notify("请先在下面写清要重新讨论什么", "error"); return }
                  notify("请用报告页下方的复议入口或群聊点名复议来重开一轮", "info")
                }}
              >
                <RotateCcw className="h-3 w-3" /> 重新讨论
              </button>
            </div>

            {mode && (
              <div className="mt-2 space-y-1.5 rounded-lg border border-border/60 bg-secondary/25 p-2">
                <p className="text-[10.5px] font-medium">
                  {mode === "APPROVED_WITH_EDITS" ? "提交你修改后的正文（会存为新版本，旧版本保留）" : "补充说明"}
                </p>
                {mode === "APPROVED_WITH_EDITS" && (
                  <textarea
                    className="cv-textarea"
                    style={{ minHeight: 140 }}
                    value={edited}
                    onChange={event => setEdited(event.target.value)}
                    placeholder="粘贴/编辑你要批准的最终正文"
                  />
                )}
                <textarea
                  className="cv-textarea"
                  placeholder={mode === "REJECTED" ? "驳回原因（必填）" : "说明（可选）"}
                  value={comment}
                  onChange={event => setComment(event.target.value)}
                />
                <div className="flex justify-end gap-1.5">
                  <button className="cv-btn cv-btn-ghost" onClick={() => setMode(null)}>取消</button>
                  <button className="cv-btn cv-btn-primary" onClick={() => submit(mode)}>确认提交</button>
                </div>
              </div>
            )}

            <textarea
              className="cv-textarea mt-2"
              placeholder="裁决说明（驳回时必填；会写入审批痕迹）"
              value={comment}
              onChange={event => setComment(event.target.value)}
            />
          </>
        )}
      </div>
    </div>
  )
}

function ListBlock({ title, items }: { title: string; items?: any }) {
  const list: string[] = Array.isArray(items) ? items : []
  if (list.length === 0) return null
  return (
    <div className="mt-1">
      <p className="text-[10px] text-muted-foreground">{title}</p>
      <ul className="space-y-0.5">
        {list.map((item, index) => <li key={index} className="text-[11px] leading-relaxed">· {item}</li>)}
      </ul>
    </div>
  )
}

const ROLE_LABEL: Record<string, string> = {
  practice_strategy_advisor: "毛选方法论",
  historical_decision_researcher: "历史抉择",
}

const PARSE_STATE_LABEL: Record<string, string> = {
  STRUCTURED: "结构化成功",
  REPAIRED: "整理后可用",
  PROSE_KEPT: "保留原文（非 JSON）",
  FAILED: "失败",
}

/// 双镜鉴某一方「本次真正用到的开源方法」。只列用到的，不罗列全部 25 个。
function LensSkillList({ lens, role, label }: { lens: any; role: string; label: string }) {
  const rounds: any[] = Array.isArray(lens.rounds) ? lens.rounds : []
  const skills = [...new Set(
    rounds
      .filter((r: any) => r.role === role)
      .flatMap((r: any) => Array.isArray(r.skills) ? r.skills : []),
  )] as string[]
  if (skills.length === 0) return null
  return (
    <div className="mt-1.5">
      <p className="text-[10px] text-muted-foreground">{label}</p>
      <div className="flex flex-wrap gap-1">
        {skills.map(s => (
          <span key={s} className="cv-chip">{s}</span>
        ))}
      </div>
    </div>
  )
}

/// 各轮次执行情况：如实标出结构化 / 整理 / 保留原文 / 失败，不粉饰。
function LensRoundsTable({ lens }: { lens: any }) {
  const rounds: any[] = Array.isArray(lens.rounds) ? lens.rounds : []
  if (rounds.length === 0) return null
  return (
    <table className="cv-table mt-2">
      <thead><tr><th style={{ width: 90 }}>角色</th><th>轮次</th><th style={{ width: 130 }}>解析状态</th><th style={{ width: 70 }}>方法路由</th></tr></thead>
      <tbody>
        {rounds.map((r: any, i: number) => (
          <tr key={i}>
            <td>{ROLE_LABEL[r.role] || r.role}</td>
            <td>{r.round}</td>
            <td>
              {r.error
                ? <span className="council-badge border-rose-200 bg-rose-50 text-rose-800" title={r.error}>{PARSE_STATE_LABEL[r.parse_state] || r.parse_state}</span>
                : <span className="council-badge border-border/60 bg-secondary/60 text-muted-foreground">{PARSE_STATE_LABEL[r.parse_state] || r.parse_state}</span>}
            </td>
            <td className="cv-muted">{r.routed_by_model ? "模型选择" : "本地规则"}</td>
          </tr>
        ))}
      </tbody>
    </table>
  )
}
