import { useEffect, useMemo, useRef, useState } from "react"
import {
  AlertTriangle, ArrowDown, CheckCircle2, ChevronDown, CornerDownRight, Filter,
  MessageSquareReply, PanelRightClose, PanelRightOpen, Quote, Search, Send, Sparkles, UsersRound, X,
} from "lucide-react"
import { KIND_LABEL, ROLE_TONE, clock, type Bundle, type Message } from "./api"

type DiscussionOptions = { replyToMessageId?: string; targetRoleId?: string }
type Props = {
  bundle: Bundle
  liveDrafts?: Record<string, string>
  onSay: (text: string, options?: DiscussionOptions) => void
  onRecheck: (focus: string, roleId: string) => void
  onStartDiscussion: (kind: "EXPERT_CONTINUE" | "LENS_HANDOFF" | "JOINT_GROUP", focus: string, rounds: number, options?: DiscussionOptions) => void
  onInviteRole: (roleId: string) => void
  focusMessageId?: string
  notify: (text: string, tone?: "info" | "error" | "ok") => void
}

const PHASE_LABEL: Record<string, string> = {
  TRIAGE: "议题分诊", EVIDENCE_PREP: "证据准备", INDEPENDENT_PROPOSALS: "独立提案",
  AUDIT: "独立审查", TARGETED_CHALLENGE: "交叉质询", REVISE: "方案修订",
  SYNTHESIZE: "形成建议", REPORT_REVIEW: "报告复核", DISCUSSION: "继续讨论", "": "会话留言",
}
const KEY_KINDS = new Set(["proposal", "review", "revision", "synthesis", "challenge", "report_review", "failure_mode", "error", "user_message", "recheck_request", "participant_event", "discussion_turn"])
const SYSTEM_KINDS = new Set(["notice", "model_probe", "participant_event"])
const scrollPositions = new Map<string, { top: number; follow: boolean }>()
const VERDICT_TEXT: Record<string, string> = { PASS: "通过", CONCERN: "有疑问", BLOCK: "不通过" }
const FIELD_LABEL: Record<string, string> = {
  conclusion: "判断", recommendation: "建议", reasoning: "理由", reason: "理由", evidence: "依据",
  risks: "风险", risk: "风险", next_step: "下一步", steps: "行动步骤", action: "行动",
  conditions: "成立条件", dissent: "不同意见", summary: "摘要", challenge: "质疑", response: "回应",
  text: "发言", evidence_refs: "引用证据", revision_status: "修订状态", unresolved: "仍待确认",
}
const ROLE_LABEL: Record<string, string> = {
  planner_a: "稳健规划师", planner_b: "增长规划师", finance_tax: "财务税务专家", business: "销售与商业专家",
  legal: "法律合规专家", tech_arch: "技术架构专家", cost_benefit: "成本收益专家", supply_market: "供应链与市场专家",
  auditor: "监察官", devil: "质疑官", leader: "议长", evidence_reviewer: "证据核验官",
  practice_strategy_advisor: "实践与战略决策顾问", historical_decision_researcher: "历史决策研究员",
  first_principles_analyst: "第一性原理分析师", steelman_debate_expert: "双向钢人辩论专家",
  minimum_experiment_designer: "最小实验设计师", cross_domain_innovation_advisor: "跨领域创新顾问",
}
const PARTICIPANT_STATUS: Record<string, string> = { WAITING: "等待", ANALYZING: "分析中", SPOKE: "已发言", DONE: "完成", FAILED: "失败" }
const HANDLING_STATUS: Record<string, string> = { RECORDED: "已记录", PROCESSING: "处理中", APPLIED: "已纳入结论", NEXT_RUN: "留待下一轮" }

function readableValue(value: unknown, nested = false): string {
  if (value == null) return ""
  if (["string", "number", "boolean"].includes(typeof value)) return String(value)
  if (Array.isArray(value)) return value.map((item, index) => `${index + 1}. ${readableValue(item, true)}`).join("\n")
  if (typeof value === "object") return Object.entries(value).map(([key, item]) =>
    `${nested ? "· " : ""}${FIELD_LABEL[key] || key.replaceAll("_", " ")}：${readableValue(item, true)}`,
  ).join("\n")
  return ""
}

