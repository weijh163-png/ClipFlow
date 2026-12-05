import type { ActionAdvice } from "@/lib/action-advice"
import type { ReactNode } from "react"
import "@/note.css"

export function ActionAdviceView({ advice, mode, onCopy, onTodo, actionSlot }: {
  advice: ActionAdvice
  mode: "note" | "communication" | "action"
  onCopy: (text: string) => void
  onTodo?: (title: string) => void
  actionSlot?: ReactNode
}) {
  return <section className="note-advice-panel relative" aria-label="行动建议">
    {actionSlot && <div className="absolute right-3 top-2 z-10">{actionSlot}</div>}
    {advice.key_judgment && <div className={`note-advice-judgment${actionSlot ? " pr-14" : ""}`}><span>事情判断</span><p>{advice.key_judgment}</p></div>}
    <p className="note-advice-label">现在先做</p>
    <div className="note-advice-step is-first"><span>1</span><p>{advice.now}</p></div>
    {advice.next.length > 0 && <div className="mt-3 border-t border-border/60 pt-2">
      <p className="text-[11px] font-medium text-muted-foreground">接下来</p>
      <ol className="note-advice-next">{advice.next.map((item, index) => <li className="note-advice-step" key={index}><span>{index + 2}</span><p>{item}</p></li>)}</ol>
    </div>}
    {mode === "communication" && (advice.facts || advice.possible_focus) && <details className="mt-2 border-t border-border/60 pt-2 text-xs">
      <summary className="cursor-pointer text-muted-foreground">对方的要求与可能关注点</summary>
      {advice.facts && <p className="mt-2 leading-5">明确要求：{advice.facts}</p>}
      {advice.possible_focus && <p className="mt-1 leading-5">可能关注（推测）：{advice.possible_focus}</p>}
    </details>}
    {mode === "note" && advice.script && <details className="mt-2 border-t border-border/60 pt-2 text-xs">
      <summary className="cursor-pointer text-muted-foreground">可直接说</summary>
      <p className="mt-2 whitespace-pre-wrap leading-5">{advice.script}</p>
      <button className="mt-1 rounded px-1.5 py-1 text-primary hover:bg-secondary" onClick={() => onCopy(advice.script)}>复制话术</button>
    </details>}
    {advice.risk && <details className="mt-2 border-t border-border/60 pt-2 text-xs">
      <summary className="cursor-pointer text-muted-foreground">待核实 / 风险</summary><p className="mt-2 whitespace-pre-wrap leading-5">{advice.risk}</p>
    </details>}
    {mode === "note" && advice.todo && onTodo && <button className="mt-3 rounded-md border border-border px-2 py-1.5 text-xs hover:bg-secondary"
      onClick={() => onTodo(advice.todo)}>建议加入待办</button>}
  </section>
}
