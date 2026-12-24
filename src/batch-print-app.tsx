import PrintPlanner, { newPlan, type Plan } from './print-planner'
import { movePaths } from './lib/business'
import { GripVertical, ArrowDownWideNarrow } from 'lucide-react'
import './print-planner.css'
import { useCallback, useEffect, useRef, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { open } from '@tauri-apps/plugin-dialog'
import { ArrowDown, ArrowUp, FileText, FolderPlus, Printer, RotateCcw, Trash2 } from 'lucide-react'
import BatchImagePanel from './batch-image-panel'

type PrintFile = { path: string; name: string; kind: 'pdf' | 'image' | 'office' | 'unsupported'; error: string | null; pages: number | null }
export type QueueFile = PrintFile & { selected: boolean; copies: number; range: string; processed?: string; status: 'ready' | 'printing' | 'submitted' | 'failed'; message: string }
type PrinterInfo = { name: string; is_default: boolean }

function pageCount(file: QueueFile): number | null {
  if (file.kind !== 'pdf' || !file.range.trim()) return file.pages
  const parts = file.range.replaceAll('，', ',').split(',')
  if (parts.length > 10) return null
  let count = 0
  for (const part of parts) {
    if (!/^\s*\d+\s*(?:-\s*\d+\s*)?$/.test(part)) return null
    const [first, last = first] = part.split('-').map(Number)
    if (first < 1 || last < first || (file.pages !== null && last > file.pages)) return null
    count += last - first + 1
  }
  return count
}

export default function BatchPrintApp() {
  const [files, setFiles] = useState<QueueFile[]>([])
  const [view, setView] = useState<'documents' | 'images'>('documents')
  const [printers, setPrinters] = useState<PrinterInfo[]>([])
  const [printer, setPrinter] = useState('')
  const [scale, setScale] = useState('fit')
  const [imageScale, setImageScale] = useState('fit')
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState('')
  const [shellEnabled, setShellEnabled] = useState(false)
  const [shellBusy, setShellBusy] = useState(false)
  const [shellReadiness, setShellReadiness] = useState('正在检查右键菜单组件…')
  const stop = useRef(false)
  const [dropping,dropHint]=useState(false)
  const [planning,planOpen]=useState(false)
  const [plan,setPlan]=useState<Plan>(newPlan)
  const [marked,mark]=useState(new Set<string>())
  const anchor=useRef('')
  const list=useRef<HTMLDivElement>(null)
  const previous=useRef<{files:Pick<QueueFile,'path'|'selected'>[];plan:Plan}[]>([])
  const [undoCount,setUndoCount]=useState(0)
  const dragging=useRef<{moving:Set<string>;startY:number;target:string;after:boolean}|null>(null)
  const [line,setLine]=useState<{target:string;after:boolean}|null>(null)
  const snapshot=()=>{
    previous.current=[...previous.current.slice(-14),{files:files.map(({path,selected})=>({path,selected})),plan}]
    setUndoCount(previous.current.length)
  }
  const undo=()=>{
    const old=previous.current.pop()
    if(!old)return
    setUndoCount(previous.current.length)
    const map=new Map(files.map(f=>[f.path,f]))
    const ordered:QueueFile[]=[]
    for(const {path,selected} of old.files){
      const f=map.get(path)
      if(f){ordered.push({...f,selected});map.delete(path)}
    }
    setFiles([...ordered,...map.values()])
    setPlan(old.plan);mark(new Set())
  }
  function begin(e:React.PointerEvent<HTMLElement>,path:string){
    if(busy||e.button!==0)return
    e.preventDefault()
    const next=new Set(marked)
    const a=files.findIndex(f=>f.path===anchor.current),b=files.findIndex(f=>f.path===path)
    if(e.shiftKey&&a>=0){
      for(const f of files.slice(Math.min(a,b),Math.max(a,b)+1))next.add(f.path)
      mark(next);return
    }
    anchor.current=path
    if(e.ctrlKey||e.metaKey){
      if(next.has(path))next.delete(path);else next.add(path)
      mark(next);return
    }
    const moving=next.has(path)?next:new Set([path])
    mark(moving)
    e.currentTarget.setPointerCapture(e.pointerId)
    dragging.current={moving,startY:e.clientY,target:'',after:false}
  }
  function drag(e:React.PointerEvent){
    const d=dragging.current,box=list.current
    if(!d||!box||(!d.target&&Math.abs(e.clientY-d.startY)<4))return
    const r=box.getBoundingClientRect()
    if(e.clientY<r.top+28)box.scrollTop-=18
    if(e.clientY>r.bottom-28)box.scrollTop+=18
    const row=document.elementFromPoint(e.clientX,Math.max(r.top+2,Math.min(e.clientY,r.bottom-2)))?.closest<HTMLElement>('[data-queue-row]')
    d.target=row?.dataset.queueRow||''
    if(row){const rect=row.getBoundingClientRect();d.after=e.clientY>rect.top+rect.height/2}
    setLine({target:d.target,after:d.after})
  }
  function end(apply:boolean){
    const d=dragging.current
    if(!busy&&apply&&d?.target&&!d.moving.has(d.target)){
      snapshot();setFiles(items=>movePaths(items,d.moving,d.target,d.after));mark(new Set())
    }
    dragging.current=null;setLine(null)
  }


  const addPaths = useCallback(async (paths: string[]) => {
    if (!paths.length) return
    try {
      const inspected = await invoke<PrintFile[]>('batch_print_inspect', { paths })
      setFiles(current => {
        const existing = new Set(current.map(file => file.path.toLocaleLowerCase()))
        return [...current, ...inspected.filter(file => !existing.has(file.path.toLocaleLowerCase()))
          .map(file => ({ ...file, selected: !file.error, copies: 1, range: '', status: file.error ? 'failed' as const : 'ready' as const, message: file.error || '' }))]
      })
      setNotice('')
    } catch (error) { setNotice(String(error)) }
  }, [])

  const receivePending = useCallback(async () => {
    try { await addPaths(await invoke<string[]>('batch_print_take_pending')) }
    catch (error) { setNotice(String(error)) }
  }, [addPaths])

  useEffect(() => {
    let active = true
    const event = listen('batch-print-files-added', () => { void receivePending() })
    void event.then(() => { if (active) void receivePending() }).catch(e => { if (active) setNotice(String(e)) })
    const drop = getCurrentWebview().onDragDropEvent(({ payload }) => {
      if(!active)return
      dropHint(payload.type==='enter'||payload.type==='over')
      if (payload.type === 'drop') { setView('documents'); void addPaths(payload.paths) }
    })
    return () => { active = false; void event.then(unlisten => unlisten()); void drop.then(unlisten => unlisten()) }
  }, [addPaths, receivePending])

  useEffect(() => {
    invoke<PrinterInfo[]>('batch_print_printers').then(items => {
      setPrinters(items)
      setPrinter(items.find(item => item.is_default)?.name || items[0]?.name || '')
    }).catch(error => setNotice(`读取打印机失败：${error}`))
  }, [])

  const refreshShell = useCallback(async () => {
    try {
      const [enabled, readiness] = await Promise.all([
        invoke<boolean>('batch_print_shell_status'),
        invoke<string>('batch_print_shell_readiness'),
      ])
      setShellEnabled(enabled)
      setShellReadiness(readiness)
    } catch (error) { setNotice(String(error)) }
  }, [])

  useEffect(() => { void refreshShell() }, [refreshShell])

  const changeShell = async () => {
    setShellBusy(true)
    try {
      const message = await invoke<string>('batch_print_shell_change', { enable: !shellEnabled })
      await refreshShell()
      setNotice(message)
    } catch (error) { setNotice(String(error)) }
    finally { setShellBusy(false) }
  }

  const chooseFiles = async () => {
    const selected = await open({ multiple: true, filters: [{
      name: 'PDF、图片和 Office 文档',
      extensions: ['pdf', 'png', 'jpg', 'jpeg', 'jfif', 'gif', 'tif', 'tiff', 'bmp', 'webp', 'doc', 'docx', 'xls', 'xlsx', 'ppt', 'pptx'],
    }] })
    if (selected) await addPaths(Array.isArray(selected) ? selected : [selected])
  }

  const chooseFolder = async () => {
    const selected = await open({ directory: true, multiple: false })
    if (!selected || Array.isArray(selected)) return
    try { await addPaths(await invoke<string[]>('batch_print_list_folder', { path: selected })) }
    catch (error) { setNotice(String(error)) }
  }

  const updateFile = (path: string, patch: Partial<QueueFile>) => setFiles(current => current.map(file => file.path === path ? { ...file, ...patch, status: Object.hasOwn(patch, 'selected') ? file.status : 'ready' } : file))
  const removeFile = (path: string) => setFiles(current => current.filter(file => file.path !== path))

  const updateStatus = (path: string, status: QueueFile['status'], message: string) => {
    setFiles(current => current.map(file => file.path === path ? { ...file, status, message } : file))
  }

  const startPrint = async () => {
    const pending = files.filter(file => file.selected && !file.error && (file.status === 'ready' || file.status === 'failed'))
    if (!pending.length) return
    if (pending.some(file => file.kind !== 'office') && !printer) { setNotice('请先选择打印机'); return }
    const invalid = pending.find(file => file.kind === 'pdf' && pageCount(file) === null)
    if (invalid) { setNotice(`请检查 ${invalid.name} 的页码范围`); return }
    const warnings=pending.filter(f=>plan.alerts[f.path]?.length||plan.projects.length&&(!plan.matches[f.path]?.project||/AI|推测/.test(plan.matches[f.path].reason)))
    if(warnings.length&&!window.confirm('有 '+warnings.length+' 个待打印文件存在异常、推测或尚未匹配项目。仍按当前勾选和顺序提交？'))return
    stop.current = false
    setBusy(true)
    setNotice('')
    for (const file of pending) {
      if (stop.current) break
      updateStatus(file.path, 'printing', '正在提交…')
      try {
        const message = await invoke<string>('batch_print_one', { path: file.path, printer, copies: file.copies, scale: file.kind === 'image' ? imageScale : scale, pageRange: file.range, processedPng: file.processed || null })
        updateStatus(file.path, 'submitted', message)
      } catch (error) { updateStatus(file.path, 'failed', String(error)) }
    }
    setBusy(false)
  }

  const move = (index: number, delta: number) => { snapshot(); setFiles(current => {
    const target = index + delta
    if (target < 0 || target >= current.length) return current
    const next = [...current]; [next[index], next[target]] = [next[target], next[index]]; return next
  }) }

  const defaultPrinter = printers.find(item => item.is_default)?.name || '未设置'
  const documents = files
  const images = files.filter(file => file.kind === 'image')
  const visible = view === 'documents' ? documents : images
  const printable = files.filter(file => file.selected && !file.error).length
  const ready = files.filter(file => file.selected && !file.error && (file.status === 'ready' || file.status === 'failed')).length
  const totalPages = files.filter(file => file.selected && !file.error).reduce((sum, file) => sum + (pageCount(file) || 0) * file.copies, 0)
  const office = files.some(file => file.kind === 'office' && !file.error)

  return <main className="finance-workspace flex h-screen min-h-[600px] flex-col bg-[#f7f6f2] text-[#26322f]">
    <header className="flex items-center justify-between border-b border-[#deded8] bg-[#fffefa] px-6 py-4">
      <div><h1 className="text-xl font-semibold tracking-tight">批量打印</h1><p className="mt-1 text-sm text-[#70807a]">拖入文件，拖动文件名排序。Ctrl 多选，Shift 连选。</p></div>
      <div className="flex gap-1 rounded-lg bg-[#edeee9] p-1" role="tablist" aria-label="打印类型"><button role="tab" aria-selected={view === 'documents'} onClick={() => setView('documents')} className={`rounded-md px-4 py-1.5 text-sm ${view === 'documents' ? 'bg-white shadow-sm' : 'text-[#70807a]'}`}>全部队列 {documents.length}</button><button role="tab" aria-selected={view === 'images'} onClick={() => setView('images')} className={`rounded-md px-4 py-1.5 text-sm ${view === 'images' ? 'bg-white shadow-sm' : 'text-[#70807a]'}`}>图片调整 {images.length}</button></div>
    </header>
    {dropping&&<div className="print-drop">松开鼠标，加入打印队列</div>}
    {planning&&<PrintPlanner files={files} initial={plan} onClose={()=>planOpen(false)} add={addPaths} apply={(p,sorted)=>{snapshot();setFiles(sorted);setPlan(p);setView('documents');planOpen(false);mark(new Set())}}/>}
    <div className="flex min-h-0 flex-1 gap-4 p-5">
      <section className="flex min-w-0 flex-1 flex-col overflow-hidden rounded-xl border border-[#deded8] bg-[#fffefa] shadow-sm">
        {view === 'images' ? <BatchImagePanel files={images} update={updateFile} remove={removeFile} busy={busy} notice={setNotice}/> : <>
          <div className="queue-tools">
            <button className="solid" disabled={busy} onClick={()=>planOpen(true)}><ArrowDownWideNarrow size={16}/>智能排序与核对</button>
            <button disabled={busy||!undoCount} onClick={undo}><RotateCcw size={14}/>撤销排序</button>
            {marked.size>1&&<button onClick={()=>mark(new Set())}>取消多选 · {marked.size}</button>}
            <small>{plan.projects.length?'按项目排列 · '+plan.projects.length+' 个项目':'PDF、Office、图片按此队列提交'}</small>
          </div>
          <div className="grid grid-cols-[30px_minmax(150px,1fr)_48px_105px_65px_73px_70px] items-center gap-2 border-b border-[#e6e6e0] bg-[#f9f9f6] px-3 py-3 text-xs text-[#70807a]"><input type="checkbox" aria-label="全选文件" disabled={busy} checked={documents.some(f=>!f.error) && documents.every(file => file.error||file.selected)} onChange={event => setFiles(current => current.map(file => file.error ? file : { ...file, selected: event.target.checked }))}/><span>文件名</span><span>页数</span><span>打印页码</span><span>份数</span><span>状态</span><span>操作</span></div>
          <div ref={list} className="min-h-0 flex-1 overflow-auto">{documents.length ? documents.map((file, index) => <div key={file.path}>
            {!!plan.projects.length && (index===0 || plan.matches[file.path]?.instance!==plan.matches[documents[index-1].path]?.instance) && <div className="queue-group">{plan.matches[file.path]?.label||plan.matches[file.path]?.project||'未匹配'}</div>}
            <div data-queue-row={file.path} data-marked={marked.has(file.path)} data-insert={line?.target===file.path?(line.after?'below':'above'):undefined} className="grid grid-cols-[30px_minmax(150px,1fr)_48px_105px_65px_73px_70px] items-center gap-2 border-b border-[#eeeeea] px-3 py-2.5 text-sm hover:bg-[#fafbf8]">
            <input type="checkbox" aria-label={`选择 ${file.name}`} checked={file.selected} disabled={!!file.error || busy} onChange={event => updateFile(file.path, { selected: event.target.checked })}/>
            <span className="queue-grip" onPointerDown={e=>begin(e,file.path)} onPointerMove={drag} onPointerUp={()=>end(true)} onPointerCancel={()=>end(false)} onLostPointerCapture={()=>end(false)}>
              <GripVertical size={15}/><span>{index+1}</span>
              <span className="truncate" title={file.path}>{file.name}
                {plan.matches[file.path]&&<small>{plan.matches[file.path].reason}</small>}
                {plan.alerts[file.path]?.length>0&&<b>{plan.alerts[file.path].join(' · ')}</b>}
              </span>
            </span>
            <span className="tabular-nums text-[#70807a]">{file.pages ?? '—'}</span>
            {file.kind === 'pdf' ? <input aria-label={`${file.name} 打印页码`} title="留空为全部，例如 1-3,5" value={file.range} placeholder={file.pages ? `1-${file.pages}` : '全部'} onChange={event => updateFile(file.path, { range: event.target.value })} disabled={busy} className={`w-full rounded-md border px-2 py-1.5 text-xs ${pageCount(file) === null ? 'border-[#b34845]' : 'border-[#d8ded9]'}`}/> : <span className="text-xs text-[#87958f]">{file.kind==='image'?'整张图片':'由 WPS 设置'}</span>}
            <input aria-label={`${file.name} 份数`} type="number" min={1} max={99} value={file.copies} onChange={event => updateFile(file.path, { copies: Math.max(1, Math.min(99, Number(event.target.value) || 1)) })} disabled={busy} className="w-full rounded-md border border-[#d8ded9] px-2 py-1.5 text-xs tabular-nums"/>
            <span className={`truncate text-xs ${file.status === 'failed' ? 'text-[#b34845]' : file.status === 'submitted' ? 'text-[#286d52]' : 'text-[#70807a]'}`} title={file.message}>{file.status === 'ready' ? '待打印' : file.status === 'printing' ? '提交中' : file.status === 'submitted' ? '已提交' : file.message || '失败'}</span>
            <span className="flex gap-0.5"><button aria-label={`上移 ${file.name}`} onClick={() => move(index, -1)} disabled={busy || index === 0} className="p-1 disabled:opacity-30"><ArrowUp size={14}/></button><button aria-label={`下移 ${file.name}`} onClick={() => move(index, 1)} disabled={busy || index === documents.length - 1} className="p-1 disabled:opacity-30"><ArrowDown size={14}/></button><button aria-label={`移除 ${file.name}`} onClick={() => removeFile(file.path)} disabled={busy} className="p-1 text-[#b34845]"><Trash2 size={14}/></button></span>
          </div></div>) : <div className="flex h-full min-h-64 flex-col items-center justify-center gap-2 text-[#87958f]"><FileText size={30}/><span>拖入 PDF、Office 文件或图片</span><span className="text-xs">或点击下方「添加文件夹」批量导入。</span></div>}</div>
        </>}
      </section>
      <aside className="flex w-56 shrink-0 overflow-y-auto flex-col gap-4 rounded-xl border border-[#deded8] bg-[#fffefa] p-4 shadow-sm">
        <div className="flex items-center gap-2"><Printer size={17} className="text-[#315f59]"/><h2 className="font-medium">打印设置</h2></div>
        <label className="text-sm">PDF / 图片打印机<select value={printer} onChange={event => setPrinter(event.target.value)} disabled={busy} className="mt-2 w-full rounded-lg border border-[#d8ded9] bg-white px-2 py-2 text-sm"><option value="">请选择打印机</option>{printers.map(item => <option key={item.name} value={item.name}>{item.name}{item.is_default ? '（默认）' : ''}</option>)}</select></label>
        <label className="text-sm">{view === 'images' ? '图片缩放' : 'PDF 缩放'}<select value={view === 'images' ? imageScale : scale} onChange={event => (view === 'images' ? setImageScale : setScale)(event.target.value)} disabled={busy} className="mt-2 w-full rounded-lg border border-[#d8ded9] bg-white px-2 py-2 text-sm"><option value="fit">{view === 'images' ? '完整图片（自动横竖）' : '适应纸张'}</option><option value="shrink">过大时缩小</option><option value="noscale">原始尺寸</option></select></label>
        {office && <p className="rounded-lg bg-[#fbf3e7] p-2.5 text-xs leading-5 text-[#805825]">Office 文档使用本机 WPS/Office 和默认打印机：{defaultPrinter}。混合打印按队列提交，实际出纸顺序受办公软件和打印机影响。</p>}
        <p className="text-xs leading-5 text-[#87958f]">{view === 'images' && '完整图片模式每张一页，按可打印区域等比例缩放，保留整张图。'}“已提交”表示任务已交给打印程序。</p>
        <details className="border-t border-[#e6e6e0] pt-3"><summary className="cursor-pointer text-xs">资源管理器第一层右键菜单</summary><p className="mt-2 text-xs leading-5 text-[#70807a]">{shellReadiness}</p><button onClick={() => void changeShell()} disabled={shellBusy || busy} className="mt-2 w-full rounded-lg border px-2 py-2 text-xs disabled:opacity-40">{shellBusy ? '正在更新…' : shellEnabled ? '关闭右键菜单' : '启用并修复右键菜单'}</button><button onClick={() => void refreshShell()} disabled={shellBusy || busy} className="mt-2 w-full rounded-lg border px-2 py-1.5 text-xs disabled:opacity-40">重新检测</button></details>
        {notice && <p role="alert" className="mt-auto rounded-lg bg-[#fff2ee] p-2 text-xs leading-5 text-[#9b4740]">{notice}</p>}
      </aside>
    </div>
    <footer className="flex items-center gap-2 border-t border-[#deded8] bg-[#fffefa] px-5 py-3">
      <button onClick={() => void chooseFiles()} disabled={busy} className="rounded-lg border px-3 py-2 text-sm">添加文件</button>
      <button onClick={() => void chooseFolder()} disabled={busy} className="rounded-lg border px-3 py-2 text-sm"><FolderPlus size={14} className="mr-1 inline"/>添加文件夹</button>
      <button onClick={() => { if (visible.some(file => file.selected) && window.confirm(`移除选中的 ${visible.filter(file => file.selected).length} 个文件？`)) setFiles(current => current.filter(file => !visible.some(item => item.path === file.path && file.selected))) }} disabled={busy || !visible.some(file => file.selected)} className="rounded-lg border px-3 py-2 text-sm disabled:opacity-40"><Trash2 size={14} className="mr-1 inline"/>移除选中</button>
      <span className="ml-auto text-xs text-[#70807a] tabular-nums">全队列选中 {printable} 个文件 · 已知 {totalPages} 页</span>
      <button onClick={() => busy ? (stop.current = true) : void startPrint()} disabled={!busy && !ready} className="ml-2 rounded-lg bg-[#315f59] px-5 py-2 text-sm text-white disabled:opacity-40">{busy ? '停止后续任务' : `开始打印 ${ready} 个文件`}</button>
      {files.some(file => file.status === 'failed' && !file.error) && !busy && <span title="只重试失败项，不重打已提交项"><RotateCcw size={13}/></span>}
    </footer>
  </main>
}
