import { useState, useEffect } from 'react'
import { AnimatePresence, motion, useReducedMotion } from 'framer-motion'
import { invoke } from '@tauri-apps/api/core'
import { RefreshCw, FileText, X } from 'lucide-react'

interface LogEntry {
  id: number
  created_at: string
  level: string
  module: string
  message: string
}

interface AILogsPanelProps {
  open: boolean
  onClose: () => void
}

const levelColors: Record<string, { bg: string; text: string }> = {
  INFO: { bg: '#EFF6FF', text: '#2563EB' },
  WARN: { bg: '#FFFBEB', text: '#D97706' },
  ERROR: { bg: '#FEF2F2', text: '#DC2626' },
}

export function AILogsPanel({ open, onClose }: AILogsPanelProps) {
  const reducedMotion = useReducedMotion()
  const [logs, setLogs] = useState<LogEntry[]>([])
  const [loading, setLoading] = useState(false)
  const [filter, setFilter] = useState('')

  const loadLogs = async () => {
    setLoading(true)
    try {
      const data = await invoke<LogEntry[]>('ai_get_logs', { limit: 200 })
      setLogs(data)
    } catch (e) { console.error('[AI日志] 加载失败:', e) }
    setLoading(false)
  }

  useEffect(() => { if (open) loadLogs() }, [open])

  const filtered = logs.filter(l => {
    if (!filter) return true
    const f = filter.toLowerCase()
    return l.level.toLowerCase().includes(f) || l.module.toLowerCase().includes(f) || l.message.toLowerCase().includes(f)
  })

  return (
    <AnimatePresence>
    {open && <motion.div key="ai-logs" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.16 }} style={{ position: 'fixed', inset: 0, zIndex: 1000, display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
      <div onClick={onClose} style={{ position: 'absolute', inset: 0, background: 'rgba(0,0,0,0.4)', backdropFilter: 'blur(4px)' }} />
      <motion.div initial={{ y: reducedMotion ? 0 : 6, scale: reducedMotion ? 1 : 0.985 }} animate={{ y: 0, scale: 1 }} transition={{ duration: reducedMotion ? 0.12 : 0.22, ease: [0.25, 1, 0.5, 1] }} style={{ position: 'relative', background: 'var(--fin-card, #fffefa)', color: 'var(--fin-ink, #26322f)', borderRadius: 12, boxShadow: '0 20px 60px rgba(31,47,43,0.15)', width: 680, height: 520, display: 'flex', flexDirection: 'column', overflow: 'hidden' }}>
        {/* 头部 */}
        <div style={{ padding: '12px 20px', borderBottom: '1px solid var(--fin-border, #deded8)', display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexShrink: 0 }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <FileText size={16} color="var(--fin-accent, #315f59)" />
            <span style={{ fontWeight: 600, fontSize: 14, color: 'var(--fin-ink, #26322f)' }}>AI 日志</span>
            <span style={{ fontSize: 11, color: '#9CA3AF' }}>({filtered.length})</span>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <input value={filter} onChange={e => setFilter(e.target.value)}
              placeholder="搜索..." style={{ padding: '4px 10px', border: '1px solid #E5E7EB', borderRadius: 6, fontSize: 11, width: 150, outline: 'none' }} />
            <button onClick={loadLogs} disabled={loading}
              style={{ background: 'none', border: 'none', cursor: 'pointer', padding: 4, display: 'flex', alignItems: 'center', color: '#6B7280' }}>
              <RefreshCw size={14} className={loading ? 'animate-spin' : ''} />
            </button>
            <button onClick={onClose} style={{ background: 'none', border: 'none', cursor: 'pointer', fontSize: 18, color: '#9CA3AF' }}>✕</button>
          </div>
        </div>
        {/* 表格 */}
        <div style={{ flex: 1, overflowY: 'auto' }}>
          <table style={{ width: '100%', borderCollapse: 'collapse', fontSize: 11 }}>
            <thead>
              <tr style={{ background: '#F9FAFB', position: 'sticky', top: 0 }}>
                {['时间', '级别', '模块', '内容'].map(h => (
                  <th key={h} style={{ textAlign: 'left', padding: '8px 12px', fontWeight: 600, color: '#6B7280', borderBottom: '1px solid #E5E7EB' }}>{h}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {filtered.length === 0 ? (
                <tr><td colSpan={4} style={{ padding: 24, textAlign: 'center', color: '#9CA3AF' }}>暂无日志</td></tr>
              ) : filtered.map(log => {
                const lc = levelColors[log.level] || levelColors.INFO
                return (
                  <tr key={log.id} style={{ borderBottom: '1px solid #F3F4F6' }}>
                    <td style={{ padding: '6px 12px', color: '#6B7280', whiteSpace: 'nowrap' }}>{log.created_at}</td>
                    <td style={{ padding: '6px 12px' }}>
                      <span style={{ background: lc.bg, color: lc.text, borderRadius: 4, padding: '2px 6px', fontSize: 10, fontWeight: 600 }}>{log.level}</span>
                    </td>
                    <td style={{ padding: '6px 12px', color: 'var(--fin-accent, #315f59)', fontWeight: 500 }}>{log.module}</td>
                    <td style={{ padding: '6px 12px', color: '#374151', maxWidth: 300, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={log.message}>{log.message}</td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
      </motion.div>
    </motion.div>}
    </AnimatePresence>
  )
}
