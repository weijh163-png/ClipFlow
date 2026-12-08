import type { ComponentProps, ReactNode } from "react"

type Props = ComponentProps<"article"> & { speaker: string; tone?: string; children: ReactNode }

export function CouncilMessageBubble({ speaker, tone = "bg-stone-500", className, children, ...props }: Props) {
  return <article className={`cv-chat-message ${className || ""}`} {...props}>
    <span className={`cv-chat-avatar ${tone}`} aria-hidden="true">{speaker.slice(0, 1)}</span>
    <div className="cv-chat-bubble">{children}</div>
  </article>
}
