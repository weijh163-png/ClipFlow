import { useEffect, useMemo, useState, type ReactNode } from "react"
import { open } from "@tauri-apps/plugin-dialog"
import {
  AlertTriangle, FlaskConical, Paperclip, Plus, RefreshCw, ShieldCheck, X,
} from "lucide-react"
import { api, type ModelStatus, type Role } from "./api"
import ModelScanPanel from './model-scan-panel'

type Notify = (text: string, tone?: "info" | "error" | "ok") => void

function Overlay({ children, onClose, wide }: { children: ReactNode; onClose: () => void; wide?: boolean }) {
  return (
    <div className="cv-overlay" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
      <div className={`cv-modal ${wide ? "wide" : ""}`}>{children}</div>
    </div>
  )
}

// ── 新建议题 ────────────────────────────────────────────────

export function NewSessionDialog({
  open: isOpen, onClose, onCreated, notify,
}: { open: boolean; onClose: () => void; onCreated: (id: string) => void; notify: Notify }) {
  const [issue, setIssue] = useState("")
  const [goal, setGoal] = useState("")
  const [background, setBackground] = useState("")
  const [scope, setScope] = useState("")
  const [constraints, setConstraints] = useState("")
  const [files, setFiles] = useState<string[]>([])
  const [clip, setClip] = useState("")
  const [includeClip, setIncludeClip] = useState(false)
  // 第十一章：不再要求每次勾选授权。配置好模型、点开始，就是同意。
  const [consent] = useState(true)
  const [mode, setMode] = useState("STANDARD_EXPERT")
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")

  useEffect(() => {
    if (!isOpen) return
    setError("")
  }, [isOpen])

  if (!isOpen) return null

  const pickFiles = async () => {
    const picked = await open({ multiple: true, title: "选择参考资料（只读，会登记文件哈希）" })
    if (!picked) return
    const list = Array.isArray(picked) ? picked : [picked]
    setFiles(prev => [...new Set([...prev, ...list])].slice(0, 8))
  }

  const submit = async () => {
    setBusy(true)
    setError("")
    try {
      const id = await api.createSession({
        issue, goal, background, scope, constraints,
        attachments: files,
        include_clipboard: includeClip,
        clipboard_text: includeClip ? clip : "",
        consent,
        decision_mode: mode,
      })
      setIssue(""); setGoal(""); setBackground(""); setScope(""); setConstraints("")
      setFiles([]); setClip(""); setIncludeClip(false); setMode("STANDARD_EXPERT")
      onCreated(id)
    } catch (reason) {
      setError(String(reason))
    } finally {
      setBusy(false)
    }
  }

  const chars = issue.length + goal.length + background.length + scope.length + constraints.length + (includeClip ? clip.length : 0)

  return (
    <Overlay onClose={onClose} wide>
      <div className="cv-modal-head">
        <div>
          <p className="text-[13px] font-semibold">新建议题</p>
          <p className="mt-0.5 text-[10.5px] leading-relaxed text-muted-foreground">
            一句话就能开始。填得越具体，契约越准，返工越少。
          </p>
        </div>
        <button className="cv-btn cv-btn-ghost" onClick={onClose}><X className="h-3.5 w-3.5" /></button>
      </div>

      <div className="cv-modal-body space-y-2.5">
        <div>
          <label className="cv-label">议题（必填）</label>
          <textarea
            className="cv-textarea"
            style={{ minHeight: 58 }}
            placeholder="例如：客户要求账期从 30 天延到 90 天，这笔 200 万的单要不要接？"
            value={issue}
            onChange={event => setIssue(event.target.value)}
          />
        </div>
        <div className="cv-grid2">
          <div>
            <label className="cv-label">你真正想要的产出</label>
            <input className="cv-input" placeholder="例如：一个可执行的接单条件与现金测算" value={goal} onChange={event => setGoal(event.target.value)} />
          </div>
          <div>
            <label className="cv-label">范围（时间/地域/组织）</label>
            <input className="cv-input" placeholder="例如：2027 财年，华东区" value={scope} onChange={event => setScope(event.target.value)} />
          </div>
        </div>
        <div>
          <label className="cv-label">背景与已知事实</label>
          <textarea
            className="cv-textarea"
            placeholder="一行一条：可用现金 80 万；客户去年回款平均 75 天；融资成本年化 6%…"
            value={background}
            onChange={event => setBackground(event.target.value)}
          />
        </div>
        <div>
          <label className="cv-label">硬约束</label>
          <textarea
            className="cv-textarea"
            style={{ minHeight: 46 }}
            placeholder="一行一条：不能新增银行贷款；不接受低于 22% 毛利…"
            value={constraints}
            onChange={event => setConstraints(event.target.value)}
          />
        </div>

        <div className="rounded-lg border border-border/60 bg-secondary/25 p-2">
          <div className="flex items-center gap-1.5">
            <Paperclip className="h-3 w-3" />
            <span className="text-[11px] font-medium">参考资料</span>
            <button className="cv-btn cv-btn-ghost ml-auto" onClick={pickFiles}>选择文件</button>
          </div>
          {files.length === 0 ? (
            <p className="mt-1 text-[10px] leading-relaxed text-muted-foreground">
              文本类文件（txt/md/csv）会读取前 12000 字符；其它格式只登记哈希，不假装读到了内容。
            </p>
          ) : (
            <div className="mt-1 space-y-1">
              {files.map(path => (
                <div key={path} className="flex items-center gap-1.5 text-[10.5px]">
                  <span className="truncate">{path}</span>
                  <button className="cv-btn cv-btn-ghost ml-auto" onClick={() => setFiles(files.filter(item => item !== path))}>
                    <X className="h-2.5 w-2.5" />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>

        <div className="rounded-lg border border-border/60 bg-secondary/25 p-2">
          <label className="flex items-center gap-1.5 text-[11px] font-medium">
            <input type="checkbox" checked={includeClip} onChange={event => setIncludeClip(event.target.checked)} />
            我只导入下面这段剪贴板内容
          </label>
          {includeClip && (
            <textarea
              className="cv-textarea mt-1.5"
              placeholder="把要参与讨论的剪贴板内容粘贴到这里（Ctrl+V）。不会自动读取你的剪贴板历史。"
              value={clip}
              onChange={event => setClip(event.target.value)}
            />
          )}
          <p className="mt-1 text-[10px] leading-relaxed text-muted-foreground">
            默认不上传剪贴板历史、数据库、原始 Excel 或客户资料；这里粘贴什么就只发送什么。
          </p>
        </div>

        <div className="rounded-lg border border-border/60 bg-secondary/25 p-2">
          <p className="text-[10.5px] font-medium">决策模式</p>
          <div className="mt-1.5 space-y-1">
            {[
              { id: "STANDARD_EXPERT", name: "标准专家决策（默认）", desc: "常规专家委员会讨论，最快出结论。" },
              { id: "EXPERT_PLUS_DUAL_REVIEW", name: "专家 + 双镜鉴复议", desc: "先出专家方案，再由毛选方法论和历史抉择两个视角分别复审、互相挑刺后合并。" },
              { id: "DUAL_LENS_ONLY", name: "双镜鉴独立决策", desc: "跳过常规专家流程，由两个镜鉴视角独立分析、交叉讨论后直接出方案。" },
            ].map(item => (
              <label key={item.id} className="flex items-start gap-1.5 text-[10.5px] leading-relaxed">
                <input
                  type="radio"
                  name="decision-mode"
                  className="mt-0.5"
                  checked={mode === item.id}
                  onChange={() => setMode(item.id)}
                />
                <span>
                  <span className="font-medium">{item.name}</span>
                  <span className="block text-[10px] text-muted-foreground">{item.desc}</span>
                </span>
              </label>
            ))}
          </div>
        </div>

        <div className="rounded-lg border border-border/60 bg-secondary/25 p-2">
          <p className="text-[10.5px] font-medium">将要发送给免费模型的内容</p>
          <ul className="mt-1 space-y-0.5 text-[10px] leading-relaxed text-muted-foreground">
            <li>· 议题 / 目标 / 背景 / 约束：约 {chars} 字</li>
            <li>· 附件 {files.length} 个（文本类取前 12000 字符，其它仅元数据）</li>
            <li>· 剪贴板：{includeClip ? `是（${clip.length} 字）` : "否"}</li>
            <li>· 服务商：OpenRouter 免费模型队列（不会自动使用任何收费模型）</li>
          </ul>
          <p className="mt-1.5 text-[10px] leading-relaxed text-muted-foreground">
            以上内容只发送给你在设置里配置的 OpenRouter 免费模型，不会自动改用收费模型，
            也不会把你没勾选的本地资料带出去。开始讨论即表示同意本次发送。
          </p>
        </div>

        {error && (
          <p className="flex items-start gap-1.5 rounded-lg border px-2 py-1.5 text-[10.5px] leading-relaxed"
            style={{ borderColor: "color-mix(in oklab, var(--destructive) 40%, var(--border))", color: "var(--destructive)" }}>
            <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" /> {error}
          </p>
        )}
      </div>

      <div className="cv-modal-foot">
        <span className="mr-auto text-[10px] text-muted-foreground">建立后仍需点「开始讨论」，不会自动消耗额度。</span>
        <button className="cv-btn" onClick={onClose}>取消</button>
        <button className="cv-btn cv-btn-primary" disabled={busy || issue.trim().length < 4} onClick={submit}>
          {busy ? "正在建立…" : "建立议题"}
        </button>
      </div>
    </Overlay>
  )
}

// ── 角色设置 ────────────────────────────────────────────────

export function RolesDialog({ open: isOpen, onClose, notify }: { open: boolean; onClose: () => void; notify: Notify }) {
  const [roles, setRoles] = useState<Role[]>([])
  const [expanded, setExpanded] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [draft, setDraft] = useState({ name: "", duty: "", capability: "", system_prompt: "" })
  const [adding, setAdding] = useState(false)
  const [overrideDraft, setOverrideDraft] = useState<Record<string, string>>({})
  const [fallback, setFallback] = useState("fail")
  // V6.8 复盘：读取失败时必须在弹层内显式报错，不能只弹 toast 后留一屏"（空）"，
  // 否则"读取失败"会被用户看成"角色库是空的/页面空白"。
  const [loadError, setLoadError] = useState("")

  const load = async () => {
    try {
      const [roleList, prefs] = await Promise.all([api.listRoles(), api.getPreferences()])
      setRoles(roleList)
      setLoadError("")
      setFallback(prefs.override_fallback || "fail")
      const next: Record<string, string> = {}
      for (const role of roleList) next[role.id] = role.model_override || ""
      setOverrideDraft(next)
    } catch (error) {
      setLoadError(String(error))
      notify(`读取角色失败：${String(error)}`, "error")
    }
  }

  useEffect(() => { if (isOpen) void load() }, [isOpen])

  const groups = useMemo(() => ({
    process: roles.filter(role => role.kind === "process"),
    domain: roles.filter(role => role.kind === "domain"),
    thinking: roles.filter(role => role.kind === "thinking_expert"),
    // V6.8 复盘：毛选方法论 / 历史抉择两个镜鉴角色是 kind='lens'，
    // 之前被分组过滤整组丢弃，用户在角色库里看不到它们。
    lens: roles.filter(role => role.kind === "lens"),
    custom: roles.filter(role => role.kind === "custom"),
  }), [roles])

  const GROUP_LABEL: Record<string, string> = {
    process: "流程角色（始终参与）",
    domain: "领域专家（默认关闭）",
    thinking: "思维与决策专家（按需参与）",
    lens: "镜鉴角色（由「专家 + 双镜鉴复议」/「双镜鉴独立决策」模式启用；标准模式不调用）",
    custom: "自定义角色",
  }

  if (!isOpen) return null

  const toggle = async (role: Role) => {
    setBusy(true)
    try {
      await api.saveRole({ id: role.id, enabled: role.enabled !== 1 })
      await load()
    } catch (error) {
      notify(String(error), "error")
    } finally { setBusy(false) }
  }

  const saveOverride = async (role: Role) => {
    const value = (overrideDraft[role.id] ?? "").trim()
    setBusy(true)
    try {
      await api.saveRole({ id: role.id, model_override: value })
      await load()
      notify(value ? `${role.name} 将固定使用 ${value}（不可用时按回退策略处理）` : `${role.name} 已恢复自动免费队列`, "ok")
    } catch (error) {
      notify(String(error), "error")
    } finally { setBusy(false) }
  }

  const saveDispatchMode = async (role: Role, dispatchMode: "AUTO" | "MANUAL") => {
    setBusy(true)
    try {
      await api.saveRole({ id: role.id, dispatch_mode: dispatchMode })
      await load()
      notify(dispatchMode === "AUTO" ? `${role.name} 可由本地规则按需调度` : `${role.name} 仅在你邀请后加入下一轮讨论`, "ok")
    } catch (error) {
      notify(String(error), "error")
    } finally { setBusy(false) }
  }

  const saveFallback = async (value: string) => {
    setBusy(true)
    try {
      await api.setPreference("override_fallback", value)
      setFallback(value)
      notify(value === "auto" ? "指定模型不可用时将回退到自动免费队列（调用记录会标注）" : "指定模型不可用时将明确失败，不擅自换模型", "ok")
    } catch (error) {
      notify(String(error), "error")
    } finally { setBusy(false) }
  }

  const addRole = async () => {
    if (!draft.name.trim() || !draft.system_prompt.trim()) {
      notify("角色名与提示词必填", "error")
      return
    }
    setBusy(true)
    try {
      await api.saveRole({
        id: `custom_${Date.now().toString(36)}`,
        ...draft,
        duty: draft.duty || "自定义专家",
      })
      setDraft({ name: "", duty: "", capability: "", system_prompt: "" })
      setAdding(false)
      await load()
      notify("已新增角色（仅对本会话之后生效）", "ok")
    } catch (error) {
      notify(String(error), "error")
    } finally { setBusy(false) }
  }

  return (
    <Overlay onClose={onClose} wide>
      <div className="cv-modal-head">
        <div>
          <p className="text-[13px] font-semibold">角色库</p>
          <p className="mt-0.5 text-[10.5px] leading-relaxed text-muted-foreground">
            角色是本地提示词配置，不是独立模型进程。启用领域专家会增加调用次数（每个约 1 次）。
          </p>
        </div>
        <button className="cv-btn cv-btn-ghost" onClick={onClose}><X className="h-3.5 w-3.5" /></button>
      </div>
      <div className="cv-modal-body space-y-3">
        {loadError && (
          <div className="rounded-lg border px-2 py-1.5" style={{ borderColor: "color-mix(in oklab, var(--destructive) 40%, var(--border))" }}>
            <p className="flex items-center gap-1.5 text-[11px] font-medium" style={{ color: "var(--destructive)" }}>
              <AlertTriangle className="h-3 w-3 shrink-0" /> 角色库读取失败
            </p>
            <p className="mt-0.5 text-[10.5px] leading-relaxed text-muted-foreground">{loadError}</p>
            <button className="cv-btn cv-btn-ghost mt-1" disabled={busy} onClick={() => void load()}>重试</button>
          </div>
        )}
        {(["process", "domain", "thinking", "lens", "custom"] as const).map(key => (
          <div key={key}>
            <p className="cv-label">{GROUP_LABEL[key]}</p>
            <div className="space-y-1">
              {groups[key].map(role => (
                <div key={role.id} className="rounded-lg border border-border/60 bg-secondary/20 px-2 py-1.5">
                  <div className="flex items-start gap-2">
                    <div className="min-w-0 flex-1">
                      <p className="text-[11.5px] font-medium">
                        {role.name}
                        <span className="cv-chip ml-1.5">{role.phases || "按需"}</span>
                        {role.builtin === 1 && <span className="cv-chip ml-1">内置</span>}
                        {role.model_override && <span className="cv-chip ml-1">固定 {role.model_override}</span>}
                        {role.kind === "thinking_expert" && <span className="cv-chip ml-1">{role.dispatch_mode === "MANUAL" ? "仅手动邀请" : "智能调度"}</span>}
                      </p>
                      <p className="mt-0.5 text-[10px] leading-relaxed text-muted-foreground">{role.duty}</p>
                    </div>
                    <label className="flex shrink-0 items-center gap-1 text-[10px] text-muted-foreground">
                      <input type="checkbox" disabled={busy} checked={role.enabled === 1} onChange={() => toggle(role)} />
                      启用
                    </label>
                    <button className="cv-btn cv-btn-ghost shrink-0" onClick={() => setExpanded(expanded === role.id ? null : role.id)}>
                      {expanded === role.id ? "收起" : "提示词"}
                    </button>
                  </div>
                  {expanded === role.id && (
                    <div className="mt-1.5 space-y-1.5">
                      <pre className="cv-mono max-h-52 overflow-auto whitespace-pre-wrap rounded-md bg-secondary/50 p-2 leading-relaxed">
                        {role.system_prompt}
                      </pre>
                      <div className="flex items-center gap-1.5">
                        <input
                          className="cv-input flex-1"
                          placeholder="模型覆盖：留空=自动免费队列；仅接受 :free 端点"
                          value={overrideDraft[role.id] ?? ""}
                          onChange={event => setOverrideDraft({ ...overrideDraft, [role.id]: event.target.value })}
                        />
                        <button className="cv-btn shrink-0" disabled={busy} onClick={() => saveOverride(role)}>保存覆盖</button>
                      </div>
                      <p className="text-[10px] leading-relaxed text-muted-foreground">
                        固定后该角色的每次调用都直连指定免费模型；不可用时按下方回退策略处理，不会无提示换模型。
                      </p>
                      {role.kind === "thinking_expert" && (
                        <label className="flex items-center gap-2 text-[10.5px] text-muted-foreground">
                          调用方式
                          <select className="cv-input flex-1" disabled={busy} value={role.dispatch_mode || "AUTO"}
                            onChange={event => void saveDispatchMode(role, event.target.value as "AUTO" | "MANUAL")}>
                            <option value="AUTO">智能调度（有增量价值才入场）</option>
                            <option value="MANUAL">仅手动邀请</option>
                          </select>
                        </label>
                      )}
                    </div>
                  )}
                </div>
              ))}
              {groups[key].length === 0 && <p className="text-[10.5px] text-muted-foreground">（空）</p>}
            </div>
          </div>
        ))}

        {adding ? (
          <div className="rounded-lg border border-border/60 p-2 space-y-1.5">
            <input className="cv-input" placeholder="角色名，例如：银行信贷专员" value={draft.name} onChange={event => setDraft({ ...draft, name: event.target.value })} />
            <input className="cv-input" placeholder="职责一句话" value={draft.duty} onChange={event => setDraft({ ...draft, duty: event.target.value })} />
            <input className="cv-input" placeholder="能力标签，例如：授信|风控|担保" value={draft.capability} onChange={event => setDraft({ ...draft, capability: event.target.value })} />
            <textarea className="cv-textarea" placeholder="系统提示词（必须包含‘区分事实/假设/推论’等基础要求）" value={draft.system_prompt} onChange={event => setDraft({ ...draft, system_prompt: event.target.value })} />
            <div className="flex justify-end gap-1.5">
              <button className="cv-btn cv-btn-ghost" onClick={() => setAdding(false)}>取消</button>
              <button className="cv-btn cv-btn-primary" disabled={busy} onClick={addRole}>确认新增</button>
            </div>
          </div>
        ) : (
          <button className="cv-btn" onClick={() => setAdding(true)}><Plus className="h-3 w-3" /> 新增自定义角色</button>
        )}

        <p className="text-[10px] leading-relaxed text-muted-foreground">
          内置角色的提示词不可修改（保证历史可复现），只能启停；自定义角色可随时删除。
          自动创建的角色必须经你确认才入库。
        </p>

        <div className="rounded-lg border border-border/60 p-2">
          <p className="cv-label">指定模型不可用时的回退策略</p>
          <div className="mt-1 flex gap-1.5">
            <button
              className={`cv-btn ${fallback === "fail" ? "cv-btn-primary" : ""}`}
              disabled={busy}
              onClick={() => saveFallback("fail")}
            >
              明确失败（默认）
            </button>
            <button
              className={`cv-btn ${fallback === "auto" ? "cv-btn-primary" : ""}`}
              disabled={busy}
              onClick={() => saveFallback("auto")}
            >
              回退自动免费队列
            </button>
          </div>
          <p className="mt-1 text-[10px] leading-relaxed text-muted-foreground">
            「明确失败」：角色指定的免费模型暂不可用时，本轮直接报错并说明原因，不擅自更换模型。
            「回退自动队列」：按自动免费队列继续，群聊消息与调用记录（dc_api_calls）都会标注实际用的模型。
          </p>
        </div>
      </div>
      <div className="cv-modal-foot">
        <button className="cv-btn" onClick={onClose}>关闭</button>
      </div>
    </Overlay>
  )
}

// ── 模型状态 ────────────────────────────────────────────────

export function ModelDialog({
  open: isOpen, status, onClose, onRefresh,
}: { open: boolean; status: ModelStatus | null; onClose: () => void; onRefresh: () => void }) {
  if (!isOpen) return null
  return (
    <Overlay onClose={onClose}>
      <div className="cv-modal-head">
        <div>
          <p className="text-[13px] font-semibold">模型连接状态</p>
          <p className="mt-0.5 text-[10.5px] text-muted-foreground">{status?.provider === "deepseek" ? "当前为 DeepSeek 官方 API：只会使用 AI 设置中明确选择的模型；默认 Flash，不会自动切换 Pro。模型测试或开始会议后按官方账户计费。" : "当前为 OpenRouter：只测试与使用公开零价模型；动态路由不会固定给专家。"}</p>
        </div>
        <button className="cv-btn cv-btn-ghost" onClick={onClose}><X className="h-3.5 w-3.5" /></button>
      </div>
      <div className="cv-modal-body space-y-2">
        <div className="flex items-center gap-1.5">
          <span className={`h-2 w-2 rounded-full ${status?.usable ? "bg-emerald-500" : "bg-amber-500"}`} />
          <span className="text-[11.5px] font-medium">{status?.usable ? "可用" : "不可用 / 未确认"}</span>
          <button className="cv-btn cv-btn-ghost ml-auto" onClick={onRefresh}><RefreshCw className="h-3 w-3" /> 重新检查</button>
        </div>
        <ModelScanPanel />
        <Row label="服务商" value={status?.provider || "—"} />
        <Row label="服务默认模型" value={status?.active_model || "—"} />
        <Row label="密钥状态" value={status?.key_ok ? "已配置" : "未配置或无效"} />
        <Row label="额度耗尽" value={status?.quota_exhausted ? "是" : "否"} />
        <Row label="已用 / 上限" value={`${status?.usage ?? "—"} / ${status?.limit ?? "未知"}`} />
        <Row label="服务默认队列" value={(status?.routes || []).join(" → ") || "—"} />
        {status?.error && <Row label="接口反馈" value={status.error} />}
        {status?.message && <p className="cv-quote">{status.message}</p>}
        {status?.data_policy && <p className="text-[10px] leading-relaxed text-muted-foreground">{status.data_policy}</p>}
        <p className="text-[10px] leading-relaxed text-muted-foreground">
          额度与模型可用性由服务商决定，界面显示的是本次真实检查结果，不是写死的承诺。
        </p>
      </div>
      <div className="cv-modal-foot"><button className="cv-btn" onClick={onClose}>关闭</button></div>
    </Overlay>
  )
}

function Row({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex gap-2 border-b border-dashed border-border/50 py-1 text-[11px] last:border-0">
      <span className="w-24 shrink-0 text-muted-foreground">{label}</span>
      <span className="min-w-0 break-all">{value}</span>
    </div>
  )
}

// ── 对照评测 ────────────────────────────────────────────────

export function EvalDialog({ open: isOpen, onClose, notify }: { open: boolean; onClose: () => void; notify: Notify }) {
  const [cases, setCases] = useState<any[]>([])
  const [results, setResults] = useState<any[]>([])
  const [category, setCategory] = useState("全部")
  const [busy, setBusy] = useState<string | null>(null)

  const load = async () => {
    try {
      const [caseList, resultList] = await Promise.all([api.evalCases(), api.evalResults()])
      setCases(caseList)
      setResults(resultList)
    } catch (error) {
      notify(`读取评测数据失败：${String(error)}`, "error")
    }
  }

  useEffect(() => { if (isOpen) { void load(); const timer = window.setInterval(load, 6000); return () => window.clearInterval(timer) } }, [isOpen])

  if (!isOpen) return null

  const filtered = category === "全部" ? cases : cases.filter(item => item.category === category)
  const run = async (caseId: string, mode: string) => {
    setBusy(`${caseId}-${mode}`)
    try {
      await api.evalRun(caseId, mode)
      notify(`${caseId} / ${mode} 已开始，约需 1~5 分钟`)
    } catch (error) {
      notify(String(error), "error")
    } finally {
      setBusy(null)
    }
  }

  const scoreOf = (caseId: string, mode: string) => {
    const hit = results.find(item => item.case_id === caseId && item.mode === mode)
    return hit ? Math.round(hit.score) : null
  }

  return (
    <Overlay onClose={onClose} wide>
      <div className="cv-modal-head">
        <div>
          <p className="text-[13px] font-semibold">A / B / C 对照评测</p>
          <p className="mt-0.5 text-[10.5px] leading-relaxed text-muted-foreground">
            30 个可复核案例。三种模式：单模型直答 / 固定群聊 / 完整委员会。
          </p>
        </div>
        <button className="cv-btn cv-btn-ghost" onClick={onClose}><X className="h-3.5 w-3.5" /></button>
      </div>
      <div className="cv-modal-body space-y-2">
        <div className="flex flex-wrap items-center gap-1.5">
          {["全部", "财务", "技术", "经营"].map(item => (
            <button key={item} className={`cv-btn ${category === item ? "cv-btn-primary" : ""}`} onClick={() => setCategory(item)}>{item}</button>
          ))}
          <span className="ml-auto text-[10px] text-muted-foreground">
            每跑一项会真实调用模型，请注意免费额度。分数为关键词覆盖粗筛，不能替代人工评审。
          </span>
        </div>

        <table className="cv-table">
          <thead>
            <tr>
              <th style={{ width: 46 }}>编号</th>
              <th>议题</th>
              <th style={{ width: 92 }}>单模型</th>
              <th style={{ width: 92 }}>固定群聊</th>
              <th style={{ width: 98 }}>完整委员会</th>
            </tr>
          </thead>
          <tbody>
            {filtered.map(item => (
              <tr key={item.id}>
                <td className="cv-mono">{item.id}</td>
                <td>
                  <p>{item.issue}</p>
                  <p className="mt-0.5 text-[9.5px] leading-relaxed text-muted-foreground">参考：{item.reference}</p>
                </td>
                {(["single", "chat", "council"] as const).map(mode => {
                  const value = scoreOf(item.id, mode)
                  const running = busy === `${item.id}-${mode}`
                  return (
                    <td key={mode}>
                      <button
                        className="cv-btn"
                        disabled={Boolean(busy)}
                        onClick={() => run(item.id, mode)}
                      >
                        {running ? <RefreshCw className="h-2.5 w-2.5 animate-spin" /> : <FlaskConical className="h-2.5 w-2.5" />}
                        {value === null ? "运行" : `${value} 分`}
                      </button>
                    </td>
                  )
                })}
              </tr>
            ))}
          </tbody>
        </table>

        {results.length > 0 && (
          <div>
            <p className="cv-label">已有结果（{results.length}）</p>
            <table className="cv-table">
              <thead><tr><th>案例</th><th>模式</th><th>得分</th><th>耗时</th><th>模型</th></tr></thead>
              <tbody>
                {results.map((item, index) => (
                  <tr key={index}>
                    <td className="cv-mono">{item.case_id}</td>
                    <td>{item.mode}</td>
                    <td className="cv-num">{Math.round(item.score)}</td>
                    <td className="cv-num">{(item.latency_ms / 1000).toFixed(0)}s</td>
                    <td className="cv-mono">{item.model || "—"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}

        <p className="text-[10px] leading-relaxed text-muted-foreground">
          <ShieldCheck className="mr-1 inline h-2.5 w-2.5" />
          评测会话与你的真实议题分开存放（internal 标记），不会出现在左侧会话列表里。
        </p>
      </div>
      <div className="cv-modal-foot">
        <button className="cv-btn" onClick={() => void load()}><RefreshCw className="h-3 w-3" /> 刷新结果</button>
        <button className="cv-btn" onClick={onClose}>关闭</button>
      </div>
    </Overlay>
  )
}
