import { invoke } from '@tauri-apps/api/core'
import { save as saveDialog } from '@tauri-apps/plugin-dialog'
import { writeFile } from '@tauri-apps/plugin-fs'
import { useCallback, useEffect, useRef, useState } from 'react'

type Point = { x: number; y: number }
type Box = { x: number; y: number; w: number; h: number }
type Tool = 'pen' | 'rect' | 'arrow' | 'text'
type Mark =
  | { tool: 'pen'; points: Point[] }
  | { tool: 'rect' | 'arrow'; start: Point; end: Point }
  | { tool: 'text'; at: Point; value: string }

const RED = '#ed4e4e'
const boxFrom = (a: Point, b: Point): Box => ({ x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.abs(a.x - b.x), h: Math.abs(a.y - b.y) })
const inBox = (p: Point, b: Box) => p.x >= b.x && p.x <= b.x + b.w && p.y >= b.y && p.y <= b.y + b.h
const point = (event: React.PointerEvent): Point => ({ x: event.clientX, y: event.clientY })

function drawMark(ctx: CanvasRenderingContext2D, mark: Mark) {
  ctx.strokeStyle = RED
  ctx.fillStyle = RED
  ctx.lineWidth = 3
  ctx.lineCap = 'round'
  ctx.lineJoin = 'round'
  if (mark.tool === 'pen') {
    if (!mark.points.length) return
    ctx.beginPath()
    ctx.moveTo(mark.points[0].x, mark.points[0].y)
    mark.points.slice(1).forEach(p => ctx.lineTo(p.x, p.y))
    ctx.stroke()
  } else if (mark.tool === 'rect') {
    const b = boxFrom(mark.start, mark.end)
    ctx.strokeRect(b.x, b.y, b.w, b.h)
  } else if (mark.tool === 'arrow') {
    const { start: a, end: b } = mark
    const angle = Math.atan2(b.y - a.y, b.x - a.x)
    ctx.beginPath()
    ctx.moveTo(a.x, a.y)
    ctx.lineTo(b.x, b.y)
    ctx.moveTo(b.x, b.y)
    ctx.lineTo(b.x - 15 * Math.cos(angle - Math.PI / 6), b.y - 15 * Math.sin(angle - Math.PI / 6))
    ctx.moveTo(b.x, b.y)
    ctx.lineTo(b.x - 15 * Math.cos(angle + Math.PI / 6), b.y - 15 * Math.sin(angle + Math.PI / 6))
    ctx.stroke()
  } else {
    ctx.font = 'bold 22px "Microsoft YaHei", sans-serif'
    ctx.fillText(mark.value, mark.at.x, mark.at.y)
  }
}

