import { useState, useEffect, useCallback, useMemo, useRef } from "react"
import { invoke } from "@tauri-apps/api/core"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { listen } from "@tauri-apps/api/event"
import { loadClipboard, saveClipboardItem, loadSnippets } from "@/lib/db"

// ─── 样式常量 ──────────────────────────────────────────

const COLORS = {
  bg: 'rgba(12,12,15,0.97)', card: 'rgba(255,255,255,0.04)', hover: 'rgba(255,255,255,0.08)',
  active: 'rgba(100,100,255,0.15)', border: 'rgba(255,255,255,0.06)',
  text: '#e0e0e0', dim: '#777', dimmer: '#555', accent: '#818cf8',
}
const FONT = '-apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif'

// ─── 类型 ──────────────────────────────────────────────

interface ClipItem { id: string; content: string; type: string; timestamp: number; pinned: boolean; fileName?: string; fileSize?: number }
interface SnippetItem { id: string; title: string; content: string; category?: string; createdAt: number }

function formatTime(date: Date): string {
  const m = Math.floor((Date.now() - date.getTime()) / 60000)
  if (m < 1) return "刚刚"; if (m < 60) return `${m}分`; const h = Math.floor(m / 60)
  if (h < 24) return `${h}时`; return date.toLocaleDateString("zh-CN")
}

// ─── 行组件 ─────────────────────────────────────────────

