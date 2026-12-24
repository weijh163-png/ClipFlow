import { useEffect, useRef, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { ChevronDown, FileText } from "lucide-react"

export type RecentQuickAccessFile = {
  name: string
  path: string
  modifiedAt: number
}

const modifiedTime = new Intl.DateTimeFormat("zh-CN", { dateStyle: "medium", timeStyle: "short" })

export function RecentFilesToggle({ name, expanded, panelId, onToggle, className = "" }: {
  name: string
  expanded: boolean
  panelId: string
  onToggle: () => void
  className?: string
}) {
  const label = `“${name}”最近修改的文件`
  return <button type="button" aria-label={label} title={label} aria-expanded={expanded}
    aria-controls={expanded ? panelId : undefined} onClick={onToggle}
    className={`grid h-8 w-8 shrink-0 place-items-center rounded-md hover:bg-current/10 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-[-2px] ${className}`}>
    <ChevronDown aria-hidden="true" size={15} className={expanded ? "rotate-180" : undefined} />
  </button>
}

export function QuickAccessRecentFiles({ panelId, path, onOpen }: {
  panelId: string
  path: string
  onOpen: (file: RecentQuickAccessFile) => void
}) {
  const [files, setFiles] = useState<RecentQuickAccessFile[] | null>(null)
  const [error, setError] = useState("")
  const panel = useRef<HTMLElement>(null)

  useEffect(() => {
    let active = true
    void invoke<RecentQuickAccessFile[]>("list_quick_access_recent_files", { path }).then(result => {
      if (active) setFiles(result)
    }).catch(failure => {
      if (active) setError(String(failure))
    })
    return () => { active = false }
  }, [path])

  useEffect(() => {
    const section = panel.current
    const scroller = section?.closest<HTMLElement>("[data-quick-access-list]")
    if (!section || !scroller) return
    const bounds = section.getBoundingClientRect()
    const visible = scroller.getBoundingClientRect()
    scroller.scrollTop += Math.max(0, Math.min(bounds.bottom - visible.bottom, bounds.top - visible.top))
  }, [files, error])

  return <section ref={panel} id={panelId} aria-label="最近修改" aria-busy={!files && !error}
    className="mb-1 ml-2 mr-1 border-l border-current/20 pl-2">
    <h3 className="px-1 pt-1 text-[10px] font-medium opacity-75">最近修改</h3>
    {error ? <p role="alert" className="px-1 py-1.5 text-xs">{error}</p>
      : files === null ? <p role="status" className="px-1 py-1.5 text-xs">正在读取文件…</p>
      : files.length === 0 ? <p role="status" className="px-1 py-1.5 text-xs">此文件夹内没有可显示的文件。</p>
      : <ul>
        {files.map(file => <li key={file.path}>
          <button type="button" title={file.path} aria-label={file.name} onClick={() => onOpen(file)}
            className="quick-access-recent-file flex w-full min-w-0 items-center gap-1.5 rounded px-1 py-1 text-left hover:bg-current/10 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-[-2px]">
            <FileText size={13} aria-hidden="true" className="shrink-0 opacity-70" />
            <span className="min-w-0">
              <span className="block truncate text-xs leading-tight">{file.name}</span>
              <time className="block text-[10px] leading-tight opacity-75" dateTime={new Date(file.modifiedAt).toISOString()}>
                {modifiedTime.format(file.modifiedAt)}
              </time>
            </span>
          </button>
        </li>)}
      </ul>}
  </section>
}
