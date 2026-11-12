import { useEffect, useMemo, useState } from "react"
import {
  Activity, ArrowRight, CheckCircle2, CircleDashed, Gavel, HelpCircle, ShieldAlert,
  ShieldCheck, Sparkles, Target, TriangleAlert, Beaker,
} from "lucide-react"
import { STAGES, api as councilApi, type Bundle } from "./api"

type Props = {
  bundle: Bundle
  stageIndex: number
  onGoto: (tab: "cockpit" | "chat" | "evidence" | "report" | "audit") => void
  onRecheck: (focus: string, roleId: string) => void
  notify: (text: string, tone?: "info" | "error" | "ok") => void
}

const PHASE_LABEL: Record<string, string> = {
  TRIAGE: "分诊",
  EVIDENCE_PREP: "证据",
  INDEPENDENT_PROPOSALS: "独立提案",
  AUDIT: "独立审查",
  TARGETED_CHALLENGE: "定向质询",
  REVISE: "方案修订",
  SYNTHESIZE: "综合决策",
  REPORT_REVIEW: "报告复核",
  "": "会话",
}

const CONFIDENCE: Record<string, { label: string; tone: string }> = {
  HIGH: { label: "较高", tone: "border-emerald-200 bg-emerald-50 text-emerald-800" },
  MEDIUM: { label: "中等", tone: "border-amber-200 bg-amber-50 text-amber-800" },
  LOW: { label: "偏低", tone: "border-rose-200 bg-rose-50 text-rose-800" },
}

/// 决策模式面板（V6.8 第八章）。
///
/// 让用户随时知道「本轮会用哪种模式」，并且在没有开跑之前还能改。
/// 会议进行中后端会拒绝切换，这里也直接把选项禁用，避免点了报错的挫败感。
function ModePanel({ sessionId, status, notify }: { sessionId: string; status: string; notify: (t: string, tone?: "info" | "error" | "ok") => void }) {
  const [state, setState] = useState<{ current: string; options: { id: string; name: string; desc: string }[] } | null>(null)
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    let alive = true
    councilApi.decisionModes(sessionId)
      .then(v => { if (alive) setState(v) })
      .catch(() => { /* 读不到就只显示默认，不打断使用 */ })
    return () => { alive = false }
  }, [sessionId])

  const running = status === "RUNNING" || status === "PAUSED"
  const current = state?.current || "STANDARD_EXPERT"
  const currentOption = state?.options.find(o => o.id === current)

  const switchTo = async (id: string) => {
    if (busy || id === current) return
    setBusy(true)
    try {
      await councilApi.setDecisionMode(sessionId, id)
      const v = await councilApi.decisionModes(sessionId)
      setState(v)
      notify("决策模式已更新，下一轮生效", "ok")
    } catch (e: any) {
      notify(String(e).replace(/^.*?"|".*$/g, "") || "切换失败", "error")
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="cv-card">
      <div className="flex items-center justify-between gap-2">
        <div className="cv-h"><Beaker className="h-3 w-3" /> 决策模式</div>
        <span className="cv-chip">{running ? "运行中，本轮不可改" : "开跑前可改"}</span>
      </div>
      <p className="cv-sub">{currentOption ? `${currentOption.name} — ${currentOption.desc}` : "标准专家决策（默认）"}</p>
      <div className="mt-2 grid grid-cols-3 gap-1.5">
        {(state?.options || [
          { id: "STANDARD_EXPERT", name: "标准专家决策", desc: "只用专家委员会" },
          { id: "EXPERT_PLUS_DUAL_REVIEW", name: "专家 + 双镜鉴复议", desc: "先专家出方案，两个镜鉴再复议" },
          { id: "DUAL_LENS_ONLY", name: "双镜鉴独立决策", desc: "跳过专家，直接双镜鉴成案" },
        ]).map(option => (
          <button
            key={option.id}
            disabled={running || busy}
            className={`rounded-md border px-2 py-1.5 text-left transition-colors ${
              option.id === current
                ? "border-primary/60 bg-primary/10"
                : "border-border/60 bg-secondary/25 hover:bg-secondary/50"
            } ${running || busy ? "opacity-60" : ""}`}
            onClick={() => switchTo(option.id)}
            title={option.desc}
          >
            <p className={`text-[10.5px] font-medium leading-tight ${option.id === current ? "text-primary" : ""}`}>{option.name}</p>
            <p className="mt-0.5 text-[9.5px] leading-tight text-muted-foreground">{option.desc}</p>
          </button>
        ))}
      </div>
      {current !== "STANDARD_EXPERT" && (
        <p className="mt-1.5 text-[10px] leading-relaxed text-muted-foreground">
          {current === "EXPERT_PLUS_DUAL_REVIEW"
            ? "本轮会先跑完整专家流程，结束后两个镜鉴角色独立复议、互相质询，再给出统一建议。耗时会更长。"
            : "本轮跳过专家委员会，直接由两个镜鉴角色交叉讨论成案。报告会写明本次模式。"}
        </p>
      )}
    </div>
  )
}

