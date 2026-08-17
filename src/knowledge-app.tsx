import React, { useState, useEffect } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'

type Ent = { name: string; type: string }
type Rel = { source: string; target: string; type: string }
type Extracted = { entities: Ent[]; relations: Rel[] }
type Status = { node_count: number; edge_count: number; has_api_key: boolean; last_sync?: any }
type Node = { name: string; etype: string; source: string }
type Graph = { nodes: Node[]; edges: Rel[] }

const Tab = ({ active, onClick, label }: { active: boolean; onClick: () => void; label: string }) => (
  <button onClick={onClick} className={`px-3 py-1.5 text-xs rounded-lg ${active ? 'bg-blue-600 text-white' : 'text-gray-600 hover:bg-gray-100'}`}>{label}</button>
)

export default function KnowledgeApp() {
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
  const [msg, setMsg] = useState('')

  const refresh = () => invoke<Status>('kg_status').then(setStatus).catch(e => setMsg(String(e)))
  const loadGraph = () => invoke<Graph>('kg_get_graph').then(setGraph).catch(e => setMsg(String(e)))
  useEffect(() => { refresh(); loadGraph() }, [])

  const sync = () => {
    setBusy('同步中…')
    invoke<any>('kg_sync').then(r => { setMsg('同步完成，新增实体 ' + r.node_added); refresh(); loadGraph() }).catch(e => setMsg(String(e))).finally(() => setBusy(''))
  }
  const importFiles = async () => {
    const s = await open({ multiple: true, filters: [{ name: '文档', extensions: ['xlsx', 'docx'] }] })
    if (!s) return
    const paths = Array.isArray(s) ? s : [s]
    setBusy('导入中…')
    invoke<any>('kg_import_files', { paths }).then(r => { setMsg('导入完成 ' + JSON.stringify(r)); refresh(); loadGraph() }).catch(e => setMsg(String(e))).finally(() => setBusy(''))
  }
  const extract = () => {
    setBusy('识别中…')
    invoke<Extracted>('kg_extract_text', { text }).then(setExtracted).catch(e => setMsg(String(e))).finally(() => setBusy(''))
  }
  const addToGraph = () => invoke('kg_add_extracted', { payload: extracted }).then(() => { setMsg('已加入图谱'); setExtracted(null); refresh(); loadGraph() }).catch(e => setMsg(String(e)))
  const search = () => invoke<{ node: Node; edges: Rel[] }[]>('kg_search', { query: q }).then(setResults).catch(e => setMsg(String(e)))
  const pick = (name: string) => { setSel(name); const hit = results.find(x => x.node.name === name); setSelEdges(hit ? hit.edges : []) }

  return (
    <div className="flex flex-col h-full p-3 gap-3 bg-[#F8F9FA] text-sm">
      <div className="flex items-center justify-between">
        <h1 className="text-base font-semibold">语义知识库</h1>
        <div className="text-xs text-gray-500">{status ? `实体 ${status.node_count} · 关系 ${status.edge_count}${status.has_api_key ? '' : ' · 未配 key(正则兜底)'}` : '加载中…'}</div>
      </div>

      <div className="flex gap-2">
        <Tab active={tab==='sync'} onClick={()=>setTab('sync')} label="剪贴板+对账" />
        <Tab active={tab==='file'} onClick={()=>setTab('file')} label="文件导入" />
        <Tab active={tab==='paste'} onClick={()=>setTab('paste')} label="粘贴识别" />
        <Tab active={tab==='graph'} onClick={()=>setTab('graph')} label="图谱浏览" />
      </div>

      {tab === 'sync' && (
        <div className="flex flex-col gap-2">
          <div className="text-xs text-gray-500">{status?.last_sync ? `上次同步：${new Date(status.last_sync.at*1000).toLocaleString()}` : '尚未同步'}</div>
          <button onClick={sync} disabled={!!busy} className="px-3 py-2 bg-blue-600 text-white rounded-lg text-xs disabled:opacity-50">{busy || '同步入图'}</button>
        </div>
      )}
      {tab === 'file' && (
        <div className="flex flex-col gap-2">
          <button onClick={importFiles} className="px-3 py-2 bg-blue-600 text-white rounded-lg text-xs">导入 Excel / Word</button>
          <div className="text-xs text-gray-400">支持 .xlsx、.docx</div>
        </div>
      )}
      {tab === 'paste' && (
        <div className="flex flex-col gap-2 flex-1 min-h-0">
          <textarea value={text} onChange={e => setText(e.target.value)} placeholder="粘贴文本或 Excel 表格…" className="flex-1 p-2 text-xs border border-gray-200 rounded-lg resize-none" />
          <button onClick={extract} disabled={!text || !!busy} className="px-3 py-2 bg-blue-600 text-white rounded-lg text-xs disabled:opacity-50">{busy || '识别'}</button>
          {extracted && (
            <div className="border rounded-lg p-2 max-h-48 overflow-y-auto">
              <div className="text-xs font-medium mb-1">识别结果</div>
              {extracted.entities.map((e,i) => <div key={i} className="text-xs">▪ {e.name} <span className="text-gray-400">({e.type})</span></div>)}
              {extracted.relations.map((r,i) => <div key={i} className="text-xs text-gray-500">→ {r.source} —{r.type}→ {r.target}</div>)}
              <button onClick={addToGraph} className="px-3 py-2 bg-green-600 text-white rounded-lg text-xs mt-1">加入图谱</button>
            </div>
          )}
        </div>
      )}
      {tab === 'graph' && (
        <div className="flex flex-col gap-2 flex-1 min-h-0">
          <div className="flex gap-2">
            <input value={q} onChange={e => setQ(e.target.value)} onKeyDown={e => e.key === 'Enter' && search()} placeholder="搜索实体…" className="flex-1 p-1.5 text-xs border border-gray-200 rounded" />
            <button onClick={search} className="px-3 py-1.5 bg-gray-700 text-white rounded text-xs">搜索</button>
          </div>
          <div className="flex gap-2 flex-1 min-h-0">
            <div className="w-1/2 border rounded-lg overflow-y-auto p-2">
              {(results.length ? results.map(r => r.node) : graph.nodes).map(n => (
                <div key={n.name} onClick={() => pick(n.name)} className={`text-xs py-1 px-1 cursor-pointer rounded ${sel===n.name ? 'bg-blue-100' : 'hover:bg-gray-100'}`}>
                  {n.name} <span className="text-gray-400">({n.etype})</span>
                </div>
              ))}
            </div>
            <div className="w-1/2 border rounded-lg overflow-y-auto p-2">
              <div className="text-xs font-medium mb-1">{sel || '选择一个实体'}</div>
              {selEdges.map((r,i) => <div key={i} className="text-xs py-0.5">{r.source} —{r.type}→ {r.target}</div>)}
            </div>
          </div>
        </div>
      )}

      <div className="text-xs text-red-500 break-all">{msg}</div>
    </div>
  )
}
