import { useState } from "react"
import { Activity, BookLock, ChevronDown, ChevronRight, MessageSquareText, Pencil, Save } from "lucide-react"
import { api, type Bundle } from "./api"

const LENS_ROLE_LABEL: Record<string, string> = {
  practice_strategy_advisor: "毛选方法论",
  historical_decision_researcher: "历史抉择",
}

const LENS_STATE_LABEL: Record<string, { label: string; tone: string }> = {
  STRUCTURED: { label: "结构化成功", tone: "border-emerald-200 bg-emerald-50 text-emerald-800" },
  REPAIRED: { label: "整理后可用", tone: "border-sky-200 bg-sky-50 text-sky-800" },
  PROSE_KEPT: { label: "保留原文（非 JSON）", tone: "border-border/60 bg-secondary/60 text-muted-foreground" },
  FAILED: { label: "失败", tone: "border-rose-200 bg-rose-50 text-rose-800" },
}

/// 双镜鉴调用留痕（V6.8 §11 审计 / §12 "原始发言可查"）。
///
/// 模型当时返回的原文一字不改地展示，解析状态并列展示，
/// 用户可以自己核对"AI 到底说了什么"和"系统怎么解析的"是否一致。
function LensRunPanel({ sessionId }: { sessionId: string }) {
  const [open, setOpen] = useState(false)
  const [runs, setRuns] = useState<any[] | null>(null)

  const toggle = async () => {
    const next = !open
    setOpen(next)
    if (next && runs === null) {
      try {
        const v = await api.lensRuns(sessionId)
        setRuns(v.runs || [])
      } catch {
        setRuns([])
      }
    }
  }

  return (
    <div className="cv-card">
      <div className="flex items-center justify-between">
        <div className="cv-h mb-0"><MessageSquareText className="h-3 w-3" /> 双镜鉴调用留痕</div>
        <button className="cv-btn cv-btn-ghost" onClick={toggle}>
          {open ? <ChevronDown className="h-3 w-3" /> : <ChevronRight className="h-3 w-3" />}
          {open ? "收起" : "展开"}
        </button>
      </div>
      {!open ? (
        <p className="cv-sub cv-muted">双镜鉴模式的每一次调用（含模型原文）都留在这里，供你核对。</p>
      ) : runs === null ? (
        <p className="cv-sub cv-muted">读取中…</p>
      ) : runs.length === 0 ? (
        <p className="cv-sub cv-muted">本场没有双镜鉴调用（标准模式不会调用镜鉴角色）。</p>
      ) : (
        <div className="mt-2 space-y-2">
          {runs.map(run => {
            const meta = LENS_STATE_LABEL[run.parse_state] || { label: run.parse_state, tone: "" }
            let skills: string[] = []
            try { skills = Array.isArray(run.skill_ids) ? run.skill_ids : JSON.parse(run.skill_ids || "[]") } catch { /* 旧数据无清单 */ }
            return (
              <div key={run.id} className="rounded-lg border border-border/60 bg-secondary/25 px-2.5 py-2">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="cv-chip">{LENS_ROLE_LABEL[run.role_id] || run.role_id}</span>
                  <span className="cv-chip">{run.round}</span>
                  <span className={`council-badge ${meta.tone}`}>{meta.label}</span>
                  <span className="cv-chip">{run.routed_by_model ? "模型选方法" : "本地规则选方法"}</span>
                  {skills.map((s: string) => <span key={s} className="cv-chip">{s}</span>)}
                </div>
                {run.raw_reply && (
                  <pre className="cv-mono mt-1.5 max-h-56 overflow-auto whitespace-pre-wrap rounded-md bg-secondary/40 p-2 text-[10px] leading-relaxed">
                    {run.raw_reply}
                  </pre>
                )}
                {run.parsed && run.parsed !== "null" && (
                  <details className="mt-1 text-[10px]">
                    <summary className="cursor-pointer text-muted-foreground">查看解析后的结构</summary>
                    <pre className="cv-mono mt-1 max-h-56 overflow-auto whitespace-pre-wrap rounded-md bg-secondary/40 p-2">{run.parsed}</pre>
                  </details>
                )}
                {run.prompt_snapshot && (
                  <details className="mt-1 text-[10px]">
                    <summary className="cursor-pointer text-muted-foreground">查看本次提示词</summary>
                    <pre className="cv-mono mt-1 max-h-56 overflow-auto whitespace-pre-wrap rounded-md bg-secondary/40 p-2">{run.prompt_snapshot}</pre>
                  </details>
                )}
                {run.error && <p className="mt-1 text-[10px] text-rose-700">调用失败：{run.error}</p>}
              </div>
            )
          })}
        </div>
      )}
    </div>
  )
}

