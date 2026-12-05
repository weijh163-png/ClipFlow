import { useEffect, useState } from "react"
import { combineDateTime, defaultReminderTime, formatReminderLabel, toDateInput, toTimeInput } from "@/lib/note-markdown"
import { errorText } from "@/lib/note-todo"

export interface BatchItem {
  key: string
  title: string
  /** 已加入过正式待办时带上，用于“查看现有待办” */
  linked?: { taskId: string; title: string }
}

export interface BatchPayload {
  key: string
  title: string
  time: Date
  allowDuplicate: boolean
}

export interface BatchResult {
  key: string
  ok: boolean
  error?: string
  taskId?: string
}

type RowStatus = "idle" | "running" | "done" | "failed"

interface Row {
  key: string
  title: string
  linked?: { taskId: string; title: string }
  include: boolean
  allowDuplicate: boolean
  status: RowStatus
  error: string
  taskId?: string
}

/**
 * 加入小秘书待办的确认窗口。
 * 一项或多项走同一套流程：逐项显示、可改标题、统一提醒时间，
 * 已加入过的默认跳过并可单独确认重复创建，失败项可只重试失败项。
 */
export function NoteBatchDialog({ items, floating, onCancel, onSubmit, onOpenTask, onCreated }: {
  items: BatchItem[]
  floating?: boolean
  onCancel: () => void
  onSubmit: (payload: BatchPayload[]) => Promise<BatchResult[]>
  onOpenTask: (taskId: string) => void
  onCreated: (count: number) => void
}) {
  const initial = defaultReminderTime()
  const [openedAt] = useState(() => Date.now())
  const [date, setDate] = useState(() => toDateInput(initial))
  const [clock, setClock] = useState(() => toTimeInput(initial))
  const [rows, setRows] = useState<Row[]>(() => items.map(item => ({
    key: item.key, title: item.title, linked: item.linked,
    include: !item.linked, allowDuplicate: false, status: "idle", error: "",
  })))
  const [error, setError] = useState("")
  const [summary, setSummary] = useState("")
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
  const pending = rows.filter(row => row.include && row.status !== "done")
  const failedRows = rows.filter(row => row.status === "failed")

  const patch = (key: string, change: Partial<Row>) =>
    setRows(previous => previous.map(row => row.key === key ? { ...row, ...change } : row))

  const submit = async (targets: Row[]) => {
    if (busy) return
    const value = combineDateTime(date, clock)
    if (!value) { setError("请选择有效的提醒日期与时间"); return }
    if (!targets.length) { setError("请至少勾选一项"); return }
    const blank = targets.find(row => !row.title.trim())
    if (blank) { setError("待办内容不能为空"); return }
    setBusy(true)
    setError("")
    setSummary("")
    const payload: BatchPayload[] = targets.map(row => ({
      key: row.key, title: row.title.trim(), time: value, allowDuplicate: row.allowDuplicate,
    }))
    setRows(previous => previous.map(row => payload.some(item => item.key === row.key)
      ? { ...row, status: "running", error: "" } : row))
    try {
      const results = await onSubmit(payload)
      setRows(previous => previous.map(row => {
        const result = results.find(item => item.key === row.key)
        if (!result) return row
        return { ...row, status: result.ok ? "done" : "failed", error: result.error ?? "", taskId: result.taskId }
      }))
      const failed = results.filter(result => !result.ok).length
      if (failed || results.length !== payload.length) {
        setSummary(`${results.length - failed} 项已创建，${failed} 项失败；可只重试失败项`)
      } else {
        onCreated(results.length)
      }
    } catch (exception) {
      setError(errorText(exception))
      setRows(previous => previous.map(row => payload.some(item => item.key === row.key)
        ? { ...row, status: "failed", error: errorText(exception) } : row))
    } finally {
      setBusy(false)
    }
  }

  return <div className={`note-dialog-mask ${floating ? "is-floating" : ""}`} role="dialog" aria-modal="true" aria-label="加入小秘书待办提醒">
    <div className="note-dialog note-batch">
      <div className="note-dialog-title">加入小秘书待办提醒</div>
      <p className="note-dialog-count">已选 {rows.length} 项待办{rows.length > 1 ? "，将分别创建" : ""}</p>
      <div className="note-batch-rows">
        {rows.map(row => <div className={`note-batch-row ${row.linked ? "is-linked" : ""}`} key={row.key}>
          <input type="checkbox" aria-label={`选择 ${row.title || "清单项"}`} checked={row.include}
            disabled={busy || row.status === "done"}
            onChange={event => patch(row.key, { include: event.target.checked })} />
          <div className="note-batch-main">
            <input value={row.title} aria-label="待办内容" disabled={busy || row.status === "done"}
              onChange={event => patch(row.key, { title: event.target.value })} />
            {row.linked && <p className="note-batch-linked">
              已添加过：{row.linked.title}
              <button type="button" className="note-batch-link" onClick={() => onOpenTask(row.linked!.taskId)}>在主界面查看待办</button>
              {!row.include && <button type="button" className="note-batch-link"
                onClick={() => patch(row.key, { include: true, allowDuplicate: true })}>仍要再建一条</button>}
              {row.include && row.allowDuplicate && <span className="note-batch-warn">将重复创建</span>}
            </p>}
            {row.status === "failed" && <p className="note-batch-error" role="alert">{row.error || "创建失败"}</p>}
          </div>
          <span className={`note-batch-state is-${row.status}`}>
            {row.status === "done" ? "已创建" : row.status === "failed" ? "失败" : row.status === "running" ? "创建中" : ""}
          </span>
        </div>)}
      </div>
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
      <p className="note-dialog-hint" aria-live="polite">提醒时间：{label}{exact && `（${exact}）`}</p>
      {expired && <p className="note-dialog-warn">该时间已过去，待办会创建，但原有提醒可能不会弹出。</p>}
      {summary && <p className="note-dialog-warn">{summary}</p>}
      {error && <p className="note-dialog-error" role="alert">{error}</p>}
      <div className="note-dialog-actions">
        <button type="button" className="note-dialog-secondary" onClick={onCancel} disabled={busy}>取消</button>
        {failedRows.length > 0 && <button type="button" className="note-dialog-secondary"
          onClick={() => void submit(failedRows)} disabled={busy}>重试失败项</button>}
        <button type="button" className="note-dialog-primary" disabled={busy || pending.length === 0}
          onClick={() => void submit(pending)}>
          {busy ? "添加中…" : `确认添加${pending.length ? `（${pending.length}）` : ""}`}
        </button>
      </div>
    </div>
  </div>
}