function ItemRow({ kind, text, time, isActive, onMouseEnter, onClick, onDoubleClick }: {
  kind: string; text: string; time: string; isActive: boolean
  onMouseEnter: () => void; onClick: () => void; onDoubleClick: () => void
}) {
  return (
    <div
      onMouseEnter={onMouseEnter}
      onClick={onClick}
      onDoubleClick={onDoubleClick}
      style={{
        padding: '7px 12px', margin: '2px 4px', borderRadius: 8,
        cursor: 'pointer', transition: 'all 0.1s',
        background: isActive ? COLORS.active : 'transparent',
        border: isActive ? `1px solid rgba(100,100,255,0.3)` : '1px solid transparent',
      }}
    >
      <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
        <span style={{ fontSize: 12, flexShrink: 0 }}>{kind}</span>
        <span style={{ fontSize: 12, color: COLORS.text, flex: 1, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', lineHeight: 1.5 }}>{text}</span>
        <span style={{ fontSize: 10, color: COLORS.dimmer, flexShrink: 0, marginLeft: 8 }}>{time}</span>
      </div>
    </div>
  )
}

// ─── 主组件 ─────────────────────────────────────────────

export default function ClipboardPopup() {
  const [clips, setClips] = useState<ClipItem[]>([])
  const [snippets, setSnippets] = useState<SnippetItem[]>([])
  const [query, setQuery] = useState("")
  const [activeIdx, setActiveIdx] = useState(0)
  const searchRef = useRef<HTMLInputElement>(null)

  // 数据加载
  useEffect(() => {
    loadClipboard().then(r => setClips((r || []).slice(0, 20))).catch(() => {})
    loadSnippets().then(r => setSnippets(r || [])).catch(() => {})
  }, [])

  // 监听实时剪贴板变化
  useEffect(() => {
    const u = listen<{ type: string; content: string }>("clipboard-change", e => {
      const id = Date.now().toString() + Math.random().toString(36).slice(2, 7)
      setClips(prev => [{ id, content: e.payload.content, type: e.payload.type, timestamp: Date.now(), pinned: false }, ...prev].slice(0, 20))
    })
    return () => { u.then(f => f()) }
  }, [])

  // 搜索过滤：clipboard + snippets 统一
  const items = useMemo(() => {
    const q = query.toLowerCase()
    const c = (clips || [])
      .filter(i => !q || (i.content || '').toLowerCase().includes(q))
      .slice(0, 20)
      .map(i => ({ kind: 'clip' as const, id: i.id, text: i.content || '', time: i.timestamp, fileName: i.fileName, type: i.type }))
    const s = (snippets || [])
      .filter(i => !q || (i.title || '').toLowerCase().includes(q) || (i.content || '').toLowerCase().includes(q))
      .slice(0, 10)
      .map(i => ({ kind: 'snippet' as const, id: i.id, text: `${i.title || ''}: ${(i.content || '').slice(0, 80)}`, time: i.createdAt, category: i.category }))
    return [...c, ...s].sort((a, b) => (b.time || 0) - (a.time || 0))
  }, [clips, snippets, query])

  // 选择 → 复制 + 关闭
  const handleSelect = useCallback(async (item: { kind: string; text: string; id: string }) => {
    try {
      const text = item.kind === 'snippet'
        ? (snippets.find(s => s.id === item.id)?.content || item.text)
        : item.text
      await invoke("paste_snippet", { content: text })
      getCurrentWindow().hide()
    } catch (e) {
      console.error('[Popup] paste failed:', e)
    }
  }, [snippets])

  // 键盘导航
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.key === 'ArrowDown') { e.preventDefault(); setActiveIdx(i => Math.min(i + 1, items.length - 1)) }
      else if (e.key === 'ArrowUp') { e.preventDefault(); setActiveIdx(i => Math.max(i - 1, 0)) }
      else if (e.key === 'Enter' && items[activeIdx]) { handleSelect(items[activeIdx]) }
      else if (e.key === 'Escape') { getCurrentWindow().hide() }
      else if (e.ctrlKey && e.key === 'f') { e.preventDefault(); searchRef.current?.focus() }
    }
    window.addEventListener('keydown', h)
    return () => window.removeEventListener('keydown', h)
  }, [items, activeIdx, handleSelect])

  // 搜索重置激活项
  useEffect(() => { setActiveIdx(0) }, [query])

  // 自动聚焦搜索框
  useEffect(() => { searchRef.current?.focus() }, [])

  // 失焦自动隐藏
  useEffect(() => {
    const u = getCurrentWindow().onFocusChanged(({ payload: f }) => {
      if (!f) setTimeout(() => getCurrentWindow().hide(), 120)
    })
    return () => { u.then((f: () => void) => f()) }
  }, [])

  return (
    <div style={{
      width: '100%', height: '100%', display: 'flex', flexDirection: 'column',
      background: COLORS.bg, backdropFilter: 'blur(24px)', WebkitBackdropFilter: 'blur(24px)',
      borderRadius: 14, border: `1px solid ${COLORS.border}`,
      fontFamily: FONT, color: COLORS.text, overflow: 'hidden',
      boxShadow: '0 12px 40px rgba(0,0,0,0.5)',
    }}>
      {/* 搜索栏 */}
      <div style={{ padding: '10px 12px 8px', borderBottom: `1px solid ${COLORS.border}` }}>
        <input ref={searchRef} value={query} onChange={e => setQuery(e.target.value)}
          placeholder="搜索剪贴板 + 短语..."
          style={{
            width: '100%', padding: '8px 10px', background: 'rgba(255,255,255,0.05)',
            border: `1px solid ${COLORS.border}`, borderRadius: 8,
            color: COLORS.text, fontSize: 13, outline: 'none', fontFamily: FONT,
          }}
        />
      </div>

      {/* 列表 */}
      <div style={{ flex: 1, overflowY: 'auto', padding: '4px 0' }}>
        {items.length === 0 ? (
          <div style={{ padding: '32px 12px', textAlign: 'center', color: COLORS.dimmer, fontSize: 12 }}>
            {query ? '无匹配结果' : '暂无记录'}
          </div>
        ) : (
          items.map((item, i) => (
            <ItemRow
              key={`${item.kind}-${item.id}`}
              kind={item.kind === 'snippet' ? '📎' : '📋'}
              text={item.text}
              time={formatTime(new Date(item.time))}
              isActive={i === activeIdx}
              onMouseEnter={() => setActiveIdx(i)}
              onClick={() => handleSelect(item)}
              onDoubleClick={() => handleSelect(item)}
            />
          ))
        )}
      </div>

      {/* 底部提示 */}
      <div style={{
        padding: '6px 12px', borderTop: `1px solid ${COLORS.border}`,
        display: 'flex', justifyContent: 'center', gap: 16,
        fontSize: 10, color: COLORS.dimmer,
      }}>
        <span>↑↓ 导航</span>
        <span>Enter 粘贴</span>
        <span>Esc 关闭</span>
        <span>Ctrl+F 搜索</span>
      </div>
    </div>
  )
}
