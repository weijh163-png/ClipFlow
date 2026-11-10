import { useEffect, useMemo, useState } from "react"
import { BookOpen, GitCompareArrows, Scale } from "lucide-react"
import { api, type Bundle } from "./api"
import { HistoryLensView } from "./history-view"

type LensRun = { role_id?: string; role?: string; round?: string; raw_reply?: string; text?: string; parse_state?: string; skill_ids?: string[] | string; skills?: string[]; error?: string }
const roles = [
  { id: "historical_decision_researcher", name: "历史决策研究员", short: "史", intro: "从历史选择、来源和代价中找提醒" },
  { id: "practice_strategy_advisor", name: "实践与战略决策顾问", short: "策", intro: "用本轮加载的方法分析现实行动" },
] as const
const display = (run: LensRun): string => run.text || run.raw_reply || run.error || "本轮没有可显示的回复"
const skillList = (run: LensRun): string[] => Array.isArray(run.skill_ids) ? run.skill_ids
  : typeof run.skill_ids === "string" ? (() => { try { return JSON.parse(run.skill_ids) } catch { return [] } })()
  : Array.isArray(run.skills) ? run.skills : []

export function DualLensView({ bundle, notify, onRemoveLens }: { bundle: Bundle; notify: (text: string, tone?: "info" | "error" | "ok") => void; onRemoveLens: (roleId: string) => void }) {
  const [savedRuns, setSavedRuns] = useState<LensRun[]>([])
  const [loadError, setLoadError] = useState("")
  useEffect(() => {
    let alive = true
    api.lensRuns(bundle.session.id).then(result => { if (alive) { setSavedRuns(result.runs || []); setLoadError("") } })
      .catch(error => { if (alive) setLoadError(`读取双镜鉴记录失败：${String(error)}`) })
    return () => { alive = false }
  }, [bundle.session.id, bundle.messages.length, bundle.session.status])
  const lens = bundle.report?.content?.lens
  const groupRuns: LensRun[] = useMemo(() => bundle.messages.filter(message =>
    message.kind === "discussion_turn" && roles.some(role => role.id === message.role_id)).map(message => ({
      role_id: message.role_id || "", round: `联合群聊第 ${message.meta?.discussion_round || "?"} 轮`, text: message.content,
      parse_state: "PROSE_KEPT",
    })), [bundle.messages])
  const runs: LensRun[] = useMemo(() => [...(savedRuns.length > 0 ? savedRuns : Array.isArray(lens?.rounds) ? lens.rounds : []), ...groupRuns], [savedRuns, lens, groupRuns])
  const hasLens = runs.length > 0 || Boolean(lens)
  const lensRuns = bundle.discussion_runs?.filter(item => item.kind === "LENS_HANDOFF" || item.kind === "JOINT_GROUP") || []
  return <div className="cv-dual-page">
    <div className="cv-dual-heading"><div><p className="cv-eyebrow">双镜鉴复议</p><h2>两个视角，分别判断</h2><p>本议题的镜鉴真实发言、方法与状态都保留；各次复议来源见下方版本记录。</p></div>
      <span className="cv-chip">{hasLens ? `${runs.length} 条历史记录` : "尚无记录"}</span></div>
    {lensRuns.length > 0 && <div className="cv-card"><p className="cv-h">复议来源与版本</p>
      {lensRuns.map(item => <p key={item.id} className="cv-sub">{item.kind === "LENS_HANDOFF" ? "独立复议" : "联合群聊"}基于专家方案 V{item.source_version} · {item.status === "RUNNING" ? "正在讨论" : item.output_version ? `形成 V${item.output_version}` : `未形成新版本：${item.error || item.status}`}</p>)}
      {bundle.discussion_participants?.filter(item => item.active === 1 && roles.some(role => role.id === item.role_id)).map(item => <button key={item.role_id} className="cv-btn" onClick={() => onRemoveLens(item.role_id)}>
        {item.role_id === "historical_decision_researcher" ? "历史决策研究员" : "实践与战略决策顾问"}退出后续讨论
      </button>)}
    </div>}
    {loadError && <p className="cv-dual-error" role="alert">{loadError}</p>}
    {!hasLens && <div className="cv-card"><p className="cv-h">本轮尚未启用双镜鉴</p><p className="cv-sub">标准专家模式不会自动调用这两位角色。要使用双镜鉴，请在议题启动前选择“专家 + 双镜鉴复议”或“双镜鉴独立决策”。</p></div>}
    <div className="cv-dual-grid">{roles.map(role => {
      const own = runs.filter(run => (run.role_id || run.role) === role.id && run.round !== "方法路由")
      const first = own.find(run => run.round === "独立初稿")
      const revision = own.find(run => run.round === "定向修订")
      const skills = [...new Set(own.flatMap(skillList))]
      const models = [...new Set(bundle.messages.filter(message => message.role_id === role.id && message.model).map(message => message.model))]
      const failed = own.length > 0 && own.every(run => run.parse_state === "FAILED" || Boolean(run.error))
      const joint = own.filter(run => run.round?.startsWith("联合群聊"))
      return <section key={role.id} className="cv-dual-role">
        <div className="cv-dual-role-head"><span>{role.short}</span><div><h3>{role.name}</h3><p>{role.intro}</p></div></div>
        <div className={`cv-dual-status ${failed ? "is-failed" : ""}`}>{own.length === 0 ? "尚未发言" : failed ? "调用未成功" : `${own.filter(run => run.parse_state !== "FAILED").length} 轮发言已保存`}</div>
        {models.length > 0 && <p className="cv-dual-model">实际模型：{models.join(" · ")}</p>}
        <LensText title="独立判断" run={first} />
        <LensText title="修订后的判断" run={revision} />
        {joint.length > 0 && <details className="cv-depth-inline"><summary>联合群聊发言（{joint.length}）</summary>
          {joint.map((run,index) => <div key={index} className="cv-dual-text"><strong>{run.round}</strong><p>{display(run)}</p></div>)}
        </details>}
        <div className="cv-dual-skills"><strong>{role.id === "practice_strategy_advisor" ? "本轮实际加载的 Skill" : "本轮使用的方法"}</strong>
          <p>{skills.length > 0 ? skills.join(" · ") : "暂无加载记录"}</p></div>
      </section>
    })}</div>
    {hasLens && <section className="cv-dual-bottom"><div className="cv-dual-section-title"><GitCompareArrows size={16} /><h3>交叉质询与观点修订</h3></div>
      {runs.filter(run => ["交叉质询", "定向修订"].includes(run.round || "")).length === 0
        ? <p className="cv-sub">还没有交叉质询或修订记录。</p>
        : runs.filter(run => ["交叉质询", "定向修订"].includes(run.round || "")).map((run, index) =>
          <div className="cv-dual-round" key={index}><span>{run.round} · {roles.find(role => role.id === (run.role_id || run.role))?.name || run.role_id || run.role}</span><p>{display(run)}</p></div>)}
      {lens?.changed === false && <p className="cv-dual-difference">原方案保留：{lens.keep_reason || "本轮复议没有形成需要修改原方案的新依据。"}</p>}
      {lens?.changed === true && <p className="cv-dual-difference">复议方案已调整原专家方案；原方案和版本记录仍保留在报告及审计中。</p>}
      {lens?.final_recommendation && <div className="cv-dual-final"><Scale size={16} /><div><strong>统一推荐</strong><p>{lens.final_recommendation}</p></div></div>}
      {Array.isArray(lens?.failures) && lens.failures.length > 0 && <div className="cv-dual-failures"><strong>未完成的环节</strong><p>{lens.failures.join("；")}</p></div>}
    </section>}
    <details className="cv-dual-history"><summary><BookOpen size={15} /> 查看历史案例与来源核验</summary>
      <HistoryLensView sessionId={bundle.session.id} issueText={bundle.session.issue_text} onToast={notify} />
    </details>
  </div>
}

function LensText({ title, run }: { title: string; run?: LensRun }) {
  return <div className="cv-dual-text"><strong>{title}</strong><p>{run ? display(run) : "暂无记录"}</p></div>
}