function recordValue(value: unknown): Record<string, unknown> {
  return value && typeof value === "object" && !Array.isArray(value) ? value as Record<string, unknown> : {}
}

function displayText(value: unknown): string {
  if (value == null) return ""
  if (typeof value === "string") return value
  if (["number", "boolean"].includes(typeof value)) return String(value)
  return readableValue(value) || "[此记录没有可展示的文字内容]"
}

function messageMeta(message: Message): Record<string, unknown> {
  return recordValue(message.meta)
}

function messageText(message: Message): string {
  const content = displayText(message.content)
  const meta = messageMeta(message)
  if (!meta.lens_run_id && !meta.run_id) return content
  try { return readableValue(JSON.parse(content)) || content }
  catch { return content }
}

function compactText(value: unknown): string {
  if (typeof value === "string") return value
  if (value && typeof value === "object") return readableValue(value)
  return String(value || "")
}
function withPlanNames(text: string, labels: Map<string, string>): string {
  // P1/P2 are storage keys, never an explanation for a reader. Only replace
  // keys that are present in this session's plan map; old/unknown strings stay intact.
  return text.replace(/\bP\d+\b/g, key => labels.get(key) || key)
}

export function ChatView({ bundle, liveDrafts = {}, onSay, onRecheck, onStartDiscussion, onInviteRole, focusMessageId, notify }: Props) {
  const [text, setText] = useState("")
  const [search, setSearch] = useState("")
  const [focus, setFocus] = useState("")
  const [roleId, setRoleId] = useState("devil")
  const [discussionRounds, setDiscussionRounds] = useState(2)
  const [inviteRoleId, setInviteRoleId] = useState("first_principles_analyst")
  const [keyOnly, setKeyOnly] = useState(false)
  const [sideOpen, setSideOpen] = useState(true)
  const [replyingTo, setReplyingTo] = useState<Message | null>(null)
  const [targetRoleId, setTargetRoleId] = useState("")
  const [highlightedId, setHighlightedId] = useState("")
  const [atBottom, setAtBottom] = useState(() => scrollPositions.get(bundle.session.id)?.follow ?? true)
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set())
  const scroller = useRef<HTMLDivElement | null>(null)
  const followLatest = useRef(scrollPositions.get(bundle.session.id)?.follow ?? true)
  const planLabels = useMemo(() => {
    const newest = new Map<string, (typeof bundle.plans)[number]>()
    for (const plan of bundle.plans || []) {
      const known = newest.get(plan.plan_key)
      if (!known || plan.version >= known.version) newest.set(plan.plan_key, plan)
    }
    const labels = new Map<string, string>()
    for (const plan of newest.values()) {
      const expert = ROLE_LABEL[plan.role_id || ""] || plan.role_id || "专家"
      labels.set(plan.plan_key, `${expert}的《${plan.title || "未命名方案"}》`)
    }
    return labels
  }, [bundle.plans])
  const shownText = (message: Message) => withPlanNames(messageText(message), planLabels)
  const normalizedSearch = search.trim().toLocaleLowerCase()
  const messages = useMemo(() => bundle.messages.filter(message => {
    if (keyOnly && !KEY_KINDS.has(message.kind)) return false
    if (!normalizedSearch) return true
    return `${message.role_name || ""}\n${message.role_id || ""}\n${message.kind}\n${shownText(message)}`.toLocaleLowerCase().includes(normalizedSearch)
  }), [bundle.messages, keyOnly, normalizedSearch, planLabels])
  const discussing = bundle.discussion_runs?.some(item => item.status === "RUNNING") || bundle.session.status === "RUNNING"
  const latestRun = bundle.discussion_runs?.at(-1)
  const latestParticipants = bundle.discussion_run_participants?.filter(item => item.run_id === latestRun?.id) || []
  const reportContent = bundle.report?.content || {}
  const openQuestions: unknown[] = Array.isArray(reportContent.open_questions) ? reportContent.open_questions : []
  const unverified: unknown[] = Array.isArray(reportContent.unverified) ? reportContent.unverified : []
  const roleOptions = useMemo(() => {
    const entries = new Map(Object.entries(ROLE_LABEL))
    for (const message of bundle.messages) if (message.role_id && message.role_name && !["user", "system"].includes(message.role_id)) entries.set(message.role_id, message.role_name)
    return [...entries].map(([id, name]) => ({ id, name })).filter(item => item.id !== "orchestrator" && item.id !== "reporter")
  }, [bundle.messages])
  const grouped = useMemo(() => {
    const groups: { phase: string; items: Message[] }[] = []
    for (const message of messages) {
      const last = groups.at(-1)
      if (last?.phase === message.phase) last.items.push(message)
      else groups.push({ phase: message.phase, items: [message] })
    }
    return groups
  }, [messages])

  useEffect(() => {
    const element = scroller.current
    const saved = scrollPositions.get(bundle.session.id)
    followLatest.current = saved?.follow ?? true
    setAtBottom(followLatest.current)
    if (element && saved) element.scrollTop = saved.follow ? element.scrollHeight : saved.top
    return () => { if (element) scrollPositions.set(bundle.session.id, { top: element.scrollTop, follow: followLatest.current }) }
  }, [bundle.session.id])

  useEffect(() => {
    const element = scroller.current
    if (element && followLatest.current && !search) element.scrollTop = element.scrollHeight
  }, [messages.length, bundle.session.id, keyOnly, search])

  const scrollToMessage = (id: string) => {
    setSearch(""); setKeyOnly(false); setHighlightedId(id)
    window.setTimeout(() => {
      document.getElementById(`dc-message-${id}`)?.scrollIntoView({ behavior: "smooth", block: "center" })
      window.setTimeout(() => setHighlightedId(current => current === id ? "" : current), 2400)
    }, 40)
  }

  useEffect(() => { if (focusMessageId) scrollToMessage(focusMessageId) }, [focusMessageId, bundle.session.id])

  const jumpToLatest = () => {
    if (scroller.current) scroller.current.scrollTop = scroller.current.scrollHeight
    followLatest.current = true; setAtBottom(true)
    scrollPositions.set(bundle.session.id, { top: scroller.current?.scrollTop ?? 0, follow: true })
  }
  const toggleExpanded = (id: string) => setExpanded(current => {
    const next = new Set(current)
    if (next.has(id)) next.delete(id); else next.add(id)
    return next
  })
  const options = (): DiscussionOptions => ({ replyToMessageId: replyingTo?.id || undefined, targetRoleId: targetRoleId || undefined })
  const clearComposerContext = () => { setReplyingTo(null); setTargetRoleId("") }
  const record = () => {
    if (!text.trim()) return
    onSay(text.trim(), options()); setText(""); clearComposerContext(); jumpToLatest()
  }
  const process = (kind: "EXPERT_CONTINUE" | "LENS_HANDOFF" | "JOINT_GROUP" = "EXPERT_CONTINUE", rounds = 1) => {
    if (!text.trim()) { notify("请先写下这轮需要专家处理的问题", "error"); return }
    onStartDiscussion(kind, text.trim(), rounds, options()); setText(""); clearComposerContext(); jumpToLatest()
  }
  const replyTo = (message: Message, direct = false) => {
    setReplyingTo(message)
    if (direct && message.role_id && !["user", "system"].includes(message.role_id)) setTargetRoleId(message.role_id)
    document.querySelector<HTMLTextAreaElement>(".cv-workbench-composer textarea")?.focus()
  }

  return (
    <section className={`cv-chat cv-workbench ${sideOpen ? "has-context" : ""}`} aria-label="专家群聊工作台">
      <header className="cv-chat-toolbar cv-workbench-toolbar">
        <div><h2>专家讨论工作台</h2><p>{discussing ? "正在围绕当前问题选择最合适的专家" : `${bundle.messages.length} 条完整记录 · 可搜索、引用和定向追问`}</p></div>
        <div className="cv-workbench-tools">
          <label className="cv-chat-search"><Search size={14} /><input value={search} onChange={event => setSearch(event.target.value)} placeholder="搜专家、观点或关键词" aria-label="搜索全部讨论记录" />{search && <button onClick={() => setSearch("")} aria-label="清空搜索"><X size={13} /></button>}</label>
          <button className={`cv-btn ${keyOnly ? "cv-btn-primary" : ""}`} aria-pressed={keyOnly} onClick={() => setKeyOnly(value => !value)}><Filter size={14} /> 关键发言</button>
          <button className="cv-btn" onClick={() => setSideOpen(value => !value)} aria-expanded={sideOpen}>{sideOpen ? <PanelRightClose size={14} /> : <PanelRightOpen size={14} />} 决策上下文</button>
        </div>
      </header>

      <div className="cv-workbench-body">
        <div className="cv-workbench-main">
          <div className="cv-chat-stage">
            <div ref={scroller} className="cv-chat-scroll" role="log" aria-live="polite" onScroll={event => {
              const element = event.currentTarget
              const nearBottom = element.scrollHeight - element.scrollTop - element.clientHeight < 120
              followLatest.current = nearBottom; setAtBottom(nearBottom)
              scrollPositions.set(bundle.session.id, { top: element.scrollTop, follow: nearBottom })
            }}>
              {search && <div className="cv-search-result-note"><Search size={13} /> 找到 {messages.length} 条记录；结果仍按原讨论顺序显示。</div>}
              {grouped.length === 0 && <div className="cv-chat-empty"><MessageSquareReply size={28} /><strong>{search ? "没有匹配的讨论记录" : "讨论从这里开始"}</strong><p>{search ? "换一个专家名、观点或关键词试试。" : "专家的提案、回应和修订会按真实顺序保存在这里。"}</p></div>}
              {grouped.map((group, groupIndex) => (
                <section key={`${group.phase}-${groupIndex}`} aria-label={PHASE_LABEL[group.phase] || group.phase}>
                  <div className="cv-chat-phase"><span>{PHASE_LABEL[group.phase] || group.phase}</span></div>
                  {group.items.map(message => {
                    const user = message.role_id === "user"
                    const system = message.role_id === "system" || SYSTEM_KINDS.has(message.kind)
                    const content = shownText(message)
                    const long = content.length > 520 || content.split("\n").length > 10
                    const meta = messageMeta(message)
                    const replyToMessageId = typeof meta.reply_to_message_id === "string" ? meta.reply_to_message_id : ""
                    const quoted = replyToMessageId ? bundle.messages.find(item => item.id === replyToMessageId) : null
                    if (system) return <div id={`dc-message-${message.id}`} key={message.id} className={`cv-chat-event ${message.kind === "error" ? "is-error" : ""} ${highlightedId === message.id ? "is-highlighted" : ""}`}>
                      <span>{KIND_LABEL[message.kind] || "系统"}</span><p>{content}</p><time>{clock(message.created_at)}</time>
                    </div>
                    return <article id={`dc-message-${message.id}`} key={message.id} className={`cv-chat-message ${user ? "is-user" : ""} ${message.kind === "error" ? "is-error" : ""} ${highlightedId === message.id ? "is-highlighted" : ""}`}>
                      <span className={`cv-chat-avatar ${ROLE_TONE[message.role_id || "system"] || "bg-stone-500"}`} aria-hidden="true">{(message.role_name || "专").slice(0, 1)}</span>
                      <div className="cv-chat-bubble">
                        <div className="cv-chat-speaker"><strong>{message.role_name || "专家"}</strong><span>{KIND_LABEL[message.kind] || message.kind}</span>
                          {meta.selection_reason && <span title={String(meta.selection_reason)}>选人依据：{String(meta.selection_reason).slice(0, 26)}</span>}
                          {meta.handling_status && <span className={`is-status is-${String(meta.handling_status).toLowerCase()}`}>{HANDLING_STATUS[String(meta.handling_status)] || String(meta.handling_status)}</span>}
                          {meta.discussion_turn && <span>本轮第 {String(meta.discussion_turn)} 位</span>}
                          {meta.plan_key && <span>{planLabels.get(String(meta.plan_key)) || String(meta.plan_key)}</span>}
                          {meta.verdict && <span>{VERDICT_TEXT[String(meta.verdict)] || String(meta.verdict)}</span>}
                          <time>{clock(message.created_at)}</time>
                        </div>
                        {quoted && <button className="cv-chat-quote" onClick={() => scrollToMessage(quoted.id)} title="跳到被回应的原话"><Quote size={13} /><span><b>{quoted.role_name || "原发言"}</b>{shownText(quoted).slice(0, 150)}</span></button>}
                        <div className={`cv-chat-content ${long && !expanded.has(message.id) ? "is-collapsed" : ""}`}>{content}</div>
                        {long && <button className="cv-chat-expand" onClick={() => toggleExpanded(message.id)} aria-expanded={expanded.has(message.id)}>{expanded.has(message.id) ? "收起" : "展开完整发言"}<ChevronDown className={expanded.has(message.id) ? "rotate-180" : ""} size={13} /></button>}
                        <div className="cv-chat-message-actions"><button onClick={() => replyTo(message)}><Quote size={12} /> 引用回复</button>
                          {!user && message.role_id && <button onClick={() => replyTo(message, true)}><MessageSquareReply size={12} /> 追问这位专家</button>}
                          {message.model && <span title={message.model}>模型：{message.model}</span>}
                        </div>
                      </div>
                    </article>
                  })}
                </section>
              ))}
              {Object.entries(liveDrafts).filter(([, draft]) => draft.trim()).map(([roleId, draft]) => <article key={`draft-${roleId}`} className="cv-chat-message is-draft" aria-label={`${ROLE_LABEL[roleId] || roleId} 正在组织发言`}>
                <span className={`cv-chat-avatar ${ROLE_TONE[roleId] || "bg-stone-500"}`} aria-hidden="true">{(ROLE_LABEL[roleId] || "专").slice(0, 1)}</span>
                <div className="cv-chat-bubble"><div className="cv-chat-speaker"><strong>{ROLE_LABEL[roleId] || roleId}</strong><span className="is-processing">正在组织发言</span></div><div className="cv-chat-content">{draft}<span className="cv-stream-caret" aria-hidden="true" /></div><p className="cv-draft-note">这是实时草稿；只有本次回复完整结束后才会写入会议记录和交给议长。</p></div>
              </article>)}
            </div>
            {!atBottom && !search && <button className="cv-chat-jump" onClick={jumpToLatest}><ArrowDown size={14} /> 回到最新</button>}
          </div>

          <div className="cv-chat-composer cv-workbench-composer">
            {(replyingTo || targetRoleId) && <div className="cv-composer-context">{replyingTo && <span><Quote size={12} /> 回复 {replyingTo.role_name || "这条发言"}：{shownText(replyingTo).slice(0, 90)}</span>}{targetRoleId && <span><MessageSquareReply size={12} /> 指定 {ROLE_LABEL[targetRoleId] || targetRoleId} 回答</span>}<button onClick={clearComposerContext} aria-label="清除引用和指定专家"><X size={13} /></button></div>}
            <div className="cv-chat-compose-row">
              <textarea value={text} onChange={event => setText(event.target.value)} onKeyDown={event => { if (event.key === "Enter" && event.ctrlKey && !event.nativeEvent.isComposing) { event.preventDefault(); bundle.report ? process() : record() } }} placeholder="补充事实、提出异议，或直接问某位专家……（Ctrl+Enter 提交）" aria-label="你的发言" rows={3} />
              <div className="cv-composer-actions"><select value={targetRoleId} onChange={event => setTargetRoleId(event.target.value)} aria-label="指定回答专家"><option value="">自动选择回答专家</option>{roleOptions.map(role => <option value={role.id} key={role.id}>{role.name}</option>)}</select>
                <div><button className="cv-btn" disabled={!text.trim()} onClick={record}><Send size={14} /> 只留记录</button>{bundle.report && <button className="cv-btn cv-btn-primary" disabled={!text.trim() || discussing} onClick={() => process()}><Sparkles size={14} /> 交给专家处理</button>}</div>
              </div>
            </div>
            <div className="cv-chat-compose-foot"><span>“只留记录”不会调用模型；“交给专家处理”会生成新一版报告。</span>
              {bundle.report && <details><summary>更多讨论方式</summary><div className="cv-chat-recheck"><button className="cv-btn" disabled={discussing || !text.trim()} onClick={() => process("LENS_HANDOFF", 1)}>移交双镜鉴复议</button><select className="cv-input" value={discussionRounds} onChange={event => setDiscussionRounds(Number(event.target.value))} aria-label="讨论深度">{[1,2,3].map(n => <option key={n} value={n}>{n} 档讨论深度</option>)}</select><button className="cv-btn" disabled={discussing || !text.trim()} onClick={() => process("JOINT_GROUP", discussionRounds)}>邀请双镜鉴加入群聊</button></div></details>}
              <details><summary><CornerDownRight size={13} /> 邀请角色 / 旧式定向复议</summary><div className="cv-chat-recheck cv-chat-recheck-stacked">
                <div><select className="cv-input" value={inviteRoleId} onChange={event => setInviteRoleId(event.target.value)}>{roleOptions.filter(role => ["first_principles_analyst","steelman_debate_expert","minimum_experiment_designer","cross_domain_innovation_advisor","practice_strategy_advisor","historical_decision_researcher"].includes(role.id)).map(role => <option value={role.id} key={role.id}>{role.name}</option>)}</select><button className="cv-btn" disabled={discussing} onClick={() => onInviteRole(inviteRoleId)}>邀请参加下一轮</button></div>
                <div><select className="cv-input" value={roleId} onChange={event => setRoleId(event.target.value)}><option value="devil">质疑官</option><option value="auditor">监察官</option><option value="leader">议长</option><option value="evidence_reviewer">证据核验官</option><option value="finance_tax">财务税务专家</option><option value="business">销售与商业专家</option><option value="legal">法律合规专家</option></select><input className="cv-input" placeholder="希望它重点回应什么？" value={focus} onChange={event => setFocus(event.target.value)} /><button className="cv-btn" disabled={focus.trim().length < 2} onClick={() => { onRecheck(focus.trim(), roleId); setFocus(""); notify("已提交定向复议") }}>发起复议</button></div>
              </div></details>
            </div>
          </div>
        </div>

        {sideOpen && <aside className="cv-context-rail" aria-label="决策上下文">
          <section><div className="cv-context-title"><Sparkles size={15} /><h3>当前要解决什么</h3></div><p className="cv-context-issue">{bundle.session.issue_text}</p></section>
          <section><div className="cv-context-title"><AlertTriangle size={15} /><h3>仍会改变决定的事项</h3></div>{openQuestions.length || unverified.length ? <ul>{[...openQuestions, ...unverified].slice(0, 6).map((item, index) => <li key={index}>{compactText(item)}</li>)}</ul> : <p className="cv-context-empty">当前报告没有单列待确认条件。</p>}</section>
          <section><div className="cv-context-title"><UsersRound size={15} /><h3>本轮参会状态</h3></div>{latestParticipants.length ? <div className="cv-context-participants">{latestParticipants.map(item => <div key={item.role_id} className={`is-${item.status.toLowerCase()}`} title={item.last_error || ""}><span>{item.status === "FAILED" ? <AlertTriangle size={13} /> : <CheckCircle2 size={13} />}</span><p><strong>{ROLE_LABEL[item.role_id] || bundle.messages.find(message => message.role_id === item.role_id)?.role_name || item.role_id}</strong><small>{PARTICIPANT_STATUS[item.status] || item.status}</small></p></div>)}</div> : <p className="cv-context-empty">还没有进行中的续议。</p>}</section>
          {latestRun && <section className="cv-context-run"><span>最近一轮</span><strong>{latestRun.kind === "LENS_HANDOFF" ? "双镜鉴复议" : latestRun.kind === "JOINT_GROUP" ? "联合群聊" : "专家继续讨论"}</strong><p>{latestRun.status === "RUNNING" ? "正在处理" : latestRun.output_version ? `已生成 V${latestRun.output_version}` : latestRun.error || latestRun.status}</p></section>}
        </aside>}
      </div>
    </section>
  )
}
