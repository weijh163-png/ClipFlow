import { useEffect, useMemo, useRef, useState } from "react"
import { ArrowDown, ChevronDown, CornerDownRight, Filter, Send } from "lucide-react"
import { KIND_LABEL, ROLE_TONE, clock, type Bundle, type Message } from "./api"

type Props = {
  bundle: Bundle
  onSay: (text: string) => void
  onRecheck: (focus: string, roleId: string) => void
  onStartDiscussion: (kind: "EXPERT_CONTINUE" | "LENS_HANDOFF" | "JOINT_GROUP", focus: string, rounds: number) => void
  onInviteRole: (roleId: string) => void
  notify: (text: string, tone?: "info" | "error" | "ok") => void
}

const PHASE_LABEL: Record<string, string> = {
  TRIAGE: "议题分诊", EVIDENCE_PREP: "证据准备", INDEPENDENT_PROPOSALS: "独立提案",
  AUDIT: "独立审查", TARGETED_CHALLENGE: "交叉质询", REVISE: "方案修订",
  SYNTHESIZE: "形成建议", REPORT_REVIEW: "报告复核", "": "会话留言",
}
const KEY_KINDS = new Set(["proposal", "review", "revision", "synthesis", "challenge", "report_review", "failure_mode", "error", "user_message", "recheck_request", "participant_event", "discussion_turn"])
const SYSTEM_KINDS = new Set(["notice", "model_probe", "participant_event"])
const scrollPositions = new Map<string, { top: number; follow: boolean }>()
const VERDICT_TEXT: Record<string, string> = { PASS: "通过", CONCERN: "有疑问", BLOCK: "不通过" }
const FIELD_LABEL: Record<string, string> = {
  conclusion: "判断", recommendation: "建议", reasoning: "理由", reason: "理由", evidence: "依据",
  risks: "风险", risk: "风险", next_step: "下一步", steps: "行动步骤", action: "行动",
  conditions: "成立条件", dissent: "不同意见", summary: "摘要", challenge: "质疑", response: "回应",
  text: "发言", evidence_refs: "引用证据", revision_status: "修订状态",
}
const ROLE_LABEL: Record<string, string> = {
  practice_strategy_advisor: "实践与战略决策顾问",
  historical_decision_researcher: "历史决策研究员",
  first_principles_analyst: "第一性原理分析师",
  steelman_debate_expert: "双向钢人辩论专家",
  minimum_experiment_designer: "最小实验设计师",
  cross_domain_innovation_advisor: "跨领域创新顾问",
}
const PARTICIPANT_STATUS: Record<string, string> = { WAITING: "等待发言", ANALYZING: "正在分析", SPOKE: "已发言", DONE: "本轮完成", FAILED: "本轮失败" }

function readableValue(value: unknown, nested = false): string {
  if (value == null) return ""
  if (typeof value === "string" || typeof value === "number" || typeof value === "boolean") return String(value)
  if (Array.isArray(value)) return value.map((item, index) => `${index + 1}. ${readableValue(item, true)}`).join("\n")
  if (typeof value === "object") return Object.entries(value).map(([key, item]) =>
    `${nested ? "· " : ""}${FIELD_LABEL[key] || key.replaceAll("_", " ")}：${readableValue(item, true)}`,
  ).join("\n")
  return ""
}

function messageText(message: Message): string {
  if (!message.meta?.lens_run_id && !message.meta?.run_id) return message.content
  try { return readableValue(JSON.parse(message.content)) || message.content }
  catch { return message.content }
}