function SkillSourcePanel({ sessionId }: { sessionId: string }) {
  const [open, setOpen] = useState(false)
  const [items, setItems] = useState<any[] | null>(null)
  const [used, setUsed] = useState<string[]>([])
  const toggle = async () => {
    if (!open && items === null) {
      try {
        const [sources, result] = await Promise.all([api.skillSources(), api.lensRuns(sessionId)])
        const ids = new Set<string>()
        for (const run of result.runs || []) {
          try { for (const id of Array.isArray(run.skill_ids) ? run.skill_ids : JSON.parse(run.skill_ids || "[]")) ids.add(id) } catch { /* 旧记录无 Skill 清单 */ }
        }
        setUsed([...ids])
        setItems(sources.items || [])
      } catch { setItems([]) }
    }
    setOpen(value => !value)
  }
  return <div className="cv-card"><div className="flex items-center justify-between"><div className="cv-h mb-0"><BookLock className="h-3 w-3" /> Skill 来源与版本</div>
    <button className="cv-btn cv-btn-ghost" onClick={toggle}>{open ? "收起" : "展开"}</button></div>
    {open && <div className="mt-2 space-y-2">{items === null ? <p className="cv-sub">读取中…</p> : used.length === 0
      ? <p className="cv-sub cv-muted">本场暂无已加载的双镜鉴 Skill。</p>
      : used.map(id => { const source = items.find(item => item.skill_id === id)
        return <div className="rounded-lg border border-border/60 p-2" key={id}><strong>{source?.display_name || id}</strong>
          <p className="cv-sub">{id} · {source?.version || "版本未登记"} · {source?.license || "许可证未登记"}</p>
          {source && <p className="cv-mono mt-1 break-all text-[10px] text-muted-foreground">{source.repo} @ {source.commit_sha}</p>}
        </div> })}</div>}
  </div>
}