export function Cockpit({ bundle, stageIndex, onGoto, onRecheck, notify }: Props) {
  const [focus, setFocus] = useState("")
  const [roleId, setRoleId] = useState("devil")

  const payload = bundle.report?.content || null
  const rec = payload?.recommendation || null
  const summary = bundle.evidence_summary
  const calls: any[] = bundle.api_calls || []
  const latestPlans = useMemo(() => {
    const map = new Map<string, any>()
    for (const plan of bundle.plans) {
      const existing = map.get(plan.plan_key)
      if (!existing || plan.version > existing.version) map.set(plan.plan_key, plan)
    }
    return [...map.values()].sort((a, b) => a.plan_key.localeCompare(b.plan_key))
  }, [bundle.plans])
  const planBy = (plan: any) => {
    const name = bundle.messages.find(message => message.role_id === plan.role_id)?.role_name || plan.role_id || "专家"
    return `${name}的《${plan.title || "未命名方案"}》`
  }

  const blockingReviewCount = bundle.reviews.filter(r => r.target_type === "plan" && r.verdict === "BLOCK").length
  const unresolvedDisputes = bundle.disputes.filter(d => d.status !== "已通过证据解决").length

  if (!rec) {
    const current = stageIndex >= 0 ? STAGES[stageIndex] : STAGES[0]
    const recent = [...bundle.messages].slice(-4).reverse()
    return (
      <div className="space-y-3">
        <div className="cv-card is-focus cv-cockpit-focus">
          <div className="flex items-start justify-between gap-3">
            <div>
              <p className="cv-eyebrow">当前阶段</p>
              <p className="cv-title">{current?.label || "尚未开始"}</p>
              <p className="cv-sub">{bundle.session.progress || "尚未开始"}</p>
            </div>
            <span className="cv-chip">
              {stageIndex < 0 ? "未启动" : `${stageIndex + 1} / ${STAGES.length}`}
            </span>
          </div>

          <div className="mt-3 grid grid-cols-4 gap-2">
            <Metric label="候选方案" value={`${latestPlans.length}`} hint="互不读取的独立提案" />
            <Metric label="审查意见" value={`${bundle.reviews.length}`} hint={blockingReviewCount > 0 ? `${blockingReviewCount} 条阻断级` : "无阻断级意见"} />
            <Metric label="待裁决争议" value={`${unresolvedDisputes}`} hint={bundle.disputes.length > 0 ? `共 ${bundle.disputes.length} 条` : "尚未产生争议"} />
            <Metric label="证据条目" value={`${summary.total}`} hint={`已核验 ${summary.verified} 条`} />
          </div>
          <button className="cv-btn cv-btn-primary mt-3" onClick={() => onGoto("chat")}>进入讨论现场 <ArrowRight size={13} /></button>
        </div>

        {bundle.session.status === "DRAFT" && <ModePanel sessionId={bundle.session.id} status={bundle.session.status} notify={notify} />}

        {bundle.session.failure && (
          <div className="cv-card" style={{ borderColor: "color-mix(in oklab, var(--destructive) 40%, var(--border))" }}>
            <div className="cv-h" style={{ color: "var(--destructive)" }}><TriangleAlert className="h-3 w-3" /> 本轮中止原因</div>
            <p className="cv-sub">{bundle.session.failure}</p>
            <p className="cv-sub cv-muted mt-1">已完成的阶段结果均已保存，不会假装成功。修好配置后可继续。</p>
          </div>
        )}

        {latestPlans.length > 0 && (
          <div className="cv-card">
            <div className="cv-h"><Target className="h-3 w-3" /> 已形成的候选路径</div>
            <div className="space-y-2">
              {latestPlans.map(plan => (
                <div key={plan.id} className="rounded-lg border border-border/60 bg-secondary/25 px-2.5 py-2">
                  <div className="flex items-center gap-1.5">
                    <span className="cv-chip">候选方案</span>
                    <span className="text-[11.5px] font-medium">{planBy(plan)}</span>
                    {plan.version > 1 && <span className="cv-chip">修订 v{plan.version}</span>}
                  </div>
                  <p className="cv-sub mt-1">{plan.summary}</p>
                  {plan.change_reason && (
                    <p className="mt-1 text-[10.5px] leading-relaxed text-muted-foreground">修订原因：{plan.change_reason}</p>
                  )}
                </div>
              ))}
            </div>
            <button className="cv-btn cv-btn-ghost mt-2" onClick={() => onGoto("chat")}>
              查看完整讨论过程 <ArrowRight className="h-3 w-3" />
            </button>
          </div>
        )}

        {recent.length > 0 && (
          <div className="cv-card">
            <div className="cv-h"><Sparkles className="h-3 w-3" /> 最近进展</div>
            {recent.map(message => (
              <div key={message.id} className="border-b border-dashed border-border/50 py-1.5 last:border-0">
                <p className="text-[10px] text-muted-foreground">{message.role_name} · {PHASE_LABEL[message.phase] ?? message.phase}</p>
                <p className="mt-0.5 line-clamp-2 text-[11.5px] leading-relaxed">{message.content.replace(/\n/g, " ")}</p>
              </div>
            ))}
          </div>
        )}

        <details className="cv-cockpit-details"><summary>运行与模型调用详情</summary>
          <RealProgressPanel sessionId={bundle.session.id} />
          <CallStrip calls={calls} />
          {bundle.session.status !== "DRAFT" && <ModePanel sessionId={bundle.session.id} status={bundle.session.status} notify={notify} />}
        </details>

        <div className="cv-card">
          <div className="cv-h"><HelpCircle className="h-3 w-3" /> 现在可以做什么</div>
          <div className="flex flex-wrap gap-1.5">
            <button className="cv-btn" onClick={() => onGoto("evidence")}>补充证据</button>
            <button className="cv-btn" onClick={() => onGoto("chat")}>查看群聊 / 插话</button>
            <button className="cv-btn" onClick={() => onGoto("audit")}>过程审计</button>
          </div>
        </div>
      </div>
    )
  }

  const confidence = CONFIDENCE[String(rec.confidence || "").toUpperCase()] || { label: rec.confidence || "未标注", tone: "border-border bg-secondary text-muted-foreground" }
  const steps: any[] = Array.isArray(rec.steps) ? rec.steps : []
  const whyNot: any[] = Array.isArray(rec.why_not_others) ? rec.why_not_others : []
  const conditions: string[] = Array.isArray(rec.conditions) ? rec.conditions : []
  const thresholds: string[] = Array.isArray(rec.warning_thresholds) ? rec.warning_thresholds : []
  const unverified: string[] = Array.isArray(payload?.unverified) ? payload.unverified : []
  const failures: string[] = Array.isArray(payload?.failure_conditions) ? payload.failure_conditions : []
  const dissent = payload?.dissent || null
  const pilot = payload?.pilot || null
  const verify = payload?.most_worth_verifying || null
  const approved = ["APPROVED", "APPROVED_WITH_EDITS"].includes(bundle.session.status)

  return (
    <div className="space-y-3 cv-report">
      {/* 首屏：推荐做什么 */}
      <div className="cv-card is-focus">
        <div className="flex items-start justify-between gap-3">
          <div className="min-w-0">
            <p className="cv-eyebrow">推荐方案</p>
            <p className="cv-title">{rec.title || "未命名方案"}</p>
          </div>
          <div className="flex shrink-0 items-center gap-1.5">
            {approved && <span className="council-badge border-emerald-200 bg-emerald-50 text-emerald-800">已批准</span>}
            <span className={`council-badge ${confidence.tone}`}>置信度 {confidence.label}</span>
          </div>
        </div>
        <p className="cv-sub">{rec.summary}</p>

        <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-border/60 pt-2.5">
          <ReliabilityChip
            label="证据可靠性"
            value={`${summary.verified}/${summary.total} 已核验`}
            tone={summary.conflicted > 0 ? "bad" : summary.verified === 0 ? "warn" : "ok"}
          />
          {unverified.length > 0 && <ReliabilityChip label="未核实项" value={`${unverified.length}`} tone="warn" />}
          {unresolvedDisputes > 0 && <ReliabilityChip label="未决争议" value={`${unresolvedDisputes}`} tone="warn" />}
          {blockingReviewCount > 0 && <ReliabilityChip label="阻断级意见" value={`${blockingReviewCount}`} tone="bad" />}
          <span className="cv-chip">未联网核验</span>
        </div>
      </div>

      {/* V6.8 复盘：低置信建议必须显式降级提示，不能和 HIGH 外观一致 */}
      {String(rec.confidence || "").toUpperCase() === "LOW" && (
        <div className="cv-card" style={{ borderColor: "color-mix(in oklab, var(--destructive) 40%, var(--border))" }}>
          <div className="cv-h" style={{ color: "var(--destructive)" }}>
            <TriangleAlert className="h-3 w-3" /> 置信度偏低：这是待验证建议，不是可直接执行的结论
          </div>
          <p className="cv-sub">
            置信度已按本会话证据状态校正为 LOW。请先补充并核验关键证据，或完成下方「最小验证实验」，
            再用「定向复议」重开一轮升级结论；在此之前不建议按本方案执行或批准。
          </p>
        </div>
      )}

      <details className="cv-cockpit-details"><summary>本轮模型调用详情</summary><CallStrip calls={calls} /></details>

      {/* 质量闸门：可检查的最终结论，不依赖模型自报 */}
      <QualityGatePanel gate={bundle.report?.content?.quality_gate} status={bundle.report?.status} />

      {/* 为什么 */}
      <div className="cv-card">
        <div className="cv-h"><CheckCircle2 className="h-3 w-3" /> 为什么推荐它</div>
        <p className="cv-sub">{rec.why_this || "（议长未说明取舍理由）"}</p>
        {whyNot.length > 0 && (
          <>
            <p className="cv-label mt-2.5">为什么不选其他方案</p>
            <div className="space-y-1">
              {whyNot.map((item, index) => (
                <div key={index} className="flex gap-1.5 text-[11.5px] leading-relaxed">
                  <span className="cv-chip shrink-0">{item.plan || `方案${index + 1}`}</span>
                  <span className="cv-muted">{item.reason}</span>
                </div>
              ))}
            </div>
          </>
        )}
      </div>

      {/* 怎么做 */}
      <div className="cv-card">
        <div className="cv-h"><Target className="h-3 w-3" /> 怎么做</div>
        {steps.length === 0 ? (
          <p className="cv-sub cv-muted">（未给出可执行步骤，这份推荐不完整）</p>
        ) : (
          <table className="cv-table">
            <thead>
              <tr><th style={{ width: 34 }}>#</th><th>动作</th><th style={{ width: 90 }}>责任</th><th style={{ width: 150 }}>完成判据</th></tr>
            </thead>
            <tbody>
              {steps.map((step, index) => (
                <tr key={index}>
                  <td className="cv-num">{step.step ?? index + 1}</td>
                  <td>{step.action}</td>
                  <td className="cv-muted">{step.owner || "—"}</td>
                  <td className="cv-muted">{step.checkpoint || "—"}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>

      {/* 什么情况下会变 */}
      <div className="cv-grid2">
        <div className="cv-card">
          <div className="cv-h"><ShieldAlert className="h-3 w-3" /> 什么情况会改变建议</div>
          {conditions.length === 0 && thresholds.length === 0 ? (
            <p className="cv-sub cv-muted">（未声明前提，建议视为条件不明）</p>
          ) : (
            <ul className="space-y-1">
              {conditions.map((item, index) => <li key={`c${index}`} className="text-[11.5px] leading-relaxed">· {item}</li>)}
              {thresholds.map((item, index) => (
                <li key={`t${index}`} className="text-[11.5px] leading-relaxed" style={{ color: "color-mix(in oklab, var(--warning) 70%, var(--foreground))" }}>▲ {item}</li>
              ))}
            </ul>
          )}
          {failures.length > 0 && (
            <>
              <p className="cv-label mt-2">决定性失效条件</p>
              <ul className="space-y-1">
                {failures.map((item, index) => <li key={index} className="text-[11.5px] leading-relaxed">· {item}</li>)}
              </ul>
            </>
          )}
        </div>

        <div className="cv-card">
          <div className="cv-h"><Gavel className="h-3 w-3" /> 最强反对意见</div>
          {dissent?.text ? (
            <>
              <div className="cv-quote">{dissent.text}</div>
              <p className="mt-1.5 text-[10.5px] text-muted-foreground">
                —— {dissent.held_by || "未标注"}
                {dissent.valid_when ? `；成立条件：${dissent.valid_when}` : ""}
              </p>
            </>
          ) : (
            <p className="cv-sub cv-muted">本轮没有保留实质反对意见 —— 这本身值得警惕，建议追问一次。</p>
          )}
        </div>
      </div>

      {/* 补证 */}
      <div className="cv-grid2">
        <div className="cv-card">
          <div className="cv-h"><CircleDashed className="h-3 w-3" /> 还没核实的事</div>
          {unverified.length === 0 ? (
            <p className="cv-sub cv-muted">（模型未列出未核实项，这不等于全部已核实）</p>
          ) : (
            <ul className="space-y-1">
              {unverified.map((item, index) => <li key={index} className="text-[11.5px] leading-relaxed">· {item}</li>)}
            </ul>
          )}
        </div>
        <div className="cv-card">
          <div className="cv-h"><Beaker className="h-3 w-3" /> 最小验证实验</div>
          {pilot?.action ? (
            <div className="space-y-1">
              <p className="cv-sub">{pilot.action}</p>
              <p className="text-[11px] leading-relaxed"><span className="cv-muted">看什么指标：</span>{pilot.metric || "—"}</p>
              <p className="text-[11px] leading-relaxed"><span className="cv-muted">继续/停止：</span>{pilot.decision_rule || "—"}</p>
            </div>
          ) : <p className="cv-sub cv-muted">（未给出验证方案）</p>}
          {verify?.fact && (
            <div className="mt-2 border-t border-border/60 pt-2">
              <p className="cv-label">最值得先验证的一项事实</p>
              <p className="text-[11.5px] leading-relaxed">{verify.fact}</p>
              <p className="mt-0.5 text-[10.5px] leading-relaxed text-muted-foreground">
                怎么验：{verify.method || "—"}{verify.impact ? `；若被推翻：${verify.impact}` : ""}
              </p>
            </div>
          )}
        </div>
      </div>

      {/* 备选 */}
      {Array.isArray(payload?.alternatives) && payload.alternatives.length > 0 && (
        <div className="cv-card">
          <div className="cv-h">备选方案</div>
          <div className="space-y-1.5">
            {payload.alternatives.map((item: any, index: number) => (
              <div key={index} className="rounded-lg border border-border/60 px-2.5 py-2">
                <p className="text-[11.5px] font-medium">{item.title}</p>
                <p className="mt-0.5 text-[10.5px] leading-relaxed cv-muted">什么时候改选它：{item.when_to_choose || "—"}</p>
                <p className="text-[10.5px] leading-relaxed cv-muted">主要风险：{item.main_risk || "—"}</p>
              </div>
            ))}
          </div>
        </div>
      )}

      {/* 复议 */}
      <div className="cv-card">
        <div className="cv-h"><Sparkles className="h-3 w-3" /> 你不认同？可以定向复议</div>
        <div className="flex gap-2">
          <select className="cv-input" style={{ width: 132 }} value={roleId} onChange={event => setRoleId(event.target.value)}>
            <option value="devil">质疑官</option>
            <option value="auditor">监察官</option>
            <option value="leader">议长</option>
            <option value="finance_tax">财务税务专家</option>
            <option value="cost_benefit">成本收益专家</option>
            <option value="tech_arch">技术架构专家</option>
            <option value="legal">法律合规专家</option>
          </select>
          <input
            className="cv-input"
            placeholder="例如：你没有考虑现有现金只能支撑两个月，请重算"
            value={focus}
            onChange={event => setFocus(event.target.value)}
            onKeyDown={event => {
              if (event.key === "Enter" && focus.trim().length >= 2) {
                onRecheck(focus.trim(), roleId)
                setFocus("")
                notify("已提交定向复议")
              }
            }}
          />
          <button
            className="cv-btn cv-btn-primary"
            disabled={focus.trim().length < 2}
            onClick={() => { onRecheck(focus.trim(), roleId); setFocus(""); notify("已提交定向复议") }}
          >
            提交复议
          </button>
        </div>
        <p className="mt-1.5 text-[10px] leading-relaxed text-muted-foreground">
          复议会新增一轮质询 → 修订 → 综合 → 复核，不会改写历史版本；原报告仍保留。
        </p>
      </div>

      <div className="flex justify-end">
        <button className="cv-btn" onClick={() => onGoto("report")}>查看完整报告与审批 <ArrowRight className="h-3 w-3" /></button>
      </div>
    </div>
  )
}

function Metric({ label, value, hint }: { label: string; value: string; hint?: string }) {
  return (
    <div className="rounded-lg border border-border/60 bg-secondary/25 px-2 py-1.5">
      <p className="text-[10px] text-muted-foreground">{label}</p>
      <p className="text-[15px] font-semibold leading-tight cv-num">{value}</p>
      {hint && <p className="mt-0.5 text-[9.5px] leading-tight text-muted-foreground">{hint}</p>}
    </div>
  )
}

/// 实时调用 strip：当前角色/实际模型/最近一次调用的结果分类与重试次数。
/// 数据来自 dc_api_calls（requested vs actual 都留痕），不是估算。
function CallStrip({ calls }: { calls: any[] }) {
  if (calls.length === 0) return null
  const last = calls[calls.length - 1]
  const retried = calls.filter(c => c.status === "TRUNCATED").length
  const failed = calls.filter(c => ["FAILED", "BAD_JSON", "OVERRIDE_UNAVAILABLE"].includes(c.status)).length
  const overridden = calls.filter(c => c.status === "OVERRIDE_UNAVAILABLE").length
  const pinned = calls.filter(c => c.status === "OK_PINNED").length
  return (
    <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 rounded-lg border border-border/60 bg-secondary/20 px-2.5 py-1.5 text-[10px] text-muted-foreground">
      <span>最近调用：{last.role_id || "—"} · {PHASE_LABEL[last.phase] ?? last.phase}</span>
      <span className="cv-mono">请求 {last.requested_model || "自动队列"} → 实际 {last.actual_model || "（未返回）"}</span>
      <span>{last.status}{last.latency_ms ? ` · ${(last.latency_ms / 1000).toFixed(1)}s` : ""}</span>
      <span>共 {calls.length} 次调用{retried > 0 ? ` · 截断重试 ${retried}` : ""}{failed > 0 ? ` · 失败 ${failed}` : ""}</span>
      {pinned > 0 && <span>定点调用 {pinned} 次</span>}
      {overridden > 0 && <span style={{ color: "var(--destructive)" }}>指定模型失效 {overridden} 次</span>}
    </div>
  )
}

function ReliabilityChip({ label, value, tone }: { label: string; value: string; tone: "ok" | "warn" | "bad" }) {
  const toneClass =
    tone === "ok" ? "border-emerald-200 bg-emerald-50 text-emerald-800"
      : tone === "bad" ? "border-rose-200 bg-rose-50 text-rose-800"
        : "border-amber-200 bg-amber-50 text-amber-900"
  return <span className={`council-badge ${toneClass}`}>{label} · {value}</span>
}

/// 真实进度面板（V6.1 P0-3）。
///
/// 口径要求：进度指示必须真实——显示当前角色与模型、已完成阶段数、
/// 失败重试次数。数据**全部来自后端 `dc_progress_detail`**，
/// 后端从 `dc_api_calls` 实际调用记录算出，不用内存计数
/// （崩溃/恢复后内存计数会与实际调用脱节）。
///
/// 前端不复算一遍：一旦前后端口径分叉，就会出现"界面说完成、库里没完成"。
function RealProgressPanel({ sessionId }: { sessionId: string }) {
  const [detail, setDetail] = useState<any>(null)
  useEffect(() => {
    let alive = true
    // 会话在跑时定时刷新；会话结束或组件卸载后停止。
    const tick = async () => {
      try {
        const value = await councilApi.progressDetail(sessionId)
        if (alive) setDetail(value)
      } catch {
        if (alive) setDetail(null)
      }
    }
    tick()
    const timer = window.setInterval(tick, 2000)
    return () => { alive = false; window.clearInterval(timer) }
  }, [sessionId])

  if (!detail || !detail.total_calls) return null
  const stages: { phase: string; calls: number; failed: number; done: boolean }[] =
    Array.isArray(detail.stages) ? detail.stages : []
  const currentModel = (detail.current_model || "").trim()
  const totalStages = detail.total_stages || 7

  return (
    <div className="cv-card">
      <div className="cv-h"><Activity className="h-3 w-3" /> 实际进度</div>
      <div className="mt-2 grid grid-cols-4 gap-2">
        <Metric
          label="当前角色"
          value={detail.current_role || "—"}
          hint={currentModel ? `模型 ${currentModel.replace(/:free$/, "")}` : "尚未调用"}
        />
        <Metric
          label="已完成阶段"
          value={`${detail.done_stages ?? 0} / ${totalStages}`}
          hint="以实际调用记录为准"
        />
        <Metric
          label="失败重试"
          value={`${detail.retry_calls ?? 0}`}
          hint={detail.failed_calls > 0 ? `共 ${detail.failed_calls} 次未成功调用` : "无失败调用"}
        />
        <Metric
          label="总调用"
          value={`${detail.total_calls ?? 0}`}
          hint={`最近状态 ${detail.last_status || "—"}`}
        />
      </div>
      <div className="mt-2 flex flex-wrap gap-1.5">
        {stages.map((s) => (
          <span key={s.phase} className={s.done ? "cv-chip" : "cv-chip is-warn"}>
            {PHASE_LABEL[s.phase] || s.phase} · {s.calls} 次{s.failed > 0 ? `（${s.failed} 次未成功）` : ""}
          </span>
        ))}
      </div>
      <p className="cv-sub cv-muted mt-1">
        口径：以上数字来自每一次真实模型调用的留痕（阶段 / 角色 / 实际模型 / 状态），不是估算。
      </p>
    </div>
  )
}

/// 决策质量闸门面板（V6.1 P1）。
///
/// 展示的是**本地可检查的判定**，不是模型自评：
/// 严重问题会拦下报告（状态标 DRAFT_FLAGGED），提醒项只提示不拦截。
function QualityGatePanel({ gate, status }: { gate: any; status?: string }) {
  if (!gate) return null
  const hard: any[] = Array.isArray(gate.findings) ? gate.findings.filter((f: any) => f.level === "HARD_BLOCKER") : []
  const warn: any[] = Array.isArray(gate.findings) ? gate.findings.filter((f: any) => f.level === "WARNING") : []
  // V6.8：报告生成即发布，标旗状态改用 PUBLISHED_AUTO_FLAGGED；
  // 旧库里遗留的 DRAFT_* 状态同样要认，不能显示成"已通过"。
  const flagged = hard.length > 0
    || status === "DRAFT_FLAGGED"
    || status === "DRAFT_PENDING_HUMAN_REVIEW_FLAGGED"
    || status === "PUBLISHED_AUTO_FLAGGED"
  return (
    <div
      className="cv-card"
      style={flagged ? { borderColor: "color-mix(in oklab, var(--destructive) 40%, var(--border))" } : undefined}
    >
      <div className="cv-h" style={flagged ? { color: "var(--destructive)" } : undefined}>
        {flagged ? <TriangleAlert className="h-3 w-3" /> : <ShieldCheck className="h-3 w-3" />}
        决策质量闸门
        {flagged ? " · 已拦截" : " · 已通过"}
      </div>
      <p className="cv-sub cv-muted">
        闸门由本机按可检查规则判定（引用是否存在、审批状态是否属实、数字能否复算），不采信模型自评的置信度。
        严重问题 {hard.length} 条、提醒 {warn.length} 条。
      </p>
      {hard.length > 0 && (
        <div className="mt-2 space-y-1">
          {hard.map((f: any, i: number) => (
            <div key={`h${i}`} className="rounded-lg border border-rose-200 bg-rose-50 px-2.5 py-1.5">
              <p className="text-[10px] font-semibold text-rose-800">严重 · {f.code}</p>
              <p className="mt-0.5 text-[10.5px] leading-relaxed text-rose-900">{f.detail}</p>
            </div>
          ))}
        </div>
      )}
      {warn.length > 0 && (
        <details className="mt-2">
          <summary className="cv-label cursor-pointer">展开 {warn.length} 条提醒</summary>
          <div className="mt-1 space-y-1">
            {warn.map((f: any, i: number) => (
              <div key={`w${i}`} className="rounded-lg border border-amber-200 bg-amber-50 px-2.5 py-1.5">
                <p className="text-[10px] font-semibold text-amber-800">{f.code}</p>
                <p className="mt-0.5 text-[10.5px] leading-relaxed text-amber-900">{f.detail}</p>
              </div>
            ))}
          </div>
        </details>
      )}
    </div>
  )
}