export function ChatView({ bundle, onSay, onRecheck, onStartDiscussion, onInviteRole, notify }: Props) {
  const [text, setText] = useState("")
  const [focus, setFocus] = useState("")
  const [roleId, setRoleId] = useState("devil")
  const [discussionRounds, setDiscussionRounds] = useState(2)
  const [inviteRoleId, setInviteRoleId] = useState("first_principles_analyst")
  const [keyOnly, setKeyOnly] = useState(false)
  const [atBottom, setAtBottom] = useState(() => scrollPositions.get(bundle.session.id)?.follow ?? true)
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set())
  const scroller = useRef<HTMLDivElement | null>(null)
  const followLatest = useRef(scrollPositions.get(bundle.session.id)?.follow ?? true)
  const messages = useMemo(() => keyOnly ? bundle.messages.filter(m => KEY_KINDS.has(m.kind)) : bundle.messages, [bundle.messages, keyOnly])
  const discussing = bundle.discussion_runs?.some(item => item.status === "RUNNING") || bundle.session.status === "RUNNING"
  const latestRun = bundle.discussion_runs?.at(-1)
  const latestParticipants = bundle.discussion_run_participants?.filter(item => item.run_id === latestRun?.id) || []
  const grouped = useMemo(() => {
    const groups: { phase: string; items: Message[] }[] = []
    for (const message of messages) {
      const last = groups[groups.length - 1]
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
    return () => {
      if (element) scrollPositions.set(bundle.session.id, { top: element.scrollTop, follow: followLatest.current })
    }
  }, [bundle.session.id])

  useEffect(() => {
    const element = scroller.current
    if (element && followLatest.current) element.scrollTop = element.scrollHeight
  }, [messages.length, bundle.session.id, keyOnly])

  const jumpToLatest = () => {
    if (scroller.current) scroller.current.scrollTop = scroller.current.scrollHeight
    followLatest.current = true
    setAtBottom(true)
    scrollPositions.set(bundle.session.id, { top: scroller.current?.scrollTop ?? 0, follow: true })
  }
  const toggleExpanded = (id: string) => setExpanded(current => {
    const next = new Set(current)
    if (next.has(id)) next.delete(id)
    else next.add(id)
    return next
  })
  const send = () => {
    if (!text.trim()) return
    onSay(text.trim())
    setText("")
    jumpToLatest()
  }

  return (
    <section className="cv-chat" aria-label="专家群聊">
      <header className="cv-chat-toolbar">
        <div><h2>讨论现场</h2><p>{bundle.session.status === "RUNNING" ? "会议进行中 · 发言会陆续出现" : `${messages.length} 条发言 · 按阶段阅读`}</p></div>
        <button className={`cv-btn ${keyOnly ? "cv-btn-primary" : ""}`} aria-pressed={keyOnly} onClick={() => setKeyOnly(value => !value)}>
          <Filter size={14} /> {keyOnly ? "关键发言" : "全部发言"}
        </button>
      </header>
      {latestParticipants.length > 0 && <div className="cv-chat-participants" aria-label="本轮参会状态">
        {latestParticipants.map(item => <span key={item.role_id} title={item.last_error || ""}>
          {ROLE_LABEL[item.role_id] || bundle.messages.find(m => m.role_id === item.role_id)?.role_name || item.role_id} ·
          {PARTICIPANT_STATUS[item.status] || item.status}
        </span>)}
      </div>}
      <div className="cv-chat-stage">
        <div ref={scroller} className="cv-chat-scroll" role="log" aria-live="polite" onScroll={event => {
          const element = event.currentTarget
          const nearBottom = element.scrollHeight - element.scrollTop - element.clientHeight < 120
          followLatest.current = nearBottom
          setAtBottom(nearBottom)
          scrollPositions.set(bundle.session.id, { top: element.scrollTop, follow: nearBottom })
        }}>
          {grouped.length === 0 && <div className="cv-chat-empty"><span>议</span><strong>讨论从这里开始</strong><p>专家的提案、质询和修订会按顺序出现在这里。</p></div>}
          {grouped.map((group, groupIndex) => (
            <section key={`${group.phase}-${groupIndex}`} aria-label={PHASE_LABEL[group.phase] || group.phase}>
              <div className="cv-chat-phase"><span>{PHASE_LABEL[group.phase] || group.phase}</span></div>
              {group.items.map(message => {
                const user = message.role_id === "user"
                const system = message.role_id === "system" || SYSTEM_KINDS.has(message.kind)
                const content = messageText(message)
                const long = content.length > 380 || content.split("\n").length > 8
                if (system) return <div key={message.id} className={`cv-chat-event ${message.kind === "error" ? "is-error" : ""}`}>
                  <span>{KIND_LABEL[message.kind] || "系统"}</span><p>{content}</p><time>{clock(message.created_at)}</time>
                </div>
                return <article key={message.id} className={`cv-chat-message ${user ? "is-user" : ""} ${message.kind === "error" ? "is-error" : ""}`}>
                  <span className={`cv-chat-avatar ${ROLE_TONE[message.role_id || "system"] || "bg-stone-500"}`} aria-hidden="true">{(message.role_name || "专").slice(0, 1)}</span>
                  <div className="cv-chat-bubble">
                    <div className="cv-chat-speaker"><strong>{message.role_name || "专家"}</strong><span>{KIND_LABEL[message.kind] || message.kind}</span>
                      {message.meta?.reply_to_role && <span className="cv-chat-reply">回复 {ROLE_LABEL[message.meta.reply_to_role] || message.meta.reply_to_role}</span>}
                      {message.meta?.reply_to_message_id && <span className="cv-chat-reply">↳ 回复 {bundle.messages.find(item => item.id === message.meta.reply_to_message_id)?.role_name || "上一条发言"}</span>}
                      {message.meta?.discussion_round && <span>第 {message.meta.discussion_round} 轮</span>}
                      {message.meta?.next_run_only && <span>留待下一轮</span>}
                      {message.meta?.plan_key && <span>{message.meta.plan_key}</span>}
                      {message.meta?.verdict && <span>{VERDICT_TEXT[String(message.meta.verdict)] || String(message.meta.verdict)}</span>}
                      <time>{clock(message.created_at)}</time>
                    </div>
                    <div className={`cv-chat-content ${long && !expanded.has(message.id) ? "is-collapsed" : ""}`}>{content}</div>
                    {long && <button className="cv-chat-expand" onClick={() => toggleExpanded(message.id)} aria-expanded={expanded.has(message.id)}>
                      {expanded.has(message.id) ? "收起发言" : "展开完整发言"}<ChevronDown className={expanded.has(message.id) ? "rotate-180" : ""} size={13} />
                    </button>}
                    {message.model && <p className="cv-chat-model" title={message.model}>模型：{message.model}</p>}
                  </div>
                </article>
              })}
            </section>
          ))}
        </div>
        {!atBottom && <button className="cv-chat-jump" onClick={jumpToLatest}><ArrowDown size={14} /> 回到最新</button>}
      </div>
      <div className="cv-chat-composer">
        <div className="cv-chat-compose-row">
          <textarea value={text} onChange={event => setText(event.target.value)} onKeyDown={event => {
            if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) { event.preventDefault(); send() }
          }} placeholder="补充资料或提出不同意见…" aria-label="你的发言" rows={2} />
          <button className="cv-btn cv-btn-primary" disabled={!text.trim()} onClick={send}><Send size={15} /> 发送</button>
        </div>
        <div className="cv-chat-compose-foot"><span>留言会进入记录；继续讨论时可直接把补充情况交给专家。</span>
          {bundle.report && <details><summary>继续开会 / 邀请镜鉴</summary>
            <div className="cv-chat-recheck">
              <button className="cv-btn" disabled={discussing} onClick={() => onStartDiscussion("EXPERT_CONTINUE", text.trim(), 1)}>继续专家讨论</button>
              <button className="cv-btn" disabled={discussing} onClick={() => onStartDiscussion("LENS_HANDOFF", text.trim(), 1)}>移交双镜鉴</button>
              <select className="cv-input" value={discussionRounds} onChange={event => setDiscussionRounds(Number(event.target.value))} aria-label="邀请后讨论轮数">
                {[1,2,3].map(n => <option key={n} value={n}>{n} 轮</option>)}
              </select>
              <button className="cv-btn" disabled={discussing} onClick={() => onStartDiscussion("JOINT_GROUP", text.trim(), discussionRounds)}>邀请双镜鉴加入群聊</button>
            </div>
            <div className="cv-chat-recheck mt-1.5">
              <select className="cv-input" value={inviteRoleId} onChange={event => setInviteRoleId(event.target.value)} aria-label="邀请思维专家">
                <option value="first_principles_analyst">第一性原理分析师</option>
                <option value="steelman_debate_expert">双向钢人辩论专家</option>
                <option value="minimum_experiment_designer">最小实验设计师</option>
                <option value="cross_domain_innovation_advisor">跨领域创新顾问</option>
                <option value="practice_strategy_advisor">实践与战略决策顾问</option>
                <option value="historical_decision_researcher">历史决策研究员</option>
              </select>
              <button className="cv-btn" disabled={discussing} onClick={() => onInviteRole(inviteRoleId)}>邀请参加下一轮</button>
            </div>
            <p className="mt-1 text-[10px] leading-relaxed text-muted-foreground">邀请会记录为真实系统事件；随后点“继续专家讨论”才会让该角色读取已有方案并发言。</p>
          </details>}
          <details><summary><CornerDownRight size={13} /> 点名复议</summary>
            <div className="cv-chat-recheck">
              <select className="cv-input" value={roleId} onChange={event => setRoleId(event.target.value)} aria-label="复议角色">
                <option value="devil">质疑官</option><option value="auditor">监察官</option><option value="leader">议长</option>
                <option value="evidence_reviewer">证据核验官</option><option value="finance_tax">财务税务专家</option>
                <option value="cost_benefit">成本收益专家</option><option value="tech_arch">技术架构专家</option><option value="legal">法律合规专家</option>
              </select>
              <input className="cv-input" placeholder="希望它重点回应什么？" value={focus} onChange={event => setFocus(event.target.value)} />
              <button className="cv-btn" disabled={focus.trim().length < 2} onClick={() => { onRecheck(focus.trim(), roleId); setFocus(""); notify("已提交定向复议") }}>发起复议</button>
            </div>
          </details>
        </div>
      </div>
    </section>
  )
}
