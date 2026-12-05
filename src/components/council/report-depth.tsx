import { useState } from "react"
import { type Bundle, STATUS_TEXT } from "./api"

type Props = { bundle: Bundle; report: NonNullable<Bundle["report"]>; full: boolean }
const asList = (value: unknown): any[] => Array.isArray(value) ? value : []
const str = (value: unknown) => typeof value === "string" ? value.trim() : ""
const readable = (value: unknown): string => typeof value === "string" ? value
  : value == null ? "" : JSON.stringify(value, null, 2)

export function ReportDepth({ bundle, report, full }: Props) {
  const payload = report.content || {}
  const plans = asList(payload.plans).map(plan => ({...plan,
    body: bundle.plans?.find(saved => saved.plan_key === plan.plan_key && saved.version === plan.version)?.body || {},
  }))
  const disputes = asList(payload.disputes)
  const unverified = asList(payload.unverified)
  const evidence = asList(payload.evidence?.items)
  const reviews = asList(payload.reviews)
  const history = asList(payload.history_lens?.cases)
  const [activePlan, setActivePlan] = useState("")
  const [roleFilter, setRoleFilter] = useState("")
  const selectedPlan = plans.find(plan => plan.plan_key === activePlan) || plans[0]
  const verified = evidence.filter(item => ["SOURCE_CHECKED", "CALC_VERIFIED"].includes(String(item.status).toUpperCase()))
  const pending = evidence.filter(item => !verified.includes(item))
  const topDisputes = disputes.filter(item => !["已解决", "RESOLVED", "CLOSED"].includes(String(item.status))).slice(0, 3)
  const visibleDisputes = topDisputes.length ? topDisputes : disputes.slice(0, 3)
  const versions = bundle.reports || []
  const messages = bundle.messages.filter(message => message.created_at <= report.created_at)
  const speakers = [...new Set(messages.filter(message => message.role_id && !["system","user"].includes(message.role_id)).map(message => message.role_id!))]
  const planName = (plan: any) => {
    const saved = bundle.plans.find(item => item.plan_key === plan.plan_key && (!plan.version || item.version === plan.version))
    const role = saved?.role_id || plan.role_id
    const expert = messages.find(message => message.role_id === role)?.role_name || role || "专家"
    return `${expert}的《${plan.title || saved?.title || "未命名方案"}》`
  }
  const planLabels = new Map(bundle.plans.map(plan => [plan.plan_key, planName(plan)]))
  // P1/P2 are database keys. Keep the untouched raw report available below,
  // but never make a reader translate an internal key while reviewing a view.
  const readerText = (text: string) => text.replace(/\bP\d+\b/g, key => planLabels.get(key) || key)

  return <div className="cv-report-depth">
    {versions.length > 1 && <section className="cv-depth-section cv-depth-timeline">
      <h3>方案演进</h3>
      <div className="cv-depth-timeline-track">{versions.map(item => <span key={item.id} className={item.version === report.version ? "is-current" : ""}>
        V{item.version}<small>{item.content?.discussion_run?.kind === "LENS_HANDOFF" ? "镜鉴复议" : item.content?.discussion_run?.kind === "JOINT_GROUP" ? "联合讨论" : item.content?.discussion_run?.kind === "EXPERT_CONTINUE" ? "专家续议" : "初次方案"}</small>
      </span>)}</div>
    </section>}

    {(plans.length > 0 || payload.discussion_run) && <section className="cv-depth-section" id="report-plans">
      <div className="cv-depth-head"><div><span>01 / 方案</span><h3>{payload.discussion_run ? "此前候选方案与本版建议" : "候选方案怎么选"}</h3></div><p>只展示报告中真实记录的内容</p></div>
      {payload.discussion_run && <div className="cv-depth-current-choice"><span>本版推荐 · V{report.version}</span>
        <strong>{payload.recommendation?.title || "当前建议"}</strong><p>{payload.recommendation?.summary || "本版未提供摘要"}</p></div>}
      <div className="cv-depth-plans">{plans.map(plan => <button key={plan.plan_key} className={`cv-depth-plan ${selectedPlan?.plan_key === plan.plan_key ? "is-selected" : ""}`}
        onClick={() => setActivePlan(plan.plan_key)} aria-pressed={selectedPlan?.plan_key === plan.plan_key}>
        <span>候选方案 · V{plan.version}</span><strong>{planName(plan)}</strong>
        <p>{plan.summary || "本版未提供简短摘要，展开完整论证查看。"}</p>
      </button>)}</div>
      {plans.length > 1 && <div className="cv-depth-compare" role="table" aria-label="候选方案对照">
        <div className="cv-depth-compare-row is-head" role="row" style={{gridTemplateColumns:`125px repeat(${plans.length},minmax(170px,1fr))`}}><span>对照维度</span>{plans.map(plan => <strong key={plan.plan_key}>{planName(plan)}</strong>)}</div>
        {[
          {label:"核心思路",read:(plan:any)=>str(plan.summary)},
          {label:"分析角度",read:(plan:any)=>str(plan.angle)},
          {label:"预期效果",read:(plan:any)=>str(plan.body?.expected_effect)},
          {label:"主要成本",read:(plan:any)=>str(plan.body?.cost)},
          {label:"主要风险",read:(plan:any)=>str(asList(plan.body?.risks)[0])},
          {label:"关键前提",read:(plan:any)=>str(asList(plan.body?.conditions)[0])},
        ].map(dim => plans.some(dim.read) && <div className="cv-depth-compare-row" role="row" key={dim.label} style={{gridTemplateColumns:`125px repeat(${plans.length},minmax(170px,1fr))`}}>
          <span>{dim.label}</span>{plans.map(plan => <p key={plan.plan_key}>{dim.read(plan) || "报告未记录"}</p>)}</div>)}</div>}
      {selectedPlan?.change_reason && <details className="cv-depth-inline"><summary>{planName(selectedPlan)}的修订理由</summary><p>{selectedPlan.change_reason}</p></details>}
      {asList(payload.alternatives).length > 0 && <details className="cv-depth-inline"><summary>其他备选建议</summary><pre>{readable(payload.alternatives)}</pre></details>}
    </section>}

    {(disputes.length > 0 || payload.dissent?.text || asList(payload.risks).length > 0) && <section className="cv-depth-section" id="report-disputes">
      <div className="cv-depth-head"><div><span>02 / 风险与分歧</span><h3>哪些问题可能改变决定</h3></div></div>
      {payload.dissent?.text && <div className="cv-depth-key-risk"><strong>最强反对意见</strong><p>{payload.dissent.text}</p>
        {payload.dissent.valid_when && <small>成立条件：{payload.dissent.valid_when}</small>}</div>}
      <div className="cv-depth-disputes">{visibleDisputes.map((item,index) => <article key={index}>
        <span>{item.status || "状态未注明"}</span><h4>{item.topic || "未命名争议"}</h4>
        {item.offense && <p><b>质疑</b>{item.offense}</p>}{item.resolution && <p><b>当前判断</b>{item.resolution}</p>}
      </article>)}</div>
      {disputes.length > visibleDisputes.length && <details className="cv-depth-inline"><summary>其余 {disputes.length - visibleDisputes.length} 项争议</summary>
        {disputes.filter(item => !visibleDisputes.includes(item)).map((item,index) => <p key={index}><b>{item.topic}</b> · {item.status} · {item.resolution || item.offense || "待讨论"}</p>)}</details>}
      {asList(payload.risks).length > 0 && <details className="cv-depth-inline"><summary>查看全部风险</summary><ul>{asList(payload.risks).map((risk,index) => <li key={index}>{readable(risk)}</li>)}</ul></details>}
    </section>}

    {(unverified.length > 0 || evidence.length > 0 || payload.most_worth_verifying?.fact) && <section className="cv-depth-section" id="report-evidence">
      <div className="cv-depth-head"><div><span>03 / 证据</span><h3>哪些事实还需核实</h3></div></div>
      {payload.most_worth_verifying?.fact && <div className="cv-depth-key-risk"><strong>报告指出最值得先核实</strong>
        <p>{payload.most_worth_verifying.fact}</p>
        {payload.most_worth_verifying.method && <p>核实方法：{payload.most_worth_verifying.method}</p>}
        {payload.most_worth_verifying.impact && <p>若结果不同：{payload.most_worth_verifying.impact}</p>}
      </div>}
      {unverified.length > 0 && <div className="cv-depth-open-items">{unverified.map((item,index) => <div key={index}><span>待核实 {index + 1}</span><p>{readable(item)}</p></div>)}</div>}
      <div className="cv-depth-evidence-summary"><span><strong>{evidence.length}</strong> 条登记证据</span><span><strong>{verified.length}</strong> 条来源已核对或计算已验算</span><span><strong>{pending.length}</strong> 条其他证据状态</span></div>
      {evidence.length > 0 && <details className="cv-depth-inline"><summary>展开证据与来源状态</summary>
        <div className="cv-depth-evidence-list">{evidence.map((item,index) => <article key={item.id || index}>
          <strong>{item.title || item.id || "未命名证据"}</strong><span>{STATUS_TEXT[item.status] || item.status || "未标记"}</span>
          <p>来源：{item.source || "未标注"}{item.source_date ? ` · ${item.source_date}` : ""}</p>
          {item.limitations && <p>局限：{item.limitations}</p>}
        </article>)}</div></details>}
    </section>}

    {full && <section className="cv-depth-section cv-depth-full" id="report-deep">
      <div className="cv-depth-head"><div><span>04 / 完整论证</span><h3>按主题阅读全部记录</h3></div><p>以下章节按需展开，原文始终可查</p></div>
      <nav className="cv-depth-nav" aria-label="完整报告章节">
        {["全部方案与修订","专家观点与争议","风险与关键假设","证据来源","审查与镜鉴","报告原文"].map((label,index) =>
          <a key={label} href={`#report-detail-${index}`}>{label}</a>)}</nav>
      <details id="report-detail-0"><summary>全部方案与修订</summary>
        {plans.map((plan,index) => <article key={index}><h4>{planName(plan)} · V{plan.version}</h4><p>{plan.summary}</p>{plan.change_reason && <p>修订：{plan.change_reason}</p>}</article>)}
        {bundle.plans?.length > 0 && <details className="cv-depth-inline"><summary>查看完整方案版本记录</summary>
          {bundle.plans.map(plan => <article key={plan.id}><h4>{planName(plan)} · V{plan.version}</h4><pre>{readable(plan.body)}</pre>{plan.change_reason && <p>{plan.change_reason}</p>}</article>)}</details>}
      </details>
      <details id="report-detail-1"><summary>专家观点与全部争议</summary>
        {disputes.map((item,index) => <article key={index}><h4>{item.topic}</h4><p>状态：{item.status}</p>{item.offense && <p>质疑：{item.offense}</p>}{item.resolution && <p>裁决：{item.resolution}</p>}</article>)}
        <label className="cv-depth-filter">按发言角色筛选 <select className="cv-input" value={roleFilter} onChange={event => setRoleFilter(event.target.value)}>
          <option value="">全部角色</option>{speakers.map(id => <option key={id} value={id}>{messages.find(item => item.role_id === id)?.role_name || id}</option>)}
        </select></label>
        {messages.filter(message => !roleFilter || message.role_id === roleFilter).map(message => <article key={message.id}>
          <h4>{message.role_name || message.role_id || "系统"} · {message.kind}</h4>
          <p className="cv-depth-message-text">{readerText(message.content)}</p>
        </article>)}</details>
      <details id="report-detail-2"><summary>风险、失效条件与关键假设</summary>
        <pre>{readable({risks:payload.risks,failure_conditions:payload.failure_conditions,unverified:payload.unverified,open_questions:payload.open_questions})}</pre></details>
      <details id="report-detail-3"><summary>证据来源与引用</summary>
        <pre>{readable(payload.evidence)}</pre>{history.length > 0 && <details className="cv-depth-inline"><summary>历史案例 {history.length} 条</summary><pre>{readable(history)}</pre></details>}</details>
      <details id="report-detail-4"><summary>审查、复核与双镜鉴</summary>
        {reviews.map((item,index) => <article key={index}><h4>{item.reviewer_name || item.reviewer_id} · {item.verdict}</h4><p>{item.content}</p></article>)}
        {payload.lens && <pre>{readable(payload.lens)}</pre>}</details>
      <details id="report-detail-5"><summary>报告原文与完整数据</summary>
        <h4>Markdown 原文</h4><pre>{report.markdown || "旧报告没有保存 Markdown 原文"}</pre>
        <h4>原始结构化报告</h4><pre>{readable(payload)}</pre></details>
    </section>}
  </div>
}
