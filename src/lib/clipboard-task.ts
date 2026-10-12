export interface ClipboardTaskSource {
  id: string
  content: string
  type: string
  timestamp: number
  fileName?: string | null
  filePath?: string | null
}

export interface TaskSuggestion {
  title: string
  deadline: Date | null
  dateOnly: boolean
  links: { title: string; url: string }[]
  suggested: boolean
}

export async function clipboardTaskKey(source: ClipboardTaskSource): Promise<string> {
  const value = source.type === "file" ? `file:${source.filePath || source.content}` : `text:${source.content}`
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(value))
  return [...new Uint8Array(digest)].map(b => b.toString(16).padStart(2, "0")).join("")
}

const KEYWORDS = /发票|收入|数据|excel|申报|填写|核对|反馈|上报|提交|补充资料|周|点/i
const ACTION = /截止|最迟|请于|请在|之前|前提交|前反馈|前完成|前核对|前申报|前上报/
const SHARED_HOSTS: Record<string, string> = {
  "docs.qq.com": "腾讯文档", "kdocs.cn": "金山文档", "www.kdocs.cn": "金山文档",
  "docs.wps.cn": "金山文档",
  "shimo.im": "石墨文档", "www.shimo.im": "石墨文档",
  "feishu.cn": "飞书文档", "www.feishu.cn": "飞书文档",
}

function extractLinks(text: string) {
  return [...text.matchAll(/https?:\/\/[^\s<>"{}|\\^`\[\]]+/g)].flatMap(match => {
    const url = match[0].replace(/[，。；、,.!?！？)）]+$/, "")
    try {
      const parsed = new URL(url)
      const host = parsed.hostname.toLowerCase()
      const title = SHARED_HOSTS[host] || (host.endsWith(".feishu.cn") ? "飞书文档" : undefined)
      const path = parsed.pathname.toLowerCase()
      const documentPath = host === "docs.qq.com" ? /^\/(?:sheet|doc|form|slide|mind|page)\//.test(path)
        : host.endsWith("feishu.cn") ? /^\/(?:docx|docs|sheets|base|wiki|share)\//.test(path)
          : path.length > 1
      return title && documentPath ? [{ title, url }] : []
    } catch { return [] }
  })
}

function deadlineFromText(text: string, copiedAt: number): Date | null {
  if (!ACTION.test(text) || /截至\s*\d{1,4}年?\d{1,2}月\d{1,2}日?的/.test(text)) return null
  const base = new Date(copiedAt)
  const explicitMatches = [...text.matchAll(/(?:(\d{4})年)?(\d{1,2})月(\d{1,2})[日号]?/g)]
  const relativeMatches = [...text.matchAll(/(今天|明天|后天|本周[一二三四五六日天]|下周[一二三四五六日天]|周[一二三四五六日天])/g)]
  if (explicitMatches.length + relativeMatches.length !== 1) return null
  const explicit = explicitMatches[0]
  const relative = relativeMatches[0]
  if (!explicit && !relative) return null
  const date = explicit
    ? new Date(Number(explicit[1] || base.getFullYear()), Number(explicit[2]) - 1, Number(explicit[3]))
    : new Date(base.getFullYear(), base.getMonth(), base.getDate())
  if (explicit && (date.getFullYear() !== Number(explicit[1] || base.getFullYear()) || date.getMonth() !== Number(explicit[2]) - 1 || date.getDate() !== Number(explicit[3]))) return null
  if (relative && !explicit) {
    if (relative[1] === "明天") date.setDate(date.getDate() + 1)
    else if (relative[1] === "后天") date.setDate(date.getDate() + 2)
    else if (relative[1].includes("周")) {
      const weekday = "一二三四五六日天".indexOf(relative[1].slice(-1)) + 1
      const mondayOffset = (base.getDay() + 6) % 7
      const extraWeek = relative[1].startsWith("下") ? 7 : 0
      date.setDate(date.getDate() - mondayOffset + Math.min(weekday, 7) - 1 + extraWeek)
    }
  }
  const time = text.match(/(上午|下午|晚上|中午)?\s*(\d{1,2})(?:点|时|:)(\d{1,2})?分?/)
  let hour = time ? Number(time[2]) : 23
  const minute = time?.[3] ? Number(time[3]) : 59
  if (time?.[1] && /下午|晚上/.test(time[1]) && hour < 12) hour += 12
  if (hour > 23 || minute > 59) return null
  date.setHours(hour, minute, 0, 0)
  return date
}

export function suggestClipboardTask(source: ClipboardTaskSource): TaskSuggestion {
  const text = source.type === "file" ? source.fileName || source.content : source.content
  const body = text.replace(/https?:\/\/[^\s]+/g, " ").trim()
  const links = source.type === "file" ? [] : extractLinks(source.content)
  const deadline = source.type === "file" ? null : deadlineFromText(body, source.timestamp)
  const dateOnly = !!deadline && !/(上午|下午|晚上|中午)?\s*\d{1,2}(?:点|时|:)/.test(body)
  const title = (body.split(/[。！!\n]/).map(s => s.trim()).find(Boolean) || source.fileName || "剪贴板待办").slice(0, 60)
  return { title, deadline, dateOnly, links, suggested: KEYWORDS.test(body) && links.length > 0 && !!deadline }
}