export function AuditView({ bundle }: { bundle: Bundle }) {
  const [editing, setEditing] = useState(false)
  const [form, setForm] = useState({
    goal: bundle.contract?.goal || "",
    scope: bundle.contract?.scope || "",
    known_facts: bundle.contract?.known_facts || "",
    success_criteria: bundle.contract?.success_criteria || "",
    resources: bundle.contract?.resources || "",
    hard_constraints: bundle.contract?.hard_constraints || "",
    missing_info: bundle.contract?.missing_info || "",
  })
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState("")

  const calls = bundle.api_calls || []
  const failed = calls.filter((call: any) => call.status !== "OK").length
  const avgLatency = calls.length > 0
    ? Math.round(calls.reduce((sum: number, call: any) => sum + (call.latency_ms || 0), 0) / calls.length)
    : 0
  const models = [...new Set(calls.map((call: any) => call.actual_model).filter(Boolean))] as string[]

  const save = async () => {
    setSaving(true)
    setError("")
    try {
      await api.updateContract(bundle.session.id, form)
      setEditing(false)
    } catch (reason) {
      setError(String(reason))
    } finally {
      setSaving(false)
    }
  }

  return (
    <div className="space-y-3">
      <div className="cv-card">
        <div className="flex items-center justify-between">
          <div className="cv-h mb-0"><BookLock className="h-3 w-3" /> 决策契约（v{bundle.contract?.version ?? 1}）</div>
          <button className="cv-btn cv-btn-ghost" onClick={() => setEditing(value => !value)}>
            <Pencil className="h-3 w-3" /> {editing ? "取消" : "修改"}
          </button>
        </div>
        <div className="mt-2 rounded-lg border border-border/60 bg-secondary/25 px-2.5 py-2">
          <p className="cv-label">原始问题（不可篡改）</p>
          <p className="text-[11.5px] leading-relaxed">{bundle.session.issue_text}</p>
        </div>
        {editing ? (
          <div className="mt-2 space-y-1.5">
            {([
              ["goal", "真实目标"],
              ["scope", "范围（时间/地域/组织）"],
              ["known_facts", "已知事实（每行一条）"],
              ["success_criteria", "成功标准（每行一条）"],
              ["resources", "预算与资源"],
              ["hard_constraints", "硬约束（每行一条）"],
              ["missing_info", "缺失信息（每行一条）"],
            ] as const).map(([key, label]) => (
              <div key={key}>
                <label className="cv-label">{label}</label>
                <textarea
                  className="cv-textarea"
                  style={{ minHeight: key === "goal" ? 48 : 56 }}
                  value={(form as any)[key]}
                  onChange={event => setForm({ ...form, [key]: event.target.value })}
                />
              </div>
            ))}
            {error && <p className="text-[10.5px]" style={{ color: "var(--destructive)" }}>{error}</p>}
            <div className="flex justify-end gap-1.5">
              <button className="cv-btn cv-btn-ghost" onClick={() => setEditing(false)}>取消</button>
              <button className="cv-btn cv-btn-primary" disabled={saving} onClick={save}>
                <Save className="h-3 w-3" /> 保存为新版本
              </button>
            </div>
            <p className="text-[10px] leading-relaxed text-muted-foreground">
              修改会生成新版本，原始问题与历史版本保留。任何后续总结都不能悄悄改写最初目标。
            </p>
          </div>
        ) : (
          <div className="mt-2 grid grid-cols-2 gap-2">
            <Field label="真实目标" value={bundle.contract?.goal} />
            <Field label="范围" value={bundle.contract?.scope} />
            <Field label="预算与资源" value={bundle.contract?.resources} />
            <Field label="编辑者" value={bundle.contract?.edited_by} />
            <Field label="已知事实" value={bundle.contract?.known_facts} multiline />
            <Field label="成功标准" value={bundle.contract?.success_criteria} multiline />
            <Field label="硬约束" value={bundle.contract?.hard_constraints} multiline />
            <Field label="缺失信息" value={bundle.contract?.missing_info} multiline />
          </div>
        )}
      </div>

      <div className="cv-card">
        <div className="cv-h"><Activity className="h-3 w-3" /> 模型调用记录</div>
        <div className="mb-1.5 flex flex-wrap gap-1.5 text-[10px]">
          <span className="cv-chip">共 {calls.length} 次</span>
          <span className="cv-chip">失败 {failed} 次</span>
          <span className="cv-chip">平均 {(avgLatency / 1000).toFixed(1)} 秒</span>
          {models.map(model => <span key={model} className="cv-chip">{model}</span>)}
        </div>
        {calls.length === 0 ? (
          <p className="cv-sub cv-muted">还没有调用记录。</p>
        ) : (
          <table className="cv-table">
            <thead>
              <tr><th style={{ width: 120 }}>阶段</th><th style={{ width: 110 }}>角色</th><th>实际模型</th><th style={{ width: 64 }}>耗时</th><th style={{ width: 132 }}>状态</th></tr>
            </thead>
            <tbody>
              {calls.map((call: any, index: number) => (
                <tr key={index}>
                  <td className="cv-muted">{call.phase}</td>
                  <td className="cv-muted">{call.role_id}</td>
                  <td className="cv-mono">{call.actual_model || "—"}</td>
                  <td className="cv-num">{call.latency_ms ? `${(call.latency_ms / 1000).toFixed(1)}s` : "—"}</td>
                  <td>
                    <span className={`council-badge ${call.status === "OK" ? "border-emerald-200 bg-emerald-50 text-emerald-800" : "border-rose-200 bg-rose-50 text-rose-800"}`}>
                      {call.status}
                    </span>
                    {call.error && <p className="mt-0.5 line-clamp-3 text-[9.5px] leading-tight text-muted-foreground">{String(call.error).slice(0, 160)}</p>}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <p className="mt-1.5 text-[10px] leading-relaxed text-muted-foreground">
          不记录 Authorization 头；模型名称为接口真实返回的名字，不是我们写死的清单。
        </p>
      </div>

      <LensRunPanel sessionId={bundle.session.id} />
      <SkillSourcePanel sessionId={bundle.session.id} />

      {bundle.role_snapshot && (
        <div className="cv-card">
          <p className="cv-h">本场角色快照（冻结于 {new Date(bundle.role_snapshot.created_at * 1000).toLocaleString("zh-CN")}）</p>
          <div className="flex flex-wrap gap-1">
            {(bundle.role_snapshot.snapshot || [])
              .filter((role: any) => role.enabled === 1)
              .map((role: any) => (
                <span key={role.id} className="cv-chip">{role.name} · {role.prompt_version}</span>
              ))}
          </div>
          <p className="mt-1.5 text-[10px] leading-relaxed text-muted-foreground">
            改动角色设置不会影响历史会话，只对之后的会话生效。
          </p>
        </div>
      )}
    </div>
  )
}

function Field({ label, value, multiline }: { label: string; value?: string | null; multiline?: boolean }) {
  return (
    <div>
      <p className="cv-label">{label}</p>
      <p className={`${multiline ? "whitespace-pre-wrap" : ""} text-[11px] leading-relaxed`}>
        {value && String(value).trim() ? value : <span className="cv-muted">（未填写）</span>}
      </p>
    </div>
  )
}
