import { useEffect, useLayoutEffect, useRef, useState } from "react"
import { createRoot } from "react-dom/client"
import { invoke } from "@tauri-apps/api/core"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { save } from "@tauri-apps/plugin-dialog"
import { writeFile } from "@tauri-apps/plugin-fs"
import { ArrowDownToLine, Check, Copy, Eye, EyeOff, ImageIcon, Maximize, Minus, Plus, X } from "lucide-react"
import { asPng, copyDataImage } from "@/lib/image-actions"
import "./image-viewer.css"

const close = () => void getCurrentWindow().close()
const initial = { x: 0, y: 0, zoom: 1 }
const backgrounds = ["透明", "柔光", "深色"]
const preference = "image-viewer.background"
function lastMode() {
  try {
    const saved = Number(localStorage.getItem(preference))
    if (backgrounds[saved]) return saved
  } catch { /* Preferences may be unavailable in a restricted profile. */ }
  return 0
}

function Viewer() {
  const [src, setSrc] = useState("")
  const [notice, tell] = useState("")
  const [size, setSize] = useState({ w: 0, h: 0 })
  const [pos, setPos] = useState(initial)
  const [mode, setMode] = useState(lastMode)
  const [clean, setClean] = useState(false)
  const [dpr, setDpr] = useState(window.devicePixelRatio || 1)
  const drag = useRef<{ x: number; y: number } | null>(null)
  const timeout = useRef(0)
  const fitting = useRef(true)
  const fit = () => !size.w ? 1 : Math.min(1,
    Math.max(1, innerWidth - (clean ? 0 : 32)) * dpr / size.w,
    Math.max(1, innerHeight - (clean ? 0 : 152)) * dpr / size.h)
  const reset = (zoom?: number) => {
    fitting.current = zoom === undefined
    setPos({ ...initial, zoom: zoom ?? fit() })
  }
  const zoomAt = (step: number, x = 0, y = 0) => {
    if (!size.w) return
    fitting.current = false
    setPos(old => {
      const zoom = Math.min(16, Math.max(Math.min(0.05, fit()), old.zoom * step))
      return { zoom, x: x + (old.x - x) * zoom / old.zoom, y: y + (old.y - y) * zoom / old.zoom }
    })
  }
  const changeMode = (index: number) => {
    setMode(index)
    try { localStorage.setItem(preference, String(index)) } catch { /* Keep session choice. */ }
  }
  const notify = (text: string) => {
    clearTimeout(timeout.current)
    tell(text)
    timeout.current = window.setTimeout(() => tell(""), 1800)
  }
  const copy = async () => {
    try { await copyDataImage(src); notify("已复制原图") }
    catch (error) { notify(String(error)) }
  }
  const download = async () => {
    try {
      const path = await save({ defaultPath: "原图-" + Date.now() + ".png", filters: [{ name: "PNG", extensions: ["png"] }] })
      if (!path) return
      await writeFile(path, new Uint8Array(await (await asPng(src)).arrayBuffer()))
      notify("原图已保存")
    } catch (error) { notify(String(error)) }
  }
  useEffect(() => {
    void invoke<string>("image_viewer_take").then(setSrc).catch(e => tell(String(e)))
    return () => clearTimeout(timeout.current)
  }, [])
  useLayoutEffect(() => {
    if (fitting.current) reset()
    const resize = () => { setDpr(window.devicePixelRatio || 1); reset() }
    window.addEventListener("resize", resize)
    return () => window.removeEventListener("resize", resize)
  }, [size, dpr, clean])
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") return close()
      if (!size.w || e.altKey || e.metaKey) return
      const k = e.key.toLowerCase()
      if (e.ctrlKey && k === "c") void copy()
      else if (e.ctrlKey && k === "s") void download()
      else if (k === "+" || k === "=") zoomAt(1.25)
      else if (k === "-") zoomAt(0.8)
      else if (k === "1") reset(1)
      else if (k === "0") reset()
      else if (!e.ctrlKey && !e.repeat && k === "b") changeMode((mode + 1) % backgrounds.length)
      else if (!e.ctrlKey && !e.repeat && k === "h") setClean(v => !v)
      else return
      e.preventDefault()
    }
    window.addEventListener("keydown", key)
    return () => window.removeEventListener("keydown", key)
  })
  const width = size.w * pos.zoom / dpr
  const height = size.h * pos.zoom / dpr
  // Snap the top left corner to a physical pixel, including at 125% and 150% scaling.
  const snap = (n: number) => Math.round(n * dpr) / dpr
  const left = snap((innerWidth - width)/2 + pos.x)
  const top = snap((innerHeight - height)/2 + pos.y)

  return <main data-mode={mode} onContextMenu={e => e.preventDefault()}>
    <div className="stage"
      onDoubleClick={() => pos.zoom === 1 ? reset() : reset(1)}
      onWheel={e => zoomAt(e.deltaY < 0 ? 1.16 : 1/1.16, e.clientX - innerWidth/2, e.clientY - innerHeight/2)}
      onPointerDown={e => {
        if (e.button !== 0 || !size.w) return
        e.currentTarget.setPointerCapture(e.pointerId)
        drag.current = { x: e.clientX - pos.x, y: e.clientY - pos.y }
      }}
      onPointerMove={e => {
        const start = drag.current
        if (!start) return
        fitting.current = false
        setPos(old => ({ ...old, x: e.clientX - start.x, y: e.clientY - start.y }))
      }}
      onLostPointerCapture={() => drag.current = null}>
      {src && <img src={src} alt="原图" draggable={false} className={size.w ? "loaded" : ""}
        style={{ width, height, transform: "translate(" + left + "px," + top + "px)" }}
        onLoad={e => setSize({ w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight })}
        onError={() => tell("图像数据损坏，请重新复制")}/>}
    </div>
    {clean ? <button className="glass restore" title="显示工具栏 (H)" aria-label="显示工具栏" onClick={() => setClean(false)}><Eye/></button> : <>
      <header>
        <div className="glass info"><ImageIcon/><strong>{size.w ? size.w + " × " + size.h + " px" : notice ? "无法读取" : "读取图片…"}</strong></div>
        <div className="glass modes" role="group" aria-label="背景 (B)">
          {backgrounds.map((name, i) => <button key={name} title={name + "背景 · B 切换"} aria-pressed={mode === i}
            onClick={() => changeMode(i)}><span className="swatch"/>{name}</button>)}
        </div>
        <button className="glass close" title="关闭 (Esc)" aria-label="关闭" onClick={close}><X/></button>
      </header>
      {!!size.w && <nav className="glass" aria-label="原图工具">
        <button title="缩小 (-)" aria-label="缩小" onClick={() => zoomAt(0.8)}><Minus/></button>
        <output>{+(pos.zoom * 100).toFixed(1)}%</output>
        <button title="放大 (+)" aria-label="放大" onClick={() => zoomAt(1.25)}><Plus/></button>
        <i/>
        <button title="按实际像素查看 (1)" onClick={() => reset(1)}>1:1<span>原大</span></button>
        <button title="适应屏幕 (0)" aria-label="适应屏幕" onClick={() => reset()}><Maximize/><span>适屏</span></button>
        <i/>
        <button onClick={copy} title="Ctrl+C" aria-label="复制原图">{notice==="已复制原图" ? <Check/> : <Copy/>}<span>复制原图</span></button>
        <button onClick={download} title="Ctrl+S" aria-label="另存为"><ArrowDownToLine/><span>另存为</span></button>
        <i/>
        <button title="隐藏工具栏 (H)" aria-label="隐藏工具栏" onClick={() => setClean(true)}><EyeOff/></button>
      </nav>}
    </>}
    {notice && <aside className="glass" role="status">{notice}</aside>}
  </main>
}
createRoot(document.getElementById("root")!).render(<Viewer/>)
