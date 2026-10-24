import { useEffect, useState } from "react"
import { combineDateTime, defaultReminderTime, formatReminderLabel, toDateInput, toTimeInput } from "@/lib/note-markdown"
import { errorText } from "@/lib/note-todo"

/**
 * 添加待办提醒的确认弹窗。
 * 默认当天 17:15，超过 17:15 自动顺延次日；用户可改内容、日期和时间。
 */
export function NoteTaskDialog({ defaultTitle, existingTitle, floating, onCancel, onSubmit }: {
  defaultTitle: string
  existingTitle?: string
  floating?: boolean
  onCancel: () => void
  onSubmit: (title: string, time: Date, allowDuplicate: boolean) => Promise<void>
}) {
  const initial = defaultReminderTime()
  const [openedAt] = useState(() => Date.now())
  const [title, setTitle] = useState(defaultTitle)
  const [date, setDate] = useState(() => toDateInput(initial))
  const [clock, setClock] = useState(() => toTimeInput(initial))
  const [error, setError] = useState("")
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => { if (event.key === "Escape" && !busy) onCancel() }
    window.addEventListener("keydown", onKey)
    return () => window.removeEventListener("keydown", onKey)
  }, [busy, onCancel])

  const time = combineDateTime(date, clock)
  const label = time ? formatReminderLabel(time) : "时间无效"
  const exact = time
    ? `${time.getFullYear()}-${`${time.getMonth() + 1}`.padStart(2, "0")}-${`${time.getDate()}`.padStart(2, "0")}`
    : ""
  const expired = time ? time.getTime() <= openedAt : false

  const submit = async () => {
    if (busy) return
    const value = combineDateTime(date, clock)
    if (!value) { setError("请选择有效的提醒日期与时间"); return }
    if (!title.trim()) { setError("请填写待办内容"); return }
    setBusy(true)
    setError("")
    try {
      await onSubmit(title.trim(), value, Boolean(existingTitle))
    } catch (exception) {
      setError(errorText(exception))
      setBusy(false)
    }
  }

  return <div className={`note-dialog-mask ${floating ? "is-floating" : ""}`} role="dialog" aria-modal="true" aria-label="添加待办提醒">
    <div className="note-dialog">
      <div className="note-dialog-title">添加待办提醒</div>
      <label className="note-dialog-field">
        <span>待办内容</span>
        <input value={title} onChange={event => setTitle(event.target.value)} aria-label="待办内容"
          autoFocus placeholder="待办内容" />
      </label>
      <div className="note-dialog-row">
        <label className="note-dialog-field">
          <span>提醒日期</span>
          <input type="date" value={date} onChange={event => setDate(event.target.value)} aria-label="提醒日期" />
        </label>
        <label className="note-dialog-field">
          <span>提醒时间</span>
          <input type="time" value={clock} onChange={event => setClock(event.target.value)} aria-label="提醒时间" />
        </label>
      </div>
      <p className="note-dialog-hint" aria-live="polite">
        提醒时间：{label}{exact && `（${exact}）`}
      </p>
      {expired && <p className="note-dialog-warn">该时间已过去，待办会创建，但原有提醒可能不会弹出。</p>}
      {existingTitle && <p className="note-dialog-warn">
        该清单项已添加过提醒（{existingTitle}）。继续将新建一条待办，原有关联会指向新待办。
      </p>}
      {error && <p className="note-dialog-error" role="alert">{error}</p>}
      <div className="note-dialog-actions">
        <button type="button" className="note-dialog-secondary" onClick={onCancel} disabled={busy}>取消</button>
        <button type="button" className="note-dialog-primary" onClick={() => void submit()} disabled={busy}>
          {busy ? "添加中…" : existingTitle ? "仍然添加" : "确认添加"}
        </button>
      </div>
    </div>
  </div>
}
