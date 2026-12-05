import { useEffect, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { ChevronDown, ExternalLink, Newspaper, RefreshCw } from "lucide-react"
import "./ai-news.css"

type View = "featured" | "daily"
type NewsItem = {
  id: string
  title: string
  summary: string
  source: string
  publishedAt: string
  url: string
  originalUrl: string | null
}
type Snapshot = {
  items: NewsItem[]
  fetchedAt: string
  freshUntil: string
  reportDate: string | null
  reportUrl: string | null
}
type Feed = { view: View; snapshot: Snapshot | null; loading: boolean; error: string }

const columns: { view: View; label: string }[] = [
  { view: "featured", label: "精选" },
  { view: "daily", label: "日报" },
]
const publicationTime = new Intl.DateTimeFormat("zh-CN", {
  year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit",
  hour12: false,
})

function formatTime(value: string) {
  if (/^\d{4}-\d{2}-\d{2}$/.test(value)) return value
  const date = new Date(value)
  return Number.isFinite(date.getTime()) ? publicationTime.format(date) : ""
}

function SourceLink({ url, label }: { url: string; label: string }) {
  const [error, setError] = useState("")
  async function openLink() {
    setError("")
    try {
      await invoke("ai_news_open_link", { url })
    } catch {
      setError("无法打开链接，请检查默认浏览器后重试。")
    }
  }
  return (
    <span className="inline-flex flex-wrap items-center gap-2">
      <button type="button" onClick={() => void openLink()} className="ai-news-link">
        {label}<ExternalLink size={13} aria-hidden />
      </button>
      {error && <span role="alert" className="text-xs text-destructive">{error}</span>}
    </span>
  )
}

function Article({ item, reportUrl }: { item: NewsItem; reportUrl: string | null }) {
  const when = formatTime(item.publishedAt)
  return (
    <li>
      <details className="ai-news-story group">
        <summary>
          <span className="min-w-0">
            <span className="ai-news-headline">{item.title}</span>
            <span className="ai-news-meta">
              {item.source && <span>{item.source}</span>}
              {when && <time dateTime={item.publishedAt}>{when}</time>}
            </span>
          </span>
          <ChevronDown className="ai-news-chevron" size={16} aria-hidden />
        </summary>
        <div className="ai-news-detail">
          <p>{item.summary || "该条资讯暂无摘要。"}</p>
          <div className="flex flex-wrap items-center gap-x-5 gap-y-1">
            {item.originalUrl && item.originalUrl !== reportUrl && <SourceLink url={item.originalUrl} label="查看原文" />}
            {item.url && item.url !== item.originalUrl && item.url !== reportUrl && <SourceLink url={item.url} label="在 AIHOT 阅读" />}
          </div>
        </div>
      </details>
    </li>
  )
}

export default function AiNewsApp() {
  const [request, setRequest] = useState({ view: "featured" as View, manual: false })
  const { view } = request
  const [feed, setFeed] = useState<Feed>({ view, snapshot: null, loading: true, error: "" })

  useEffect(() => {
    let current = true
    async function load() {
      setFeed(previous => ({
        view, snapshot: previous.view === view ? previous.snapshot : null, loading: true, error: "",
      }))
      // Opening a column always reads its local copy before making a network request.
      const cached = await invoke<Snapshot | null>("ai_news_cached", { view }).catch(() => null)
      if (!current) return
      if (cached) {
        const fresh = !request.manual && Date.parse(cached.freshUntil) > Date.now()
        setFeed({ view, snapshot: cached, loading: !fresh, error: "" })
        if (fresh) return
      }
      try {
        const snapshot = await invoke<Snapshot>("ai_news_refresh", { view })
        if (current) setFeed({ view, snapshot, loading: false, error: "" })
      } catch (error) {
        if (current) setFeed(previous => ({ ...previous, loading: false, error: String(error) || "连接失败" }))
      }
    }
    void load()
    return () => { current = false }
  }, [request, view])

  const snapshot = feed.view === view ? feed.snapshot : null
  const loading = feed.view !== view || feed.loading
  const error = feed.view === view ? feed.error : ""
  const refresh = () => setRequest({ view, manual: true })
  return (
    <main className="ai-news">
      <header className="ai-news-header">
        <div className="ai-news-width">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h1 className="flex items-center gap-2 text-lg font-semibold">
              <Newspaper size={20} className="text-primary" aria-hidden />AI 资讯
            </h1>
            <button type="button" className="ai-news-refresh" onClick={refresh} disabled={loading}>
              <RefreshCw size={14} className={loading ? "motion-safe:animate-spin" : ""} aria-hidden />
              {loading ? "更新中" : error ? "重试" : "刷新"}
            </button>
          </div>
          <div className="ai-news-toolbar">
            <div className="ai-news-switch" role="group" aria-label="资讯栏目">
              {columns.map(column => (
                <button type="button" key={column.view} aria-pressed={view === column.view}
                  onClick={() => { if (column.view !== view) setRequest({ view: column.view, manual: false }) }}>
                  {column.label}
                </button>
              ))}
            </div>
            <div className="text-xs text-muted-foreground">
              AIHOT{snapshot && <> · <time dateTime={snapshot.fetchedAt}>{formatTime(snapshot.fetchedAt)} 更新</time></>}
            </div>
          </div>
        </div>
      </header>
      <section key={view} className="ai-news-scroll" aria-label={view === "featured" ? "AIHOT 精选" : "AIHOT 日报"}
        tabIndex={0}>
        <div className="ai-news-width py-3">
          {error && (
            <div className="ai-news-notice" role="alert">
              <strong>{snapshot ? "更新失败，正在显示上次保存的内容。" : "暂时无法载入资讯。"}</strong>
              <p>{error}</p>
            </div>
          )}
          {snapshot && view === "daily" && snapshot.reportDate && (
            <div className="ai-news-edition">
              <h2><time dateTime={snapshot.reportDate}>{snapshot.reportDate}</time> 日报</h2>
              {snapshot.reportUrl && <SourceLink url={snapshot.reportUrl} label="阅读完整日报" />}
            </div>
          )}
          {snapshot && snapshot.items.length > 0 ? (
            <ul className="ai-news-list">
              {snapshot.items.map(item => <Article key={item.id} item={item} reportUrl={snapshot.reportUrl} />)}
            </ul>
          ) : (snapshot || !error) && (
            <p className="ai-news-empty" role="status">
              {loading ? "正在读取资讯…" : (view === "daily" ? "暂无日报。" : "暂无精选资讯。")}
            </p>
          )}
        </div>
      </section>
    </main>
  )
}
