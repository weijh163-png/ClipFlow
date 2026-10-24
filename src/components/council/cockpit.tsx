import { useMemo, useState } from "react"
import {
  ArrowRight, CheckCircle2, CircleDashed, Gavel, HelpCircle, ShieldAlert,
  Sparkles, Target, TriangleAlert, Beaker,
} from "lucide-react"
import { STAGES, type Bundle } from "./api"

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

export function Cockpit({ bundle, stageIndex, onGoto, onRecheck, notify }: Props) {
  const [focus, setFocus] = useState("")
  const [roleId, setRoleId] = useState("devil")

  const payload = bundle.report?.content || null
  const rec = payload?.recommendation || null
  const summary = bundle.evidence_summary
  const latestPlans = useMemo(() => {
    const map = new Map<string, any>()
    for (const plan of bundle.plans) {
      const existing = map.get(plan.plan_key)
      if (!existing || plan.version > existing.version) map.set(plan.plan_key, plan)
    }
    return [...map.values()].sort((a, b) => a.plan_key.localeCompare(b.plan_key))
  }, [bundle.plans])

  const blockingReviewCount = bundle.reviews.filter(r => r.target_type === "plan" && r.verdict === "BLOCK").length
  const unresolvedDisputes = bundle.disputes.filter(d => d.status !== "已通过证据解决").length

  if (!rec) {
    const current = stageIndex >= 0 ? STAGES[stageIndex] : STAGES[0]
    const recent = [...bundle.messages].slice(-4).reverse()
    return (
      <div className="space-y-3">
        <div className="cv-card is-focus">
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
        </div>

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
                    <span className="cv-chip">{plan.plan_key}</span>
                    <span className="text-[11.5px] font-medium">{plan.title || "未命名方案"}</span>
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
            <p className="cv-eyebrow">推荐方案（尚未批准，需你本人裁决）</p>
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

function ReliabilityChip({ label, value, tone }: { label: string; value: string; tone: "ok" | "warn" | "bad" }) {
  const toneClass =
    tone === "ok" ? "border-emerald-200 bg-emerald-50 text-emerald-800"
      : tone === "bad" ? "border-rose-200 bg-rose-50 text-rose-800"
        : "border-amber-200 bg-amber-50 text-amber-900"
  return <span className={`council-badge ${toneClass}`}>{label} · {value}</span>
}
