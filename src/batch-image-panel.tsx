import { useEffect, useRef, useState } from 'react'
import { Image, RotateCcw, Sparkles, Trash2 } from 'lucide-react'
import { detectDocument, enhanceDocument, fullImageCorners, loadPrintImage } from './batch-image'
import type { Corner, EnhanceMode } from './batch-image'

export type ImageQueueFile = { path: string; name: string; selected: boolean; copies: number; processed?: string; error: string | null }

export default function BatchImagePanel({ files, update, remove, busy, notice }: {
  files: ImageQueueFile[]
  update: (path: string, patch: Partial<ImageQueueFile>) => void
  remove: (path: string) => void
  busy: boolean
  notice: (text: string) => void
}) {
  const [active, setActive] = useState<string | null>(null)
  const [asset, setAsset] = useState<{ image: HTMLImageElement; url: string } | null>(null)
  const [error, setError] = useState('')
  const [corners, setCorners] = useState<Corner[]>(fullImageCorners)
  const [adjusted, setAdjusted] = useState(false)
  const [showResult, setShowResult] = useState(true)
  const [mode, setMode] = useState<EnhanceMode>('document')
  const [working, setWorking] = useState(false)
  const stageRef = useRef<HTMLDivElement>(null)
  const [stageHeight, setStageHeight] = useState(300)
  const activePath = files.some(item => item.path === active) ? active : files[0]?.path || null
  const file = files.find(item => item.path === activePath)

  useEffect(() => {
    if (!activePath) return
    let cancelled = false
    queueMicrotask(() => {
      if (cancelled) return
      setAsset(null); setError(''); setCorners(fullImageCorners()); setAdjusted(false); setShowResult(true)
      void loadPrintImage(activePath).then(value => {
        if (cancelled) URL.revokeObjectURL(value.url)
        else setAsset(value)
      }).catch(reason => { if (!cancelled) setError(`无法预览：${reason}`) })
    })
    return () => { cancelled = true }
  }, [activePath])

  useEffect(() => () => { if (asset) URL.revokeObjectURL(asset.url) }, [asset])

  useEffect(() => {
    const stage = stageRef.current
    if (!stage) return
    const observer = new ResizeObserver(() => setStageHeight(stage.clientHeight))
    observer.observe(stage)
    return () => observer.disconnect()
  }, [])

  const changeCorner = (index: number, x: number, y: number) => {
    setCorners(current => current.map((point, i) => i === index ? { x: Math.max(0, Math.min(1, x)), y: Math.max(0, Math.min(1, y)) } : point))
    setAdjusted(true); setShowResult(false)
    if (activePath) update(activePath, { processed: undefined })
  }

  const detect = async () => {
    if (!asset) return
    setWorking(true)
    try {
      const result = await detectDocument(asset.image)
      setCorners(result.corners); setAdjusted(true); setShowResult(false)
      if (activePath) update(activePath, { processed: undefined })
      notice(result.detected ? '已标出纸张四角；如有偏差，可拖动圆点修正。' : '未可靠识别纸张；请拖动四角后再处理。')
    } catch (reason) { notice(String(reason)) }
    finally { setWorking(false) }
  }

  const enhance = async () => {
    if (!asset || !file) return
    setWorking(true)
    try {
      const result = adjusted ? { corners, detected: true } : await detectDocument(asset.image)
      setCorners(result.corners); setAdjusted(true)
      if (!result.detected) notice('未可靠识别纸张，已按完整图片清晰化；可手工调整四角后重试。')
      const processed = await enhanceDocument(asset.image, result.corners, mode)
      update(file.path, { processed }); setShowResult(true)
    } catch (reason) { notice(`清晰化失败：${reason}`) }
    finally { setWorking(false) }
  }

  const enhanceAll = async () => {
    setWorking(true)
    let done = 0, skipped = 0
    for (const item of files) {
      let source: Awaited<ReturnType<typeof loadPrintImage>> | null = null
      try {
        source = await loadPrintImage(item.path)
        const result = await detectDocument(source.image)
        if (!result.detected) { skipped++; continue }
        update(item.path, { processed: await enhanceDocument(source.image, result.corners, mode) })
        done++
      } catch { skipped++ }
      finally { if (source) URL.revokeObjectURL(source.url) }
    }
    notice(`已处理 ${done} 张；${skipped} 张未可靠裁边或处理失败，保留原图。请检查处理效果后再打印。`)
    setWorking(false)
  }

  return <div className="flex min-h-0 flex-1 flex-col">
    <div className="flex items-center justify-between border-b border-[#e6e6e0] px-4 py-3"><div><h2 className="font-medium">多图打印</h2><p className="text-xs text-[#70807a]">智能裁边、透视矫正、文档清晰化；原图保持不变。</p></div><button onClick={() => void enhanceAll()} disabled={!files.length || busy || working} className="rounded-lg border border-[#d8ded9] px-3 py-2 text-sm disabled:opacity-40"><Sparkles size={15} className="mr-1 inline"/>批量一键清晰</button></div>
    <div ref={stageRef} className="flex min-h-0 flex-1 items-center justify-center overflow-auto bg-[#2b302f] p-5">
      {!file ? <div className="text-center text-[#b9c4bf]"><Image size={32} className="mx-auto mb-2"/>添加图片后在这里处理</div> : error ? <p className="text-sm text-[#ffd8d0]">{error}。仍可打印原图。</p> : !asset ? <p className="text-sm text-[#b9c4bf]">正在读取图片…</p> : <div className="relative inline-block max-h-full max-w-full">
        <img src={showResult && file.processed ? file.processed : asset.url} alt={file.name} className="block max-w-full object-contain" style={{ maxHeight: Math.max(100, stageHeight - 40) }}/>
        {(!showResult || !file.processed) && <><svg viewBox="0 0 100 100" preserveAspectRatio="none" className="pointer-events-none absolute inset-0 h-full w-full"><polygon points={corners.map(point => `${point.x * 100},${point.y * 100}`).join(' ')} fill="rgba(49,95,89,.14)" stroke="#7cd7c4" strokeWidth=".55"/></svg>{corners.map((point, index) => <button key={index} aria-label={`调整第 ${index + 1} 个角`} className="absolute h-5 w-5 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white bg-[#315f59] shadow-md focus-visible:outline-2 focus-visible:outline-white" style={{ left: `${point.x * 100}%`, top: `${point.y * 100}%` }} onPointerDown={event => event.currentTarget.setPointerCapture(event.pointerId)} onPointerMove={event => { if (!(event.buttons & 1)) return; const rect = event.currentTarget.parentElement!.getBoundingClientRect(); changeCorner(index, (event.clientX - rect.left) / rect.width, (event.clientY - rect.top) / rect.height) }} onKeyDown={event => { const step = event.shiftKey ? .02 : .003; if (event.key === 'ArrowLeft') changeCorner(index, point.x - step, point.y); else if (event.key === 'ArrowRight') changeCorner(index, point.x + step, point.y); else if (event.key === 'ArrowUp') changeCorner(index, point.x, point.y - step); else if (event.key === 'ArrowDown') changeCorner(index, point.x, point.y + step); else return; event.preventDefault() }}/>)}</>}
      </div>}
    </div>
    <div className="flex flex-wrap items-center gap-2 border-t border-[#e6e6e0] px-4 py-2 text-sm">
      <button onClick={() => setShowResult(false)} disabled={!file?.processed} className="rounded-lg border px-3 py-1.5 disabled:opacity-40">原图</button><button onClick={() => setShowResult(true)} disabled={!file?.processed} className="rounded-lg border px-3 py-1.5 disabled:opacity-40">效果预览</button>
      <select aria-label="清晰化模式" value={mode} onChange={event => setMode(event.target.value as EnhanceMode)} className="rounded-lg border bg-white px-2 py-1.5"><option value="document">黑白文档</option><option value="color">彩色增强</option><option value="grayscale">灰度增强</option></select>
      <button onClick={() => void detect()} disabled={!asset || busy || working} className="rounded-lg border px-3 py-1.5 disabled:opacity-40">智能裁边</button>
      <button onClick={() => void enhance()} disabled={!asset || busy || working} className="rounded-lg bg-[#315f59] px-3 py-1.5 text-white disabled:opacity-40"><Sparkles size={14} className="mr-1 inline"/>{working ? '处理中…' : '一键清晰'}</button>
      {file?.processed && <button onClick={() => { update(file.path, { processed: undefined }); setShowResult(false) }} className="rounded-lg border px-3 py-1.5"><RotateCcw size={14} className="mr-1 inline"/>恢复原图</button>}
    </div>
    <div className="flex gap-2 overflow-x-auto border-t border-[#e6e6e0] px-4 py-3">{files.map(item => <div key={item.path} className={`flex min-w-40 max-w-48 items-center gap-2 rounded-lg border px-2 py-2 ${item.path === activePath ? 'border-[#315f59] bg-[#edf3f2]' : 'border-[#e6e6e0]'}`}><input aria-label={`选择打印 ${item.name}`} type="checkbox" checked={item.selected} onChange={event => update(item.path, { selected: event.target.checked })}/><button onClick={() => setActive(item.path)} className="min-w-0 flex-1 truncate text-left text-xs" title={item.path}>{item.name}<span className="mt-1 block text-[11px] text-[#70807a]">{item.processed ? '已清晰化' : '原图'} · {item.copies} 份</span></button><button aria-label={`移除 ${item.name}`} onClick={() => remove(item.path)} className="text-[#b34845]"><Trash2 size={13}/></button></div>)}</div>
    {file && <div className="flex items-center gap-2 border-t border-[#e6e6e0] px-4 py-2 text-xs text-[#70807a]"><label htmlFor="image-copies">当前图片份数</label><input id="image-copies" type="number" min={1} max={99} value={file.copies} onChange={event => update(file.path, { copies: Math.max(1, Math.min(99, Number(event.target.value) || 1)) })} className="w-16 rounded-md border px-2 py-1"/><span className="ml-auto">默认每张图片单独一页</span></div>}
  </div>
}
