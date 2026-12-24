import { useEffect, useRef, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { availableMonitors, currentMonitor, getCurrentWindow, PhysicalPosition, PhysicalSize } from '@tauri-apps/api/window'
import { open } from '@tauri-apps/plugin-dialog'
import { FolderOpen, FileText, Grip, Plus, X, Trash2 } from 'lucide-react'
import { useDesktopSettings, useQuickAccessItems, type QuickAccessItem } from '@/lib/quick-access'
import { shortcutIcon, fitPanel, type Area } from '@/lib/quick-access-geometry'
import { QuickAccessRecentFiles, RecentFilesToggle, type RecentQuickAccessFile } from './quick-access-recent-files'
import './quick-access-desktop.css'

const POSITION_KEY = 'app-quick-access-desktop-position'

export default function QuickAccessDesktop() {
  const [items, setItems] = useQuickAccessItems()
  const [settings] = useDesktopSettings()
  const [collapsed, setCollapsed] = useState(true)
  const [hovered, setHovered] = useState(false)
  const [error, setError] = useState('')
  const [recentFolder, setRecentFolder] = useState<string | null>(null)
  const control = useRef({ reveal: () => {}, enter: () => {}, leave: () => {}, collapse: () => {} })
  const pointer = useRef({ x: 0, y: 0, dragged: false })
  const latest = useRef(settings)
  latest.current = settings
  const busyDialog = useRef(false)

  useEffect(() => {
    document.documentElement.classList.add('quick-access-desktop')
    const win = getCurrentWindow()
    let disposed = false
    let timer: ReturnType<typeof setTimeout>
    let moveTimer: ReturnType<typeof setTimeout>
    let panel: Area | null = null
    let area: Area | null = null
    let scale = 1
    let isCollapsed = true
    let inside = false
    let moving = false
    let ignoreMovesUntil = 0
    let queue = Promise.resolve()
    const unlisteners: (() => void)[] = []
    const report = (failure: unknown) => { if (!disposed) setError(String(failure)) }
    const apply = (target: Area) => {
      queue = queue.then(async () => {
        if (disposed) return
        ignoreMovesUntil = Date.now() + 700
        await win.setSize(new PhysicalSize(target.width, target.height))
        await win.setPosition(new PhysicalPosition(target.x, target.y))
      }).catch(report)
      return queue
    }
    const reveal = () => {
      clearTimeout(timer)
      if (panel && isCollapsed) { isCollapsed = false; setCollapsed(false); void apply(panel) }
    }
    const collapse = () => {
      if (!panel || !area) return
      isCollapsed = true
      setCollapsed(true)
      setRecentFolder(null)
      void apply(shortcutIcon(panel, area, scale))
    }
    const leave = () => {
      clearTimeout(timer)
      timer = setTimeout(() => {
        if (disposed || inside || moving || busyDialog.current || !latest.current.autoHide || !panel || !area) return
        if (!isCollapsed) collapse()
      }, 800)
    }
    control.current = { reveal, collapse, enter: () => { inside = true; setHovered(true); clearTimeout(timer) }, leave: () => { inside = false; setHovered(false); leave() } }
    const init = async () => {
      const monitors = await availableMonitors()
      let saved: { x?: number; y?: number } = {}
      try { saved = JSON.parse(localStorage.getItem(POSITION_KEY) || '{}') } catch { /* Use visible default position. */ }
      const monitor = monitors.find(m => Number.isFinite(saved.x) && Number.isFinite(saved.y) && saved.x! >= m.workArea.position.x && saved.x! < m.workArea.position.x + m.workArea.size.width && saved.y! >= m.workArea.position.y && saved.y! < m.workArea.position.y + m.workArea.size.height) || await currentMonitor() || monitors[0]
      if (!monitor) throw new Error('无法读取显示器范围，请重新开启桌面快捷文件夹')
      scale = monitor.scaleFactor
      area = { x: monitor.workArea.position.x, y: monitor.workArea.position.y, width: monitor.workArea.size.width, height: monitor.workArea.size.height }
      panel = fitPanel(Number.isFinite(saved.x) ? saved.x! : area.x + area.width - 300 * scale, Number.isFinite(saved.y) ? saved.y! : area.y + 60 * scale, area, scale)
      await apply(shortcutIcon(panel, area, scale))
      if (disposed) return
      const moved = await win.onMoved(() => {
        if (Date.now() < ignoreMovesUntil) return
        moving = true
        clearTimeout(moveTimer)
        clearTimeout(timer)
        moveTimer = setTimeout(() => { void (async () => {
          const monitor = await currentMonitor()
          const pos = await win.outerPosition()
          if (disposed || !monitor) return
          scale = monitor.scaleFactor
          area = { x: monitor.workArea.position.x, y: monitor.workArea.position.y, width: monitor.workArea.size.width, height: monitor.workArea.size.height }
          panel = fitPanel(pos.x, pos.y, area, scale)
          localStorage.setItem(POSITION_KEY, JSON.stringify({ x: panel.x, y: panel.y }))
          await apply(isCollapsed ? shortcutIcon(panel, area, scale) : panel)
          moving = false
          if (!inside) leave()
        })().catch(report) }, 350)
      })
      if (disposed) { moved(); return }
      unlisteners.push(moved)
      const revealListener = await listen('quick-access-reveal', () => {
        void (async () => {
          const monitors = await availableMonitors()
          if (!panel || disposed) return
          const monitor = monitors.find(m => panel!.x >= m.workArea.position.x && panel!.x < m.workArea.position.x + m.workArea.size.width && panel!.y >= m.workArea.position.y && panel!.y < m.workArea.position.y + m.workArea.size.height) || monitors[0]
          if (!monitor) return
          scale = monitor.scaleFactor
          area = { x: monitor.workArea.position.x, y: monitor.workArea.position.y, width: monitor.workArea.size.width, height: monitor.workArea.size.height }
          panel = fitPanel(panel.x, panel.y, area, scale)
          isCollapsed = false
          setCollapsed(false)
          await apply(panel)
          leave()
        })().catch(report)
      })
      if (disposed) { revealListener(); return }
      unlisteners.push(revealListener)
      await win.show()
      leave()
    }
    void init().catch(async failure => { report(failure); await win.show().catch(() => {}) })
    return () => { disposed = true; clearTimeout(timer); clearTimeout(moveTimer); unlisteners.forEach(stop => stop()); document.documentElement.classList.remove('quick-access-desktop') }
  }, [])

  useEffect(() => { control.current.leave() }, [settings.autoHide])

  const openItem = async (item: QuickAccessItem, file?: RecentQuickAccessFile) => {
    const target = file ?? item
    setError('')
    try {
      await invoke('open_quick_access_path', { path: target.path, kind: file ? 'file' : item.kind })
      setItems(current => current.map(entry => entry.id === item.id ? { ...entry, lastOpenedAt: Date.now() } : entry))
    } catch (failure) { setError(`无法打开“${target.name}”：${String(failure)}`) }
  }
  const addEntry = async (kind: 'file' | 'folder') => {
    busyDialog.current = true
    try {
      const selected = await open({ directory: kind === 'folder', multiple: kind === 'file', title: kind === 'folder' ? '添加快捷文件夹' : '添加快捷文件' })
      const paths = Array.isArray(selected) ? selected : selected ? [selected] : []
      setItems(current => [...current, ...paths.filter(path => !current.some(item => item.path.toLowerCase() === path.toLowerCase())).map(path => ({ id: crypto.randomUUID(), path, name: path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || path, kind, addedAt: Date.now(), lastOpenedAt: 0 }))])
    } catch (failure) { setError(String(failure)) }
    finally { busyDialog.current = false; control.current.leave() }
  }
  return <section className={`quick-desktop-panel ${collapsed ? 'is-collapsed' : ''}`} style={{ opacity: hovered ? 1 : settings.opacity / 100 }} onMouseEnter={() => control.current.enter()} onMouseLeave={() => control.current.leave()}>
    {collapsed ? <button className="quick-desktop-tab" title="点击打开快捷窗口，拖动图标调整位置" aria-label="打开快捷文件夹窗口"
      onPointerDown={event => { pointer.current = { x: event.clientX, y: event.clientY, dragged: false } }}
      onPointerMove={event => { if (event.buttons === 1 && !pointer.current.dragged && Math.hypot(event.clientX - pointer.current.x, event.clientY - pointer.current.y) > 5) { pointer.current.dragged = true; void getCurrentWindow().startDragging().catch(failure => setError(String(failure))) } }}
      onClick={() => { if (!pointer.current.dragged) control.current.reveal() }}><FolderOpen size={23} /></button> : <>
      <header>
        <button className="quick-desktop-drag" title="拖动到任意位置；靠边后可自动收起" aria-label="拖动快捷文件夹" onPointerDown={event => { if (event.button === 0) void getCurrentWindow().startDragging().catch(failure => setError(String(failure))) }}><Grip size={15} /><span>快捷文件夹</span><small>{items.length}</small></button>
        <button title="收起为快捷图标" aria-label="收起为快捷图标" onClick={() => control.current.collapse()}><X size={16} /></button>
      </header>
      <div className="quick-desktop-list" data-quick-access-list>
        {items.length === 0 && <p className="quick-desktop-empty">把常用文件夹放在这里<br />需要时移入展开，点击打开</p>}
        {[...items].sort((a, b) => b.lastOpenedAt - a.lastOpenedAt || b.addedAt - a.addedAt).map(item => {
          const expanded = item.kind === 'folder' && recentFolder === item.id
          const panelId = `desktop-recent-files-${item.id}`
          return <div key={item.id}>
            <div className="quick-desktop-row">
              <button title={item.path} onClick={() => void openItem(item)}>{item.kind === 'folder' ? <FolderOpen size={19} /> : <FileText size={19} />}<span>{item.name}<small>{item.path}</small></span></button>
              {item.kind === 'folder' && <RecentFilesToggle name={item.name} panelId={panelId} expanded={expanded}
                onToggle={() => setRecentFolder(expanded ? null : item.id)} />}
              <button className="quick-desktop-remove" aria-label={`移除${item.name}快捷入口`} title="仅移除快捷入口" onClick={() => setItems(current => current.filter(entry => entry.id !== item.id))}><Trash2 size={14} /></button>
            </div>
            {expanded && <QuickAccessRecentFiles key={item.path} panelId={panelId} path={item.path}
              onOpen={file => void openItem(item, file)} />}
          </div>
        })}
      </div>
      {error && <p role="alert" className="quick-desktop-error">{error}</p>}
      <footer><button onClick={() => void addEntry('folder')}><Plus size={15} />添加文件夹</button><button onClick={() => void addEntry('file')}><FileText size={15} />添加文件</button></footer>
    </>}
  </section>
}
