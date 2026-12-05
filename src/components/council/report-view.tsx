import { useMemo, useState } from "react"
import { Beaker, CheckCheck, Download, FileWarning, Gavel, RotateCcw, ThumbsDown, TimerOff } from "lucide-react"
import { type Bundle } from "./api"
import { ActionRoadmap } from "./action-roadmap"
import { ReportDepth } from "./report-depth"

type Props = {
  bundle: Bundle
  onApprove: (payload: Record<string, any>) => void
  onExport: () => void
  onStartDiscussion: (kind: "EXPERT_CONTINUE" | "LENS_HANDOFF" | "JOINT_GROUP", focus: string, rounds: number) => void
  onTraceMessage?: (messageId: string) => void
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

export function ReportView({ bundle, onApprove, onExport, onStartDiscussion, onTraceMessage, notify }: Props) {
  const [selectedVersion, setSelectedVersion] = useState<number | null>(null)
  const [followup, setFollowup] = useState("")
  const [rounds, setRounds] = useState(2)
  const [moreActions, setMoreActions] = useState(false)
  const reports = bundle.reports || (bundle.report ? [bundle.report] : [])
  const report = reports.find(item => item.version === selectedVersion) || bundle.report
  const previousReport = reports.find(item => item.version === (report?.version || 0) - 1)
  const activeRun = bundle.discussion_runs?.find(item => item.status === "RUNNING")
  const selectedIsLatest = report?.version === bundle.report?.version
  const payload = report?.content || {}
  const rec = payload.recommendation || {}
  const addedRisks = (Array.isArray(payload.risks) ? payload.risks : []).filter((item: unknown) =>
    !(Array.isArray(previousReport?.content?.risks) ? previousReport.content.risks : []).some((old: unknown) => JSON.stringify(old) === JSON.stringify(item)))
  const addedUnknowns = (Array.isArray(payload.unverified) ? payload.unverified : []).filter((item: unknown) =>
    !(Array.isArray(previousReport?.content?.unverified) ? previousReport.content.unverified : []).some((old: unknown) => JSON.stringify(old) === JSON.stringify(item)))
  const [comment, setComment] = useState("")
  const [edited, setEdited] = useState("")
  const [mode, setMode] = useState<null | string>(null)
  const [level, setLevel] = useState<"brief" | "standard" | "full">("brief")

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
  const lowConfidence = String(rec.confidence || "").toUpperCase() === "LOW"
  const primarySummary = String(rec.summary || lens?.final_recommendation || "本轮尚未形成明确建议。")
  const firstRisk = payload.dissent?.text || payload.failure_conditions?.[0] || payload.unverified?.[0]
    || "本轮尚未列出明确风险，请结合证据和讨论记录判断。"
  const firstSteps = steps.slice(0, 3)
  const checksPassed = checklist.filter(item => item.ok).length

  return (
    <div className="space-y-3 cv-report cv-report-page">
      <div className="cv-report-toolbar">
        <span>阅读报告</span>
        {reports.length > 1 && <select className="cv-input cv-report-version-select" aria-label="选择报告版本"
          value={report?.version || ""} onChange={event => setSelectedVersion(Number(event.target.value))}>
          {reports.slice().reverse().map(item => <option value={item.version} key={item.id}>V{item.version} · {item.content?.discussion_run?.kind === "LENS_HANDOFF" ? "双镜鉴复议" : item.content?.discussion_run?.kind === "JOINT_GROUP" ? "联合群聊" : item.content?.discussion_run?.kind === "EXPERT_CONTINUE" ? "继续讨论" : "初次结论"}</option>)}
        </select>}
        <div className="cv-report-level" role="group" aria-label="报告阅读深度">
          {([["brief", "简明"], ["standard", "标准"], ["full", "完整"]] as const).map(([key, label]) => (
            <button
              key={key}
              className={level === key ? "is-active" : ""}
              aria-pressed={level === key}
              onClick={() => setLevel(key)}
              title={key === "brief" ? "只看结论、步骤和下一步" : key === "standard" ? "结论 + 依据 + 风险 + 证据" : "全部章节，含逐字记录与原文"}
            >
              {label}
            </button>
          ))}
        </div>
      </div>
      {activeRun && <div className="cv-report-running" role="status">新一轮讨论正在进行 · 目前仍显示已完成的 V{bundle.report?.version} 结论</div>}
      {previousReport && <details className="cv-report-version-diff"><summary>查看 V{previousReport.version} → V{report?.version} 的主要变化</summary>
        <div className="cv-report-version-diff-grid"><div><strong>上一版建议</strong><p>{previousReport.content?.recommendation?.summary || "未记录"}</p></div>
          <div><strong>本版建议</strong><p>{rec.summary || "未记录"}</p></div></div>
        <p>{payload.discussion_run?.change_reason || (payload.discussion_run?.kept_original ? "本轮保留了上一版建议。" : "具体修改理由见本轮讨论记录。")}</p>
        {addedRisks.length > 0 && <p>新增风险：{addedRisks.map((item: unknown) => typeof item === "string" ? item : JSON.stringify(item)).join("；")}</p>}
        {addedUnknowns.length > 0 && <p>新增待核实事项：{addedUnknowns.map((item: unknown) => typeof item === "string" ? item : JSON.stringify(item)).join("；")}</p>}
      </details>}
      {(flagged || lowConfidence) && <div className="cv-report-warning" role="note">
        <FileWarning size={18} />
        <div><strong>{payload.discussion_run?.review_state === "NOT_INDEPENDENTLY_REVIEWED" ? "续议结论尚未独立复核" : flagged ? "复核发现问题，请先核对" : "证据不足，建议先验证"}</strong>
          <p>{payload.discussion_run?.review_state === "NOT_INDEPENDENTLY_REVIEWED" ? "这一版由续议或复议综合形成，已保留真实发言与上一版对照；执行前请核对新增事实、分歧和行动步骤。" : flagged ? "报告审核官提出高危问题，或复核未完成。请阅读复核记录后再决定是否执行。" : "本轮置信度偏低。优先补证或小范围试点，再决定是否执行。"}</p>
          {flagged && lowConfidence && <p>本轮证据支持度也偏低。</p>}
        </div>
      </div>}

      <section className="cv-report-hero">
        <div className="cv-report-hero-head">
          <div><p className="cv-eyebrow">决策建议 · 第 {report.version} 版</p><h2>{rec.title || "未命名方案"}</h2></div>
          <div className="cv-report-hero-actions">
            <span className={`council-badge ${lowConfidence || flagged ? "border-rose-200 bg-rose-50 text-rose-800" : "border-emerald-200 bg-emerald-50 text-emerald-800"}`}>
              {flagged ? "需要重点核对" : lowConfidence ? "低置信" : "报告已生成"}
            </span>
            <button className="cv-btn" onClick={onExport} title="导出目前最新完成版本"><Download size={14} /> 导出最新版</button>
          </div>
        </div>
        <div className="cv-report-lead"><span>建议怎么做</span><p>{primarySummary}</p></div>
        {lens?.changed === false && lens.keep_reason && <p className="cv-report-context">双镜鉴复议后维持原方案：{lens.keep_reason}</p>}
        {lens?.changed === true && <p className="cv-report-context">双镜鉴复议后已调整专家方案，原方案保留在前一版本中。</p>}
        <div className="cv-report-first-grid">
          <div><span>为什么这样建议</span><p>{rec.why_this || "本轮未给出明确理由，请结合证据清单和讨论记录核对。"}</p></div>
          <div><span>最主要的风险</span><p>{String(firstRisk)}</p></div>
        </div>
      </section>

      <div className="cv-report-first-grid cv-report-conditions">
        <div><span>什么时候需要改变决定</span><p>{Array.isArray(rec.warning_thresholds) && rec.warning_thresholds.length ? rec.warning_thresholds.join("；") : (payload.failure_conditions || []).join("；") || "本版报告未列出明确触发条件。"}</p></div>
        <div><span>尚未核实的事实</span><p>{Array.isArray(payload.unverified) && payload.unverified.length ? payload.unverified.join("；") : "本版报告未单列待核实事实，请结合证据页查看。"}</p></div>
      </div>

      <ActionRoadmap payload={payload} onTraceMessage={onTraceMessage} />

      <section className="cv-report-followup" aria-label="继续开会">
        <div><p className="cv-eyebrow">同一议题 · 下一轮</p><h3>继续把问题讨论清楚</h3>
          <p>新一轮完成后会生成新版本；原报告和发言会保留。</p></div>
        {!selectedIsLatest && <p className="cv-report-running">当前正在查看历史版本。切回最新版后再发起新一轮讨论。</p>}
        <textarea className="cv-input" rows={2} value={followup} onChange={event => setFollowup(event.target.value)}
          placeholder="补充新情况、提出质疑，或写下这轮最想弄清的问题" aria-label="新一轮讨论要求" />
        <div className="cv-report-followup-actions">
          <button className="cv-btn cv-btn-primary" disabled={Boolean(activeRun) || !selectedIsLatest} onClick={() => onStartDiscussion("EXPERT_CONTINUE", followup.trim(), 1)}>继续专家讨论</button>
          <button className="cv-btn" onClick={() => setMoreActions(value => !value)} aria-expanded={moreActions}>更多讨论方式</button>
        </div>
        {moreActions && <div className="cv-report-followup-more">
          <button className="cv-btn" disabled={Boolean(activeRun) || !selectedIsLatest} onClick={() => onStartDiscussion("LENS_HANDOFF", followup.trim(), 1)}>移交双镜鉴复议</button>
          <label>群聊轮数 <select className="cv-input" value={rounds} onChange={event => setRounds(Number(event.target.value))}>
            {[1,2,3].map(n => <option key={n} value={n}>{n} 轮</option>)}
          </select></label>
          <button className="cv-btn" disabled={Boolean(activeRun) || !selectedIsLatest} onClick={() => onStartDiscussion("JOINT_GROUP", followup.trim(), rounds)}>邀请双镜鉴加入群聊</button>
        </div>}
      </section>

      <section className="cv-report-next">
        <div className="cv-report-section-head"><span>01</span><div><h3>接下来怎么做</h3><p>先看前三步，完整执行计划在下方。</p></div></div>
        {firstSteps.length > 0 ? <ol className="cv-report-step-list">{firstSteps.map((step, index) =>
          <li key={index}><b>{String(index + 1).padStart(2, "0")}</b><div><strong>{step.action || "未说明动作"}</strong><p>{step.owner ? `责任：${step.owner}` : ""}{step.checkpoint ? ` · 完成判据：${step.checkpoint}` : ""}</p></div></li>,
        )}</ol> : <p className="cv-report-empty-step">{payload.most_worth_verifying?.fact ? `先核实：${payload.most_worth_verifying.fact}` : "本轮未形成可执行步骤，请先补证或发起复议。"}</p>}
      </section>

      <details className="cv-report-checks"><summary>报告检查 <strong>{checksPassed}/{checklist.length} 项</strong></summary>
        <div>{checklist.map(item => <span key={item.label} className={item.ok ? "is-ok" : "is-missing"}>{item.ok ? "✓" : "!"} {item.label}</span>)}</div>
      </details>

      {level !== 'brief' && <ReportDepth bundle={bundle} report={report} full={level === 'full'} />}

      {/* 裁决记录区（V6.8 第十一章：报告已自动发布，这里只是留痕，不再阻塞使用） */}
      {report.version === bundle.report?.version && <details className="cv-card cv-report-decision">
        <summary><Gavel className="h-3 w-3" /> 记录你的裁决（可选）<span>报告已自动生成</span></summary>
        <div className="cv-report-decision-body">
        {decided ? (
          <p className="cv-sub">
            本场已裁决为「{status}」。如需新的结论，请发起定向复议并重新裁决；旧报告与审批痕迹会保留。
          </p>
        ) : (
          <>
            <p className="cv-sub cv-muted">
              报告已经自动生成并可以直接使用。这里只是把你的判断留痕，不记录也不影响查看和执行。
            </p>
            {(rec.confidence || "").toUpperCase() === "LOW" && (
              <p className="cv-sub" style={{ color: "var(--destructive)" }}>
                注意：本报告置信度偏低（已按证据状态校正）。建议先「要求补证」或「先试点」，不要直接批准。
              </p>
            )}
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
      </details>}
    </div>
  )
}