export default function ScreenshotApp() {
  const [src, setSrc] = useState('')
  const [error, setError] = useState('')
  const [selection, setSelection] = useState<Box | null>(null)
  const [tool, setTool] = useState<Tool | null>(null)
  const [marks, setMarks] = useState<Mark[]>([])
  const [draft, setDraft] = useState<Mark | null>(null)
  const [textAt, setTextAt] = useState<Point | null>(null)
  const [textValue, setTextValue] = useState('')
  const [busy, setBusy] = useState(false)
  const imageRef = useRef<HTMLImageElement>(null)
  const startRef = useRef<Point | null>(null)
  const dragRef = useRef<'select' | 'mark' | null>(null)
  const draftRef = useRef<Mark | null>(null)

  useEffect(() => {
    invoke<string>('screenshot_get_capture').then(setSrc).catch(e => {
      setError(String(e))
      void invoke('screenshot_ready')
    })
  }, [])
  const cancel = useCallback(() => { void invoke('screenshot_cancel') }, [])
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') { event.preventDefault(); cancel() }
      if (event.key === 'z' && event.ctrlKey) { event.preventDefault(); setMarks(m => m.slice(0, -1)) }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [cancel])

  const onDown = (event: React.PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || busy || textAt) return
    const p = point(event)
    event.currentTarget.setPointerCapture(event.pointerId)
    startRef.current = p
    if (selection && tool && inBox(p, selection)) {
      if (tool === 'text') { setTextAt(p); setTextValue(''); dragRef.current = null; return }
      const next: Mark = tool === 'pen' ? { tool, points: [p] } : { tool, start: p, end: p }
      draftRef.current = next
      setDraft(next)
      dragRef.current = 'mark'
    } else {
      setSelection({ x: p.x, y: p.y, w: 0, h: 0 })
      setMarks([])
      setTool(null)
      dragRef.current = 'select'
    }
  }
  const onMove = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!dragRef.current || !startRef.current) return
    const p = point(event)
    if (dragRef.current === 'select') setSelection(boxFrom(startRef.current, p))
    else if (draftRef.current) {
      const current = draftRef.current
      const next: Mark = current.tool === 'pen' ? { ...current, points: [...current.points, p] } :
        current.tool === 'text' ? current : { ...current, end: p }
      draftRef.current = next
      setDraft(next)
    }
  }
  const onUp = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!dragRef.current) return
    if (dragRef.current === 'select' && startRef.current) {
      const b = boxFrom(startRef.current, point(event))
      if (b.w < 5 || b.h < 5) setSelection(null)
    } else if (draftRef.current) {
      const completed = draftRef.current
      setMarks(m => [...m, completed])
    }
    dragRef.current = null
    draftRef.current = null
    setDraft(null)
    startRef.current = null
  }
  const commitText = () => {
    if (textAt && textValue.trim()) setMarks(m => [...m, { tool: 'text', at: textAt, value: textValue.trim() }])
    setTextAt(null)
  }
  const renderSelection = () => {
    if (!selection || !imageRef.current) return null
    const image = imageRef.current
    const scaleX = image.naturalWidth / window.innerWidth
    const scaleY = image.naturalHeight / window.innerHeight
    const canvas = document.createElement('canvas')
    canvas.width = Math.max(1, Math.round(selection.w * scaleX))
    canvas.height = Math.max(1, Math.round(selection.h * scaleY))
    const ctx = canvas.getContext('2d')!
    ctx.drawImage(image, selection.x * scaleX, selection.y * scaleY,
      selection.w * scaleX, selection.h * scaleY, 0, 0, canvas.width, canvas.height)
    ctx.save()
    ctx.scale(scaleX, scaleY)
    ctx.translate(-selection.x, -selection.y)
    marks.forEach(mark => drawMark(ctx, mark))
    ctx.restore()
    return canvas
  }
  const copy = async () => {
    if (busy) return
    const canvas = renderSelection()
    if (!canvas) return
    setBusy(true)
    try {
      await invoke('screenshot_copy', { pngBase64: canvas.toDataURL('image/png').split(',')[1] })
    } catch (e) { setError(String(e)); setBusy(false) }
  }
  const saveImage = async () => {
    if (busy) return
    const canvas = renderSelection()
    if (!canvas) return
    setBusy(true)
    try {
      const stamp = new Date().toISOString().replace(/[-:]/g, '').replace('T', '-').slice(0, 15)
      const path = await saveDialog({ defaultPath: `截图-${stamp}.png`, filters: [{ name: 'PNG 图片', extensions: ['png'] }] })
      if (!path) { setBusy(false); return }
      const blob = await new Promise<Blob>((resolve, reject) => canvas.toBlob(value => value ? resolve(value) : reject(new Error('无法生成截图文件')), 'image/png'))
      await writeFile(path, new Uint8Array(await blob.arrayBuffer()))
      await invoke('screenshot_cancel')
    } catch (e) { setError(String(e)); setBusy(false) }
  }

  const toolbarTop = selection ? Math.max(12, Math.min(window.innerHeight - 52, selection.y + selection.h + 10)) : 0
  const toolbarLeft = selection ? Math.max(12, Math.min(window.innerWidth - 380, selection.x + selection.w - 380)) : 0
  const allMarks = draft ? [...marks, draft] : marks
  return <div className="shot" onPointerDown={onDown} onPointerMove={onMove} onPointerUp={onUp}>
    {src && <img ref={imageRef} src={src} className="shot-image" draggable={false} alt="当前屏幕" onLoad={() => {
      // The native window stays hidden until WebView has composited the image.
      // Showing it synchronously in onLoad can expose a blank black frame.
      window.setTimeout(() => {
        void invoke('screenshot_ready').catch(e => setError(String(e)))
      }, 80)
    }} />}
    <div className="shade" />
    {selection && <>
      <div className="cutout" style={{ left: selection.x, top: selection.y, width: selection.w, height: selection.h, backgroundImage: `url(${src})`, backgroundPosition: `-${selection.x}px -${selection.y}px` }} />
      <svg className="marks" width="100%" height="100%"><g>{allMarks.map((mark, i) => {
        if (mark.tool === 'pen') return <polyline key={i} points={mark.points.map(p => `${p.x},${p.y}`).join(' ')} fill="none" stroke={RED} strokeWidth="3" strokeLinecap="round" strokeLinejoin="round" />
        if (mark.tool === 'rect') { const b = boxFrom(mark.start, mark.end); return <rect key={i} x={b.x} y={b.y} width={b.w} height={b.h} fill="none" stroke={RED} strokeWidth="3" /> }
        if (mark.tool === 'arrow') { const a = Math.atan2(mark.end.y - mark.start.y, mark.end.x - mark.start.x); const x = mark.end.x, y = mark.end.y; return <g key={i} fill="none" stroke={RED} strokeWidth="3" strokeLinecap="round"><path d={`M ${mark.start.x} ${mark.start.y} L ${x} ${y} M ${x - 15 * Math.cos(a - Math.PI / 6)} ${y - 15 * Math.sin(a - Math.PI / 6)} L ${x} ${y} L ${x - 15 * Math.cos(a + Math.PI / 6)} ${y - 15 * Math.sin(a + Math.PI / 6)}`} /></g> }
        return <text key={i} x={mark.at.x} y={mark.at.y} fill={RED} fontSize="22" fontWeight="bold">{mark.value}</text>
      })}</g></svg>
      {selection.w >= 5 && selection.h >= 5 && <div className="toolbar" style={{ left: toolbarLeft, top: toolbarTop }} onPointerDown={e => e.stopPropagation()}>
        <button title="画笔" aria-label="画笔" className={tool === 'pen' ? 'active' : ''} onClick={() => setTool('pen')}>✎</button>
        <button title="矩形" aria-label="矩形" className={tool === 'rect' ? 'active' : ''} onClick={() => setTool('rect')}>□</button>
        <button title="箭头" aria-label="箭头" className={tool === 'arrow' ? 'active' : ''} onClick={() => setTool('arrow')}>↗</button>
        <button title="文字" aria-label="文字" className={tool === 'text' ? 'active' : ''} onClick={() => setTool('text')}>T</button>
        <button title="撤销" aria-label="撤销" onClick={() => setMarks(m => m.slice(0, -1))}>↶</button>
        <span className="divider" />
        <button title="取消" aria-label="取消" onClick={cancel}>×</button>
        <button title="保存截图" aria-label="保存截图" disabled={busy} onClick={() => void saveImage()}>↓</button>
        <button title="复制截图" aria-label="复制截图" className="done" disabled={busy} onClick={() => void copy()}>✓</button>
      </div>}
    </>}
    {textAt && <input autoFocus className="text-entry" style={{ left: textAt.x, top: textAt.y - 25 }} value={textValue} onChange={e => setTextValue(e.target.value)} onKeyDown={e => { if (e.key === 'Enter') commitText(); if (e.key === 'Escape') setTextAt(null); e.stopPropagation() }} onBlur={commitText} />}
    {!selection && <div className="hint">拖动鼠标框选截图区域 · Esc 退出</div>}
    {error && <div className="error" onPointerDown={e => e.stopPropagation()}>{error}<button onClick={cancel}>关闭</button></div>}
    <style>{`
      *{box-sizing:border-box} html,body,#root{width:100%;height:100%;overflow:hidden;background:#202529} .shot{position:fixed;inset:0;overflow:hidden;cursor:crosshair;font-family:"Microsoft YaHei",sans-serif;user-select:none}
      .shot-image{position:absolute;inset:0;width:100%;height:100%;pointer-events:none} .shade{position:absolute;inset:0;background:rgba(0,0,0,.38);pointer-events:none}
      .cutout{position:absolute;outline:2px solid #54b9f3;background-size:100vw 100vh;pointer-events:none} .marks{position:absolute;inset:0;pointer-events:none}
      .toolbar{position:absolute;display:flex;align-items:center;gap:3px;padding:5px;background:#222629;color:#fff;border:1px solid #484e52;border-radius:8px;box-shadow:0 8px 24px #0007;cursor:default}
      .toolbar button{width:37px;height:35px;border:0;border-radius:5px;color:#f5f5f5;background:transparent;font-size:21px;cursor:pointer} .toolbar button:hover,.toolbar button.active{background:#454d52}.toolbar .done{background:#2b91d0;font-size:24px;font-weight:700}.toolbar .done:hover{background:#137cbf}.toolbar .divider{height:22px;width:1px;background:#596166;margin:0 3px}
      .hint{position:absolute;top:24px;left:50%;transform:translateX(-50%);padding:8px 15px;background:#2229;color:#fff;border-radius:5px;font-size:13px;pointer-events:none}
      .text-entry{position:absolute;min-width:160px;padding:6px;background:#fff;border:2px solid ${RED};font:18px "Microsoft YaHei",sans-serif;outline:none}.error{position:absolute;top:12px;left:50%;transform:translateX(-50%);background:#fff;color:#a12;padding:10px 14px;border-radius:6px}.error button{margin-left:16px}
    `}</style>
  </div>
}
