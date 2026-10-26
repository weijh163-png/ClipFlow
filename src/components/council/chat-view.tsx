import { useMemo, useRef, useState, useEffect } from "react"
import { Send, Filter, CornerDownRight } from "lucide-react"
import { KIND_LABEL, ROLE_TONE, clock, type Bundle, type Message } from "./api"

type Props = {
  bundle: Bundle
  onSay: (text: string) => void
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

const KEY_KINDS = new Set(["proposal", "review", "revision", "synthesis", "challenge", "report_review", "failure_mode", "error"])

/** 审查结论的中文说法。机器可读的原值仍保留在 meta 里，这里只给人看。 */
const VERDICT_TEXT: Record<string, string> = {
  PASS: "通过",
  CONCERN: "有疑问",
  BLOCK: "不通过",
}

export function ChatView({ bundle, onSay, onRecheck, notify }: Props) {
  const [text, setText] = useState("")
  const [focus, setFocus] = useState("")
  const [roleId, setRoleId] = useState("devil")
  const [keyOnly, setKeyOnly] = useState(false)
  const scroller = useRef<HTMLDivElement | null>(null)

  const messages = useMemo(() => {
    const list = keyOnly ? bundle.messages.filter(m => KEY_KINDS.has(m.kind)) : bundle.messages
    return list
  }, [bundle.messages, keyOnly])

  useEffect(() => {
    const element = scroller.current
    if (element) element.scrollTop = element.scrollHeight
  }, [messages.length, bundle.session.status])

  const grouped = useMemo(() => {
    const groups: { phase: string; items: Message[] }[] = []
    for (const message of messages) {
      const last = groups[groups.length - 1]
      if (last && last.phase === message.phase) last.items.push(message)
      else groups.push({ phase: message.phase, items: [message] })
    }
    return groups
  }, [messages])

  return (
    <div className="flex h-full flex-col">
      <div className="mb-2 flex items-center gap-2">
        <span className="cv-chip"><Filter className="h-2.5 w-2.5" /> {messages.length} 条记录</span>
        <button className={`cv-btn ${keyOnly ? "cv-btn-primary" : ""}`} onClick={() => setKeyOnly(value => !value)}>
          {keyOnly ? "只看关键发言" : "显示全部过程"}
        </button>
        <span className="ml-auto text-[10px] text-muted-foreground">
          专家只会在自己的阶段发言；同一模型扮演不同角色时也会标注角色名
        </span>
      </div>

      <div ref={scroller} className="min-h-0 flex-1 overflow-y-auto rounded-xl border border-border bg-card px-3 py-1">
        {grouped.length === 0 && (
          <p className="py-8 text-center text-[11.5px] text-muted-foreground">
            还没有讨论记录。点右上角「开始讨论」，编排官会先拆解决策契约。
          </p>
        )}
        {grouped.map((group, groupIndex) => (
          <div key={`${group.phase}-${groupIndex}`}>
            <div className="sticky top-0 z-10 -mx-3 mb-1 border-b border-border/40 bg-card/95 px-3 py-1 backdrop-blur">
              <span className="text-[10px] font-medium tracking-wide text-muted-foreground">
                {PHASE_LABEL[group.phase] ?? group.phase}
              </span>
            </div>
            {group.items.map(message => (
              <div key={message.id} className="cv-msg">
                <span className={`cv-avatar ${ROLE_TONE[message.role_id || "system"] || "bg-stone-500"}`}>
                  {(message.role_name || "系").slice(0, 1)}
                </span>
                <div className="cv-msg-body">
                  <div className="cv-msg-head">
                    <span className="font-medium text-foreground">{message.role_name || "系统"}</span>
                    <span className="cv-chip">{KIND_LABEL[message.kind] || message.kind}</span>
                    {message.meta?.plan_key && <span className="cv-chip">{message.meta.plan_key}</span>}
                    {message.meta?.verdict && (
                      <span className="cv-chip" title={String(message.meta.verdict)}>
                        {VERDICT_TEXT[String(message.meta.verdict)] ?? String(message.meta.verdict)}
                      </span>
                    )}
                    <span className="ml-auto text-[9.5px] opacity-70">{clock(message.created_at)}</span>
                  </div>
                  <div className="cv-msg-text">{message.content}</div>
                  {message.model && (
                    <p className="mt-1 text-[9.5px] text-muted-foreground/70">模型：{message.model}</p>
                  )}
                </div>
              </div>
            ))}
          </div>
        ))}
      </div>

      <div className="mt-2 rounded-xl border border-border bg-card p-2.5">
        <div className="flex gap-2">
          <input
            className="cv-input"
            placeholder="补充资料或提出你的反对意见（会进入讨论记录，不会自动改写结论）"
            value={text}
            onChange={event => setText(event.target.value)}
            onKeyDown={event => {
              if (event.key === "Enter" && !event.shiftKey && text.trim().length > 0) {
                onSay(text.trim())
                setText("")
              }
            }}
          />
          <button
            className="cv-btn cv-btn-primary"
            disabled={text.trim().length === 0}
            onClick={() => { onSay(text.trim()); setText("") }}
          >
            <Send className="h-3 w-3" /> 记入
          </button>
        </div>
        <div className="mt-2 flex gap-2 border-t border-border/60 pt-2">
          <span className="flex shrink-0 items-center gap-1 whitespace-nowrap text-[10px] text-muted-foreground"><CornerDownRight className="h-3 w-3" /> 点名复议</span>
          <select className="cv-input" style={{ width: 120 }} value={roleId} onChange={event => setRoleId(event.target.value)}>
            <option value="devil">质疑官</option>
            <option value="auditor">监察官</option>
            <option value="leader">议长</option>
            <option value="evidence_reviewer">证据核验官</option>
            <option value="finance_tax">财务税务专家</option>
            <option value="cost_benefit">成本收益专家</option>
            <option value="tech_arch">技术架构专家</option>
            <option value="legal">法律合规专家</option>
          </select>
          <input
            className="cv-input"
            placeholder="要它重点回应什么？"
            value={focus}
            onChange={event => setFocus(event.target.value)}
          />
          <button
            className="cv-btn"
            disabled={focus.trim().length < 2}
            onClick={() => { onRecheck(focus.trim(), roleId); setFocus(""); notify("已提交定向复议") }}
          >
            复议
          </button>
        </div>
      </div>
    </div>
  )
}
