import { useState, useEffect } from 'react'
import { AnimatePresence, motion, useReducedMotion } from 'framer-motion'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Textarea } from '@/components/ui/textarea'
import { Badge } from '@/components/ui/badge'
import { Network, Sparkles, FolderPlus, ClipboardList, Search, RefreshCw, Upload } from 'lucide-react'

type Ent = { name: string; type: string }
type Rel = { source: string; target: string; type: string }
type Extracted = { entities: Ent[]; relations: Rel[] }
type Status = { node_count: number; edge_count: number; has_api_key: boolean; last_sync?: any }
type Node = { name: string; etype: string; source: string }
type Graph = { nodes: Node[]; edges: Rel[] }

const TABS = [
  { key: 'sync', label: '同步入图', icon: ClipboardList },
  { key: 'file', label: '文件导入', icon: Upload },
  { key: 'paste', label: '粘贴识别', icon: Sparkles },
  { key: 'graph', label: '图谱浏览', icon: Network },
]

export default function KnowledgeApp() {
  const reducedMotion = useReducedMotion()
  const [status, setStatus] = useState<Status | null>(null)
  const [tab, setTab] = useState('sync')
  const [text, setText] = useState('')
  const [extracted, setExtracted] = useState<Extracted | null>(null)
  const [graph, setGraph] = useState<Graph>({ nodes: [], edges: [] })
  const [q, setQ] = useState('')
  const [results, setResults] = useState<{ node: Node; edges: Rel[] }[]>([])
  const [sel, setSel] = useState('')
  const [selEdges, setSelEdges] = useState<Rel[]>([])
  const [busy, setBusy] = useState('')
  const [msg, setMsg] = useState<{ kind: 'ok' | 'err'; text: string } | null>(null)

  const refresh = () => invoke<Status>('kg_status').then(setStatus).catch(e => setMsg({ kind: 'err', text: String(e) }))
  const loadGraph = () => invoke<Graph>('kg_get_graph').then(setGraph).catch(e => setMsg({ kind: 'err', text: String(e) }))
  useEffect(() => { refresh(); loadGraph() }, [])

  const sync = () => {
    setBusy('sync')
    invoke<any>('kg_sync')
      .then(r => { setMsg({ kind: 'ok', text: `同步完成：新增实体 ${r.node_added}，当前 ${r.node_count} 实体 / ${r.edge_count} 关系` }); refresh(); loadGraph() })
      .catch(e => setMsg({ kind: 'err', text: String(e) }))
      .finally(() => setBusy(''))
  }

  const importFiles = async () => {
    const s = await open({ multiple: true, filters: [{ name: '文档', extensions: ['xlsx', 'docx'] }] })
      .catch(e => { setMsg({ kind: 'err', text: String(e) }); return null })
    if (!s) return
    const paths = Array.isArray(s) ? s : [s]
    setBusy('file')
    invoke<any>('kg_import_files', { paths })
      .then(r => { setMsg({ kind: 'ok', text: `导入完成：${r.filter((x: any) => x.ok).length}/${r.length} 个成功` }); refresh(); loadGraph() })
      .catch(e => setMsg({ kind: 'err', text: String(e) }))
      .finally(() => setBusy(''))
  }

  const extract = () => {
    setBusy('paste')
    invoke<Extracted>('kg_extract_text', { text })
      .then(setExtracted)
      .catch(e => setMsg({ kind: 'err', text: String(e) }))
      .finally(() => setBusy(''))
  }

  const addToGraph = () => invoke('kg_add_extracted', { payload: extracted })
    .then(() => { setMsg({ kind: 'ok', text: '已加入图谱' }); setExtracted(null); refresh(); loadGraph() })
    .catch(e => setMsg({ kind: 'err', text: String(e) }))

  const search = () => invoke<{ node: Node; edges: Rel[] }[]>('kg_search', { query: q })
    .then(setResults).catch(e => setMsg({ kind: 'err', text: String(e) }))

  const pick = (name: string) => { setSel(name); const hit = results.find(x => x.node.name === name); setSelEdges(hit ? hit.edges : []) }

  return (
    <div className="h-full flex flex-col bg-background text-foreground">
      {/* header */}
      <div className="px-4 py-3 border-b border-border/50 flex items-center justify-between shrink-0">
        <div className="flex items-center gap-2">
          <Network className="h-4 w-4 text-primary" />
          <h1 className="text-sm font-medium">语义知识库</h1>
        </div>
        <div className="flex items-center gap-2">
          {status && <span className="text-xs text-muted-foreground">实体 {status.node_count} · 关系 {status.edge_count}</span>}
          {status && !status.has_api_key && <Badge variant="secondary" className="text-xs">未配 key · 正则兜底</Badge>}
        </div>
      </div>

      {/* tabs */}
      <div className="px-4 pt-3 shrink-0">
        <div className="inline-flex w-full rounded-lg bg-secondary/50 p-1">
          {TABS.map(t => {
            const Icon = t.icon
            return (
              <button key={t.key} onClick={() => setTab(t.key)} aria-pressed={tab === t.key}
                className={`relative isolate flex-1 flex items-center justify-center gap-1.5 rounded-md py-1.5 text-xs transition-colors ${tab === t.key ? 'text-foreground' : 'text-muted-foreground hover:text-foreground'}`}>
                {tab === t.key && <motion.span layoutId="knowledge-active-tab" className="absolute inset-0 -z-10 rounded-md bg-background shadow-sm" transition={reducedMotion ? { duration: 0 } : { type: 'spring', stiffness: 470, damping: 38 }} />}
                <Icon className="h-3.5 w-3.5" />{t.label}
              </button>
            )
          })}
        </div>
      </div>

      {/* content */}
      <div className="flex-1 overflow-y-auto px-4 py-3 min-h-0">
        <AnimatePresence mode="wait" initial={false}>
        <motion.div key={tab} initial={{ opacity: 0, y: reducedMotion ? 0 : 5 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: reducedMotion ? 0 : -3, transition: { duration: 0.1 } }} transition={{ duration: reducedMotion ? 0.12 : 0.18, ease: [0.25, 1, 0.5, 1] }}>
        {tab === 'sync' && (
          <div className="rounded-xl border bg-card/60 shadow-sm p-4 space-y-3">
            <div className="text-xs text-muted-foreground">
              {status?.last_sync
                ? `上次同步：${new Date(status.last_sync.at * 1000).toLocaleString()}`
                : '把剪贴板历史与对账数据抽取成知识图谱（对方单位、项目、金额、日期等实体）。'}
            </div>
            <Button onClick={sync} disabled={!!busy} className="w-full gap-1.5" size="sm">
              <RefreshCw className={`h-3.5 w-3.5 ${busy === 'sync' ? 'animate-spin' : ''}`} />
              {busy === 'sync' ? '同步中…' : '同步入图'}
            </Button>
          </div>
        )}

        {tab === 'file' && (
          <div className="rounded-xl border bg-card/60 shadow-sm p-4 space-y-3">
            <div className="text-xs text-muted-foreground">选择 .xlsx 或 .docx 文档，抽取其中的实体与关系入图。</div>
            <Button onClick={importFiles} disabled={!!busy} className="w-full gap-1.5" size="sm">
              <FolderPlus className="h-3.5 w-3.5" />
              {busy === 'file' ? '导入中…' : '导入 Excel / Word'}
            </Button>
          </div>
        )}

        {tab === 'paste' && (
          <div className="rounded-xl border bg-card/60 shadow-sm p-4 space-y-3">
            <Textarea value={text} onChange={e => setText(e.target.value)} placeholder="粘贴一段文本或 Excel 表格…" className="min-h-[140px] text-xs" />
            <Button onClick={extract} disabled={!text || !!busy} className="w-full gap-1.5" size="sm">
              <Sparkles className="h-3.5 w-3.5" />
              {busy === 'paste' ? '识别中…' : '识别'}
            </Button>
            {extracted && (
              <div className="rounded-lg border bg-background/60 p-3 space-y-2 max-h-48 overflow-y-auto">
                <div className="text-xs font-medium">识别结果（实体 {extracted.entities.length} · 关系 {extracted.relations.length}）</div>
                {extracted.entities.map((e, i) => <div key={i} className="text-xs">▪ {e.name} <span className="text-muted-foreground">({e.type})</span></div>)}
                {extracted.relations.map((r, i) => <div key={i} className="text-xs text-muted-foreground">→ {r.source} —{r.type}→ {r.target}</div>)}
                <Button onClick={addToGraph} variant="secondary" className="w-full" size="sm">加入图谱</Button>
              </div>
            )}
          </div>
        )}

        {tab === 'graph' && (
          <div className="rounded-xl border bg-card/60 shadow-sm p-4 space-y-3">
            <div className="flex gap-2">
              <Input value={q} onChange={e => setQ(e.target.value)} onKeyDown={e => e.key === 'Enter' && search()} placeholder="搜索实体…" className="text-xs" />
              <Button onClick={search} size="sm" variant="outline" className="gap-1.5 shrink-0"><Search className="h-3.5 w-3.5" />搜索</Button>
            </div>
            <div className="flex gap-2 min-h-[240px]">
              <div className="w-1/2 rounded-lg border p-2 overflow-y-auto">
                {(results.length ? results.map(r => r.node) : graph.nodes).map(n => (
                  <div key={n.name} onClick={() => pick(n.name)} className={`text-xs py-1.5 px-2 cursor-pointer rounded-md ${sel === n.name ? 'bg-secondary' : 'hover:bg-secondary/50'}`}>
                    {n.name} <span className="text-muted-foreground">({n.etype})</span>
                  </div>
                ))}
                {!results.length && graph.nodes.length === 0 && <div className="text-xs text-muted-foreground py-2 text-center">暂无实体，请先同步或导入。</div>}
              </div>
              <div className="w-1/2 rounded-lg border p-2 overflow-y-auto">
                <div className="text-xs font-medium mb-1">{sel || '选择一个实体查看关系'}</div>
                {selEdges.map((r, i) => <div key={i} className="text-xs py-0.5">{r.source} —{r.type}→ {r.target}</div>)}
              </div>
            </div>
          </div>
        )}
        </motion.div>
        </AnimatePresence>
      </div>

      {/* footer msg */}
      {msg && (
        <div className="px-4 pb-3 shrink-0">
          <div className={`text-xs px-3 py-2 rounded-lg ${msg.kind === 'ok' ? 'bg-secondary/50 text-foreground' : 'bg-destructive/10 text-destructive'}`}>{msg.text}</div>
        </div>
      )}
    </div>
  )
}
