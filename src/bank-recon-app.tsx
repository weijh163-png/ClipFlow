import React, { useState, useEffect, useCallback, useRef } from 'react'
import { listen } from '@tauri-apps/api/event'
import { CloudReconPanel } from '@/components/cloud-recon-panel'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { save, message, ask } from '@tauri-apps/plugin-dialog'
import { writeTextFile } from '@tauri-apps/plugin-fs'
import { Allotment } from 'allotment'
import 'allotment/dist/style.css'
import { AISettingsPanel } from '@/components/ai-settings-panel'
import { AILogsPanel } from '@/components/ai-logs-panel'
import { AiFormatAssistant } from '@/components/ai-format-assistant'
import { FINANCE_COLORS } from './finance-theme'

const LS = {
  get(k: string, def: any) { try { const v = localStorage.getItem('brs_'+k); return v ? JSON.parse(v) : def } catch { return def } },
  set(k: string, v: any) { try { localStorage.setItem('brs_'+k, JSON.stringify(v)) } catch {} },
}

const ResizeHandle = ({ onResize }: { onResize: (dx: number) => void }) => {
  const onMD = (e: React.MouseEvent) => {
    e.preventDefault(); e.stopPropagation()
    let lastX = e.clientX
    const onM = (ev: MouseEvent) => { onResize(ev.clientX - lastX); lastX = ev.clientX }
    const onU = () => { document.removeEventListener('mousemove', onM); document.removeEventListener('mouseup', onU); document.body.style.cursor = '' }
    document.body.style.cursor = 'col-resize'
    document.addEventListener('mousemove', onM); document.addEventListener('mouseup', onU)
  }
  return <span onMouseDown={onMD} style={{ width: 3, minWidth: 3, cursor: 'col-resize', flexShrink: 0, userSelect: 'none', background: 'transparent' }}
    onMouseEnter={e => (e.target as HTMLElement).style.background = '#d1d5db'}
    onMouseLeave={e => (e.target as HTMLElement).style.background = 'transparent'}
  />
}

const fmt = (n: number) => n.toLocaleString('zh-CN', { minimumFractionDigits: 2 })

const cnTokens = (s: string): string[] => { const m = s.match(/[一-鿿]{2,}/g); return m || [] }
const smartRemark = (it: any): string => {
  if (it.normalized_summary) return it.normalized_summary
  const r = it.extracted_remark || it.summary || ''
  const cp = it.counterparty || ''
  if (!cp || r === cp) return r
  if (r.includes(cp)) return r
  return cp + ' ' + r
}

function DropZone({ file, label, onFile, disabled = false }: { file: string; label: string; onFile: (v: string) => void; disabled?: boolean }) {
  const [busy, setBusy] = useState(false)
  const handleClick = async () => {
    if (busy || disabled) return
    setBusy(true)
    try {
      const p = await open({ multiple: false, filters: [{ name: 'Excel/表格文本', extensions: ['xlsx', 'xls', 'xlsm', 'xlsb', 'csv', 'tsv', 'txt'] }] })
      if (p) onFile(Array.isArray(p) ? p[0] ?? '' : p as string)
    } catch (e) {
      console.error('[灵犀对账] 文件选择失败:', e)
    } finally {
      setBusy(false)
    }
  }
  return (
    <div style={{ flex: 1 }}>
      <div style={{ fontSize: 11, fontWeight: 600, marginBottom: 3, color: '#4B5563' }}>{label}</div>
      <div onClick={handleClick}
        style={{ border: file ? '1px solid #059669' : '1px dashed #D1D5DB', borderRadius: 6, padding: '6px 10px', cursor: busy ? 'wait' : 'pointer', background: file ? '#ECFDF5' : '#FFFFFF', fontSize: 12, color: file ? '#065F46' : busy ? '#C7C9CC' : '#9CA3AF', transition: 'opacity .14s, background-color .14s, border-color .14s', opacity: busy ? 0.6 : 1 }}>
        {file ? file.split(/[/\\]/).pop() : busy ? '选择文件中...' : `点击选择 ${label}`}
      </div>
    </div>
  )
}

// ── 极简金融工作台设计系统 ──
const T = FINANCE_COLORS
const S = {
  stmt: { borderRadius: 12, overflow: 'hidden', fontSize: 10, background: T.card, boxShadow: T.shadow } as const,
  stmtHdr: { background: T.card, padding: '10px 16px', fontWeight: 600, fontSize: 11, borderBottom: `1px solid ${T.border}`, color: T.t1 } as const,
  stmtRow: { padding: '10px 16px', display: 'flex', alignItems: 'center', gap: 8 } as const,
  stmtSec: { padding: '8px 16px 4px', fontSize: 10, fontWeight: 600 } as const,
  btn: { width: '100%', padding: '8px 0', border: 'none', borderRadius: 8, fontSize: 12, fontWeight: 600, cursor: 'pointer', transition: 'background-color .14s, color .14s, transform .12s' } as const,
}
const mono = { fontFamily: '"JetBrains Mono", "Fira Code", "SF Mono", monospace', fontVariantNumeric: 'tabular-nums' } as const

type EBState = { hasError: boolean; err: string }
class ErrorBoundary extends React.Component<{ children: React.ReactNode; fallback?: React.ReactNode }, EBState> {
  constructor(props: any) { super(props); this.state = { hasError: false, err: '' } }
  static getDerivedStateFromError(e: any): EBState { return { hasError: true, err: String(e) } }
  componentDidCatch(error: Error, info: React.ErrorInfo) { console.error('[灵犀对账] 组件崩溃:', error.message, info.componentStack?.slice(0, 200)) }
  render() {
    if (this.state.hasError) {
      return this.props.fallback || <div style={{ padding: 40, textAlign: 'center', fontFamily: 'sans-serif' }}>
        <div style={{ fontSize: 14, fontWeight: 600, color: '#DC2626', marginBottom: 8 }}>界面渲染异常</div>
        <div style={{ fontSize: 11, color: '#9CA3AF', marginBottom: 12 }}>{this.state.err}</div>
        <button onClick={() => this.setState({ hasError: false, err: '' })} style={{ padding: '4px 16px', border: '1px solid #D1D5DB', borderRadius: 6, background: '#fff', cursor: 'pointer', fontSize: 12 }}>重试</button>
      </div>
    }
    return this.props.children
  }
}

export default function App() {
  const [fileA, setFileA] = useState(''); const [fileB, setFileB] = useState('')
  const [bankPreview, setBankPreview] = useState<any>(null)
  const [bankPreviewError, setBankPreviewError] = useState('')
  const [bankPreviewBusy, setBankPreviewBusy] = useState(false)
  const [formatHelp, setFormatHelp] = useState<{ file: string; side: 'bank' | 'bank_book' } | null>(null)
  const bankPreviewRequest = useRef(0)
  const [loading, setLoading] = useState(false); const [result, setResult] = useState<any>(null)
  const [error, setError] = useState('')
  const [selectedGroup, setSelectedGroup] = useState<any>(null)
  const [selectedAlert, setSelectedAlert] = useState<any>(null)
  const [fixedItems, setFixedItems] = useState<Set<string>>(new Set())
  const [bookChecked, setBookChecked] = useState<Set<number>>(new Set())
  const [bankChecked, setBankChecked] = useState<Set<number>>(new Set())
  const [smartPairs, setSmartPairs] = useState<Set<string>>(new Set())
  const [snapshots, setSnapshots] = useState<any[]>([])
  const [showSnaps, setShowSnaps] = useState(false)
  const [carryOver, setCarryOver] = useState<any>(null)
  const [dataPeriod, setDataPeriod] = useState('')
  const [isSidebarVisible, setSidebarVisible] = useState(true)
  const [aiSettingsOpen, setAiSettingsOpen] = useState(false)
  const [aiLogsOpen, setAiLogsOpen] = useState(false)
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set())
  const [activeSplit, setActiveSplit] = useState<number | null>(null)
  const [autoCloud, setAutoCloud] = useState<boolean>(LS.get('autoCloud', false))
  const [cloud, setCloud] = useState<any>(null)
  const [cloudBusy, setCloudBusy] = useState(false)
  const [cloudProgress, setCloudProgress] = useState('')
  const [cloudError, setCloudError] = useState('')
  const [cloudRules, setCloudRules] = useState<any[]>([])
  // V5.0 §08：当前 AI 服务商与收费确认。DeepSeek 只作为手动选项，绝不自动选中。
  const [aiProvider, setAiProvider] = useState('openrouter')
  const [chargeConfirm, setChargeConfirm] = useState(false)
  const [pendingResume, setPendingResume] = useState('')
  // V5.1 §5.5：重启后发现的未完成任务，只提示、不自动续跑
  const [unfinished, setUnfinished] = useState<any[]>([])
  const [learningScope, setLearningScope] = useState(LS.get('learningScope', ''))
  const cloudRequest = useRef('')
  const busyRef = useRef(false)
  const chooseBank = async (file: string) => {
    if (loading || busyRef.current) return
    const request = ++bankPreviewRequest.current
    setFileB(file); setResult(null); setCloud(null); setBankPreview(null); setBankPreviewError(''); setBankPreviewBusy(true); setError('')
    try { const preview = await invoke('inspect_bank_file', { file }); if (request === bankPreviewRequest.current) setBankPreview(preview) }
    catch (e) { if (request === bankPreviewRequest.current) setBankPreviewError(String(e)) }
    finally { if (request === bankPreviewRequest.current) setBankPreviewBusy(false) }
  }
  const reconOptions = { key_col: null, amount_col: null, date_col: null, tolerance: 0.5, date_tolerance: 30 }
  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | undefined
    listen<any>('cloud-recon-progress', e => { if (e.payload.request_id === cloudRequest.current) setCloudProgress(e.payload.message) })
      .then(fn => { if (disposed) fn(); else unlisten = fn }).catch(() => {})
    invoke<any[]>('cloud_recon_rules').then(setCloudRules).catch(() => {})
    invoke<any>('ai_load_config').then(c => setAiProvider(c.provider || 'openrouter')).catch(() => {})
    // V5.1 §5.5：重启后只询问"是否继续"，绝不自动发起网络调用。
    invoke<any>('cloud_recon_unfinished').then(r => {
      if (!disposed && Array.isArray(r?.unfinished) && r.unfinished.length > 0) setUnfinished(r.unfinished)
    }).catch(() => {})
    return () => { disposed = true; unlisten?.() }
  }, [])
  const acceptCloudEnvelope = (envelope: any) => {
    setResult(envelope.result); setCloud(envelope.cloud); LS.set('lastCloudSession', envelope.cloud.session_id)
    setSelectedGroup(null); setSelectedAlert(null); setFixedItems(new Set()); setBookChecked(new Set()); setBankChecked(new Set()); setSmartPairs(new Set()); setActiveSplit(null)
  }
  const currentLearningScope = () => learningScope.trim() || fileB.split(/[\\/]/).pop() || null
  // V5.1 §5.4：取消只在批次边界生效——不中断正在执行的请求，
  // 因此不会把中途输出当成有效完成，也不会产生部分应用。
  const cancelCloud = async () => {
    try {
      const r = await invoke<any>('cloud_recon_cancel', { requestId: cloudRequest.current })
      setCloudProgress(r?.note || '已请求停止')
    } catch (e) { setCloudError(String(e)) }
  }
  const runCloud = async (confirmed = false, resume = pendingResume) => {
    if (busyRef.current || !fileA || !fileB) return
    // V5.0 §08：收费模式必须在发起前明确告知，且只有用户确认后才真正提交。
    if (aiProvider === 'deepseek' && !confirmed) { setPendingResume(resume); setChargeConfirm(true); return }
    setChargeConfirm(false)
    busyRef.current = true; setCloudBusy(true); setCloudError(''); setCloudProgress('准备完整数据…')
    const requestId = crypto.randomUUID(); cloudRequest.current = requestId
    try {
      const envelope = await invoke<any>('cloud_reconcile_files', { fileBook: fileA, fileBank: fileB, opts: reconOptions, requestId, learningScope: currentLearningScope(), resumeSessionId: resume || null })
      if (cloudRequest.current === requestId) acceptCloudEnvelope(envelope)
    } catch (e) { setCloudError(String(e)) }
    finally { busyRef.current = false; setCloudBusy(false); setPendingResume('') }
  }
  const cloudDecision = async (matchId: string, action: string) => {
    if (busyRef.current || !cloud) return
    busyRef.current = true; setCloudBusy(true); setCloudError(''); setCloudProgress('正在保存并更新对账结果…')
    try {
      acceptCloudEnvelope(await invoke('cloud_recon_decide', { sessionId: cloud.session_id, matchId, action }))
      setCloudRules(await invoke<any[]>('cloud_recon_rules'))
    } catch (e) { setCloudError(String(e)) }
    finally { busyRef.current = false; setCloudBusy(false) }
  }
  const toggleCloudRule = async (ruleId: string, enabled: boolean) => {
    if (busyRef.current) return
    busyRef.current = true; setCloudBusy(true); setCloudError('')
    try { setCloudRules(await invoke<any[]>('cloud_recon_toggle_rule', { ruleId, enabled })) }
    catch (e) { setCloudError(String(e)) }
    finally { busyRef.current = false; setCloudBusy(false) }
  }
  const learnAlias = async (matchId: string, fullName: string, alias: string, kind: string) => {
    if (busyRef.current || !cloud) return
    busyRef.current = true; setCloudBusy(true); setCloudError(''); setCloudProgress('正在核对原文证据并回放已确认历史…')
    try { setCloudRules(await invoke<any[]>('cloud_recon_learn_alias', { sessionId: cloud.session_id, matchId, fullName, alias, kind })) }
    catch (e) { setCloudError(String(e)) }
    finally { busyRef.current = false; setCloudBusy(false) }
  }
  const restoreCloud = async () => {
    if (loading || busyRef.current) return
    bankPreviewRequest.current++; setBankPreviewBusy(false)
    busyRef.current = true; setCloudBusy(true); setCloudError(''); setCloudProgress('正在恢复上次任务…')
    try { acceptCloudEnvelope(await invoke('cloud_recon_load', { sessionId: LS.get('lastCloudSession', '') })); setFileA(''); setFileB(''); setBankPreview(null); setBankPreviewError(''); setDataPeriod('') }
    catch (e) { setCloudError(String(e)) }
    finally { busyRef.current = false; setCloudBusy(false) }
  }
  const [showFields, setShowFields] = useState(LS.get('fields', { voucher: true, summary: true, cp: true, remark: true, date: true }))
  const toggleField = (k: string) => { const n = { ...showFields, [k]: !(showFields as any)[k] }; setShowFields(n); LS.set('fields', n) }
  const [colWidths, setColWidths] = useState<Record<string, number>>(LS.get('colWidths', {}))
  const resizeCol = useCallback((key: string, delta: number) => {
    setColWidths(prev => { const n = { ...prev, [key]: Math.max(30, Math.min(300, (prev[key] || 60) + delta)) }; LS.set('colWidths', n); return n })
  }, [])

  useEffect(() => { loadSnaps().catch(e => console.error('[灵犀对账] 加载快照失败:', e)) }, [])
  const [, setResizeKey] = useState(0)
  useEffect(() => {
    let timer: any = null
    const h = () => { clearTimeout(timer); timer = setTimeout(() => setResizeKey(k => k + 1), 150) }
    window.addEventListener('resize', h)
    return () => { window.removeEventListener('resize', h); clearTimeout(timer) }
  }, [])
  useEffect(() => {
    const h = (e: KeyboardEvent) => { if ((e.ctrlKey || e.metaKey) && e.key === 'b') { e.preventDefault(); setSidebarVisible(v => !v) } }
    window.addEventListener('keydown', h)
    return () => window.removeEventListener('keydown', h)
  }, [])
  // 智能配对：模糊匹配 — 扩展搜索空间(counterparty+summary+remark), 子串+词元双重匹配
  useEffect(() => {
    if (!selectedGroup) return
    const bis = selectedGroup.book_items || []
    const bks = selectedGroup.bank_items || []
    const pairs = new Set<string>()
    const usedBk = new Set<number>()
    for (let bi = 0; bi < bis.length; bi++) {
      const bt = cnTokens(bis[bi].summary)
      if (bt.length === 0) continue
      let best: { idx: number; score: number } | null = null
      for (let bki = 0; bki < bks.length; bki++) {
        if (usedBk.has(bki)) continue
        const bkIt = bks[bki]
        const bkText = [bkIt.counterparty, bkIt.summary, bkIt.extracted_remark].filter(Boolean).join(' ')
        const bkt = cnTokens(bkText)
        if (bkt.length === 0 && bkText.length === 0) continue
        const exactHits = bt.filter(t => bkt.includes(t)).length
        const substrHits = bt.filter(t => t.length >= 2 && bkText.includes(t)).length
        const effHits = Math.max(exactHits, substrHits)
        const ov = effHits / Math.max(bt.length, bkt.length || 1)
        if (ov >= 0.25 && (!best || ov > best.score)) best = { idx: bki, score: ov }
      }
      if (best) { pairs.add(`${bi}-${best.idx}`); usedBk.add(best.idx) }
    }
    setSmartPairs(pairs)
    const bc = new Set<number>(); const bkc = new Set<number>()
    for (const p of pairs) { const [bi, bki] = p.split('-').map(Number); bc.add(bi); bkc.add(bki) }
    setBookChecked(bc); setBankChecked(bkc)
  }, [selectedGroup])

  const loadSnaps = async () => { try { const s = await invoke('load_snapshots'); if (Array.isArray(s)) setSnapshots(s) } catch (e) { console.error('加载快照失败:', e) } }

  const run = async () => {
    if (loading || busyRef.current || bankPreviewBusy || bankPreviewError) return
    if (!fileA || !fileB) { setError('请选择两个文件'); return }
    setLoading(true); setError(''); setResult(null); setSelectedGroup(null); setSelectedAlert(null); setFixedItems(new Set()); setBookChecked(new Set()); setBankChecked(new Set()); setSmartPairs(new Set()); setCarryOver(null); setDataPeriod(''); setActiveSplit(null)
    setCloud(null); setCloudError('')
    try {
      const r = await invoke('run_recon', { fileBook: fileA, fileBank: fileB, opts: { key_col: null, amount_col: null, date_col: null, tolerance: 0.5, date_tolerance: 30 }, learningScope: currentLearningScope() })
      if (!r || !(r as any).summary) { setError('对账返回数据异常'); setLoading(false); return }
      setResult(r)
      // 自动识别数据月份
      const allDates = [...(r as any).unmatched_book||[], ...(r as any).unmatched_bank||[], ...(r as any).matched||[]]
        .map((x: any) => x.date || x.book_row?.[0]).filter(Boolean)
      if (allDates.length > 0) {
        const monthCount: Record<string,number> = {}
        for (const d of allDates) { const m = String(d).slice(0,7); if (/^\d{4}-\d{2}$/.test(m)) monthCount[m] = (monthCount[m]||0)+1 }
        const top = Object.entries(monthCount).sort((a,b) => b[1]-a[1])[0]
        if (top) setDataPeriod(top[0])
      }
      if (autoCloud) await runCloud()
      else if ((r as any).same_amount_groups?.length) setSelectedGroup((r as any).same_amount_groups[0])
    } catch (e: any) { setError(String(e)); console.error('对账失败:', e) }
    setLoading(false)
  }

  const saveSnap = async () => {
    if (!result) return
    try {
      const period = new Date().toISOString().slice(0, 7)
      const meta = { period, created_at: new Date().toISOString(), matched_count: result.summary?.matched_count ?? 0, unmatched_count: (result.summary?.unmatched_book ?? 0) + (result.summary?.unmatched_bank ?? 0), match_rate: result.summary?.match_rate ?? 0, bank_balance: 0, book_balance: 0 }
      await invoke('save_snapshot', { period, meta, data: JSON.stringify({ ...result, cloud_report: cloud }) })
      await loadSnaps(); alert(`已暂存: ${period}`)
    } catch (e: any) { console.error('暂存失败:', e); alert('暂存失败: ' + String(e)) }
  }

  const loadCarryOver = async (snap: any) => {
    try {
      if (!snap?.meta?.period) { alert('快照数据异常,缺少period字段'); return }
      const period = snap.meta.period
      let dataStr: string | null = null
      // 策略1: 新命令按需加载
      try { dataStr = await invoke('load_snapshot_data', { period }) as string } catch { /* 新命令失败, 回退 */ }
      // 策略2: 回退到旧模式 (snap.data 可能仍有值)
      if (!dataStr && snap?.data && typeof snap.data === 'string') {
        try { const test = JSON.parse(snap.data); if (test?.summary) dataStr = snap.data } catch { /* 旧数据损坏 */ }
      }
      if (!dataStr || typeof dataStr !== 'string') { alert('无法加载快照数据,文件可能不存在或已损坏'); return }
      // 严格校验数据结构
      const parsed = JSON.parse(dataStr)
      if (!parsed?.summary) { alert('快照数据缺少summary'); return }
      if (!Array.isArray(parsed?.unmatched_book)) parsed.unmatched_book = []
      if (!Array.isArray(parsed?.unmatched_bank)) parsed.unmatched_bank = []
      setCarryOver(parsed); setShowSnaps(false)
    } catch (e: any) {
      console.error('调入快照失败:', e)
      alert('调入快照失败: ' + String(e))
    }
  }

  const s = result?.summary
  const sameGroups = result?.same_amount_groups || []
  const refundAlerts = result?.refund_alerts || []
  const itemKey = (it: any) => `${it.date}|${it.amount}|${it.summary}`
  const splitColors = [
    { ink: '#1D4ED8', bg: '#EFF6FF', border: '#93C5FD' },
    { ink: '#7E22CE', bg: '#FAF5FF', border: '#D8B4FE' },
    { ink: '#0F766E', bg: '#F0FDFA', border: '#5EEAD4' },
    { ink: '#9A3412', bg: '#FFF7ED', border: '#FDBA74' },
  ]
  const splitIdentity = (it: any) => JSON.stringify([it.date, Math.round(it.amount * 100), it.direction, it.voucher_no || '', it.summary || '', it.counterparty || ''])
  const splitMembership = new Map<string, number[]>()
  const addSplitMember = (side: string, it: any, index: number) => {
    const key = side + splitIdentity(it)
    const indices = splitMembership.get(key) || []
    if (!indices.includes(index)) indices.push(index)
    splitMembership.set(key, indices)
  }
  ;(result?.split_candidates || []).forEach((candidate: any, index: number) => {
    addSplitMember('book', candidate.book_item, index)
    candidate.bank_items.forEach((it: any) => addSplitMember('bank', it, index))
  })
  const splitGroupsFor = (items: any[], isBank: boolean): number[] => [...new Set(items.flatMap(it => splitMembership.get((isBank ? 'bank' : 'book') + splitIdentity(it)) || []))]
  const splitLabel = (index: number) => `G${String(index + 1).padStart(2, '0')}`
  const splitStyle = (indices: number[]): React.CSSProperties => {
    if (!indices.length) return {}
    const index = activeSplit !== null && indices.includes(activeSplit) ? activeSplit : indices[0]
    const color = splitColors[index % splitColors.length]
    return { background: indices.length === 1 || activeSplit === index ? color.bg : T.card,
      borderLeft: `4px solid ${color.border}`, outline: activeSplit === index ? `2px solid ${color.ink}` : undefined, outlineOffset: -2 }
  }
  const splitBadges = (indices: number[]) => indices.map(index => {
    const color = splitColors[index % splitColors.length]
    return <button key={index} type="button" aria-label={`定位拆分候选 ${splitLabel(index)}`} aria-pressed={activeSplit === index}
      title={`拆分候选 ${splitLabel(index)}，同组同色，尚未核销`}
      onClick={e => { e.stopPropagation(); setActiveSplit(index); const detail = document.getElementById(`split-candidate-${index}`) as HTMLDetailsElement | null; if (detail) { detail.open = true; detail.scrollIntoView({ behavior: 'smooth', block: 'nearest' }) } }}
      style={{ color: color.ink, background: color.bg, border: `1px solid ${color.border}`, borderRadius: 4, padding: '2px 5px', fontSize: 10, fontWeight: 600, cursor: 'pointer', flexShrink: 0 }}>
      {splitLabel(index)}
    </button>
  })

  return (
    <ErrorBoundary>
    <div className="finance-workspace" style={{ display: 'flex', flexDirection: 'column', height: '100vh', background: T.bg }}>
      {/* ── 顶部标题栏 ── */}
      <div style={{ background: T.card, flexShrink: 0, borderBottom: `1px solid ${T.border}` }}>
        <div style={{ padding: '10px 20px', display: 'flex', alignItems: 'center', gap: 16 }}>
          {/* Logo + 标题 */}
          <div style={{ display: 'flex', alignItems: 'center', gap: 10, flexShrink: 0 }}>
            <div style={{ width: 30, height: 30, borderRadius: 8, background: T.brand, display: 'flex', alignItems: 'center', justifyContent: 'center', fontSize: 14, fontWeight: 700, color: '#fff', flexShrink: 0 }}>灵</div>
            <div style={{ display: 'flex', flexDirection: 'column', lineHeight: 1.2 }}>
              <span style={{ fontWeight: 650, fontSize: 15, color: T.t1, letterSpacing: '0.01em' }}>灵犀对账</span>
              <span style={{ fontSize: 11, color: T.t3, fontWeight: 400 }}>银行流水与账套明细核对</span>
            </div>
          </div>
          {/* 文件选择 + 操作 */}
          <div style={{ display: 'flex', gap: 8, flex: 1, alignItems: 'center' }}>
            <DropZone disabled={loading || cloudBusy} file={fileA} label="来源A：银行科目明细" onFile={v => { if (!loading && !busyRef.current) { setFileA(v); setResult(null); setCloud(null) } }} />
            <DropZone disabled={loading || cloudBusy} file={fileB} label="来源B：银行对账单" onFile={chooseBank} />
            <button onClick={run} disabled={loading || cloudBusy || bankPreviewBusy || !!bankPreviewError || !fileA || !fileB} style={{ background: loading ? '#D1D5DB' : T.brand, color: '#fff', border: 'none', borderRadius: 6, padding: '8px 24px', fontSize: 12, fontWeight: 600, cursor: loading ? 'not-allowed' : 'pointer', whiteSpace: 'nowrap', flexShrink: 0 }}>{loading ? '匹配中...' : '开始对账'}</button>
            {error && <span style={{ color: T.red, fontSize: 11, flexShrink: 0 }}>{error}</span>}
            <button onClick={() => setAiSettingsOpen(true)} style={{ background: T.blueBg, border: `1px solid ${T.border}`, borderRadius: 6, padding: '6px 10px', fontSize: 11, cursor: 'pointer', whiteSpace: 'nowrap', flexShrink: 0, color: T.t2 }}>AI 设置</button>
            <button onClick={() => setAiLogsOpen(true)} style={{ background: T.blueBg, border: `1px solid ${T.border}`, borderRadius: 6, padding: '6px 10px', fontSize: 11, cursor: 'pointer', whiteSpace: 'nowrap', flexShrink: 0, color: T.t2 }}>调用记录</button>
          </div>
        </div>
        {/* 数据信息栏 */}
        <div style={{ padding: '6px 20px 10px 56px', display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 12, fontSize: 12, color: T.t3 }}>
          <label style={{ color: T.t2, display: 'flex', alignItems: 'center', gap: 5 }}><input type="checkbox" disabled={loading || cloudBusy} checked={autoCloud} onChange={e => { setAutoCloud(e.target.checked); LS.set('autoCloud', e.target.checked) }} />本地完成后运行 AI辅助增强</label>
          <label style={{ display: 'flex', alignItems: 'center', gap: 5 }}>规则适用企业/账户 <input aria-label="规则适用企业或账户" value={learningScope} disabled={loading || cloudBusy} placeholder="如：科桥-中行3965" onChange={e => { setLearningScope(e.target.value); LS.set('learningScope', e.target.value) }} style={{ width: 160, border: `1px solid ${T.border}`, borderRadius: 6, background: T.card, padding: '4px 8px', color: T.t1 }} /></label>
          <button disabled={loading || cloudBusy || !fileA || !fileB} onClick={() => runCloud()} style={{ background: T.blueBg, border: `1px solid ${T.border}`, borderRadius: 6, padding: '4px 10px', color: T.brand, fontSize: 12, cursor: 'pointer' }}>AI辅助增强</button>
          {aiProvider === 'deepseek' && <span style={{ color: '#B45309', fontWeight: 600 }}>当前为 DeepSeek Flash（收费）</span>}
          {cloudBusy && <button disabled={loading} onClick={cancelCloud} style={{ border: '1px solid #FDBA74', background: '#FFF7ED', borderRadius: 6, padding: '4px 10px', color: '#9A3412', fontSize: 12, fontWeight: 600, cursor: 'pointer' }}>停止</button>}
          <span>交易明细及复核所需原表内容发送至所配置的 AI 服务商；金额和方向保持不变</span>
          {!result && cloudBusy && <span role="status">{cloudProgress || '正在复核原始文件…'}</span>}
          {LS.get('lastCloudSession', '') && <button disabled={loading || cloudBusy} onClick={restoreCloud}>恢复上次云端任务</button>}
          {cloud?.status === 'partial' && <button disabled={loading || cloudBusy || !fileA || !fileB} onClick={() => runCloud(false, cloud.session_id)}>继续未完成批次</button>}
          {!result && cloudError && <span role="alert" style={{ color: T.red }}>{cloudError}</span>}
          {/* V5.1 §5.5：重启后只询问，不自动续跑、不自动消耗额度 */}
          {unfinished.length > 0 && !cloudBusy && <div role="alert" style={{ flexBasis: '100%', padding: '8px 10px', border: `1px solid ${T.border}`, background: '#F8FAFC', borderRadius: 8, lineHeight: 1.6 }}>
            <b>存在未完成的 AI 对账任务（{unfinished.length} 个）。</b>
            最近一个：{unfinished[0].session_id} · 已复核 {unfinished[0].reviewed_records}/{unfinished[0].total_records} 条 · 待确认 {unfinished[0].pending_decisions} 组。
            是否继续？继续只会补未完成的批次，已完成部分不会重复提交。
            <div style={{ marginTop: 6, display: 'flex', gap: 8 }}>
              <button disabled={!fileA || !fileB} onClick={() => { const target = unfinished[0].session_id; setUnfinished([]); runCloud(false, target) }}
                style={{ border: '1px solid #CBD5E1', background: '#fff', borderRadius: 6, padding: '3px 10px', fontSize: 12, cursor: (!fileA || !fileB) ? 'not-allowed' : 'pointer', color: T.brand }}>继续未完成任务</button>
              <button onClick={() => setUnfinished([])} style={{ border: 'none', background: 'none', fontSize: 12, cursor: 'pointer', color: '#6B7280', textDecoration: 'underline' }}>暂不处理</button>
            </div>
            {!fileA || !fileB ? <div style={{ fontSize: 11, color: '#9CA3AF', marginTop: 4 }}>继续前请先重新选择账套与银行文件（数据指纹一致才会复用上次结论）。</div> : null}
          </div>}
          {chargeConfirm && <div role="alert" style={{ flexBasis: '100%', padding: '8px 10px', border: '1px solid #FDBA74', background: '#FFF7ED', borderRadius: 8, color: '#9A3412', lineHeight: 1.6 }}>
            <b>正在使用 DeepSeek Flash（收费）。</b>这是你手动选择的付费服务，本次核对容量不足时最多拆成 3 片；仍超出容量的记录会明确留待核实。费用由 DeepSeek 账户按官方单价实时计扣。免费模型不会因此被改动，DeepSeek 也不会在自动路径中被选中。
            <div style={{ marginTop: 6, display: 'flex', gap: 8 }}>
          <button disabled={loading || cloudBusy || !fileA || !fileB} onClick={() => runCloud(true)} style={{ border: '1px solid #FDBA74', background: '#fff', borderRadius: 6, padding: '3px 10px', fontSize: 12, cursor: 'pointer', color: '#9A3412', fontWeight: 600 }}>确认并发起（产生费用）</button>
              <button disabled={cloudBusy} onClick={() => setChargeConfirm(false)} style={{ border: `1px solid ${T.border}`, background: '#fff', borderRadius: 6, padding: '3px 10px', fontSize: 12, cursor: 'pointer' }}>取消</button>
            </div>
          </div>}
          {dataPeriod ? (
            <span>对账期间：<span style={{ color: T.t1, fontWeight: 500 }}>{dataPeriod}</span></span>
          ) : (
            <span>对账期间：<span style={{ color: T.t3 }}>—</span></span>
          )}
        </div>
      </div>

      {(bankPreview || bankPreviewBusy || bankPreviewError) && <div role="status" style={{ padding: '7px 20px', fontSize: 12, background: bankPreviewError ? '#FEF2F2' : '#ECFDF5', color: bankPreviewError ? '#B91C1C' : '#065F46', flexShrink: 0 }}>
        {bankPreviewBusy ? '正在本地识别银行格式并校验原始金额…' : bankPreviewError ? `银行文件识别失败：${bankPreviewError}` : `${bankPreview.format} · ${bankPreview.sheet} · ${bankPreview.count}笔：收入${bankPreview.income_count}笔 ¥${fmt(bankPreview.income)}，支出${bankPreview.expense_count}笔 ¥${fmt(bankPreview.expense)}。方向依据：${bankPreview.direction_basis}`}
        {bankPreviewError && fileB && /未发现可识别|未找到.*表头|未找到借方\/贷方列|未能识别日期列|必须分别识别借方和贷方金额列|缺少列/.test(bankPreviewError) && <button style={{ marginLeft: 10, color: '#1d4ed8' }} onClick={() => setFormatHelp({ file: fileB, side: 'bank' })}>AI 识别此银行格式</button>}
      </div>}
      {error && fileA && /未发现可识别|未找到.*表头|未找到借方\/贷方列|未能识别日期列|必须分别识别借方和贷方金额列|缺少列/.test(error) && <div style={{ padding: '6px 20px', fontSize: 12, background: '#eff6ff' }}>账套文件若为新格式，可让 AI 提议列映射，再由本地逐行验证。<button style={{ marginLeft: 8, color: '#1d4ed8' }} onClick={() => setFormatHelp({ file: fileA, side: 'bank_book' })}>AI 识别账套格式</button></div>}

      {!s ? (
        <div style={{ flex: 1, display: 'flex', alignItems: 'center', justifyContent: 'center', color: T.t3, fontSize: 13 }}>选择两个文件后点击"开始对账"</div>
      ) : (
        <div style={{ flex: 1, minHeight: 0, display: 'flex' }}>
        <Allotment key={isSidebarVisible ? 'vis' : 'hid'} defaultSizes={isSidebarVisible ? (LS.get('panelSizes', []).length === 2 ? LS.get('panelSizes', [72, 28]) : [72, 28]) : [100, 0]} onChange={(sizes: number[]) => { if (isSidebarVisible) LS.set('panelSizes', sizes) }}>
          <Allotment.Pane minSize={180}>
          <div style={{ height: '100%', display: 'flex', flexDirection: 'column', gap: 8, overflowY: 'auto', padding: '8px 4px 8px 0', minHeight: 0 }}>
            {/* Stats Cards */}
            <div style={{ display: 'flex', gap: 12, padding: '0 4px 8px' }}>
              {[{ l: '已对账（企业笔数）', v: s.matched_count, c: T.green }, { l: '未匹配（双方笔数）', v: s.unmatched_book + s.unmatched_bank, c: T.amber }, { l: '待确认金额组', v: sameGroups.length + '组', c: T.red }, { l: '对账率（企业侧）', v: s.match_rate + '%', c: T.brand }].map(x => (
                <div key={x.l} style={{ flex: 1, background: T.card, borderRadius: 10, padding: '14px 18px', boxShadow: '0 1px 2px rgba(0,0,0,0.04)' }}>
                  <div style={{ fontSize: 10, color: T.t3, marginBottom: 4, fontWeight: 500 }}>{x.l}</div>
                  <div style={{ fontSize: 22, fontWeight: 700, color: x.c, ...mono }}>{x.v}</div>
                </div>
              ))}
            </div>

            {(cloud || cloudBusy || cloudError) && <CloudReconPanel report={cloud} busy={cloudBusy} progress={cloudProgress} error={cloudError} rules={cloudRules} onDecision={cloudDecision} onToggleRule={toggleCloudRule} onLearnAlias={learnAlias} />}

            {carryOver && carryOver.engine_version !== 2 && (
              <div role="status" style={{ padding: '8px 12px', background: T.amberBg, color: T.t2, fontSize: 12 }}>
                此历史快照由旧版规则生成，可能存在收付款方向错误。请用原始文件重新对账后再处理结转。
              </div>
            )}

            {/* 期初未达 — 带防御渲染 */}
            {carryOver?.unmatched_book?.length > 0 && (
              <div style={{ ...S.stmt, border: `2px solid ${T.amber}` }}>
                <div style={{ ...S.stmtHdr, background: T.amberBg, fontWeight: 700, display: 'flex', justifyContent: 'space-between' }}>
                  <span>📋 期初未达 — {carryOver.meta?.period || '历史'}结转</span>
                  <button onClick={() => setCarryOver(null)} style={{ background: 'none', border: 'none', cursor: 'pointer', fontSize: 14 }}>✕</button>
                </div>
                <div style={{ ...S.stmtSec, background: '#E6F4EA', color: '#0D533A' }}>+ 企业已收银行未收 ({(carryOver.unmatched_book?.filter((x: any) => x.direction === 'in') || []).length})</div>
                {(carryOver.unmatched_book?.filter((x: any) => x.direction === 'in') || []).map((it: any, i: number) => (
                  <div key={i} style={S.stmtRow}><span style={{ fontSize: 9, color: '#9CA3AF' }}>来源: {carryOver.meta?.period || '-'}</span><span style={{ flex: 1, fontSize: 10 }}>{it.summary}</span><span style={{ fontWeight: 600, fontSize: 10, ...mono }}>¥{fmt(Math.abs(it.amount))}</span></div>
                ))}
                <div style={{ ...S.stmtSec, background: T.redBg, color: T.red }}>- 企业已付银行未付 ({(carryOver.unmatched_book?.filter((x: any) => x.direction === 'out') || []).length})</div>
                {(carryOver.unmatched_book?.filter((x: any) => x.direction === 'out') || []).map((it: any, i: number) => (
                  <div key={i} style={S.stmtRow}><span style={{ fontSize: 9, color: '#9CA3AF', width: 35 }}>{it.date}</span><span style={{ flex: 1, fontSize: 10 }}>{it.summary}</span><span style={{ fontWeight: 600, fontSize: 10, ...mono }}>¥{fmt(Math.abs(it.amount))}</span></div>
                ))}
              </div>
            )}

            {/* BRS Collapsible Cards — 双栏布局 */}
            <div style={{ display: 'flex', gap: 10 }}>
              {[{
                title: '企业账面调节', cards: [
                  { key: 'bank_recv', isBank: true, dir: 'in', label: '银行已收，企业未收', icon: '🏦' },
                  { key: 'bank_pay', isBank: true, dir: 'out', label: '银行已付，企业未付', icon: '🏦' },
                ]
              }, {
                title: '银行对账单调节', cards: [
                  { key: 'ent_recv', isBank: false, dir: 'in', label: '企业已收，银行未收', icon: '📥' },
                  { key: 'ent_pay', isBank: false, dir: 'out', label: '企业已付，银行未付', icon: '📤' },
                ]
              }].map((col, ci) => (
                <div key={ci} style={{ flex: 1, display: 'flex', flexDirection: 'column', gap: 10 }}>
                  <div style={{ fontWeight: 600, fontSize: 11, color: T.t3, padding: '0 4px', letterSpacing: '0.02em' }}>{col.title}</div>
                  {col.cards.map(card => {
                const src = card.isBank ? (result.unmatched_bank || []) : (result.unmatched_book || [])
                const opp = card.isBank ? (result.unmatched_book || []) : (result.unmatched_bank || [])
                const items = src.filter((x: any) => x.direction === card.dir)
                const oppItems = opp.filter((x: any) => x.direction === card.dir)
                if (!items || !Array.isArray(items)) return null
                const totalAmt = items.reduce((s: number, x: any) => s + Math.abs(x?.amount ?? 0), 0)
                const amtMap = new Map<number, any[]>()
                for (const it of items) { const k = Math.round(it.amount * 100); if (!amtMap.has(k)) amtMap.set(k, []); amtMap.get(k)!.push(it) }
                const oppCountMap = new Map<number, number>()
                for (const it of oppItems) { const k = Math.round(it.amount * 100); oppCountMap.set(k, (oppCountMap.get(k) || 0) + 1) }
                const nk = (a: number) => Math.round(a * 100)
                // Helper: 判断某金额键下所有明细是否全部匹配
                const isKeyAllFixed = (amtK: number) => {
                  const g = sameGroups.find((sg: any) => sg.direction === card.dir && nk(sg.amount) === amtK)
                  if (g) {
                    const bis = g.book_items || []; const bks = g.bank_items || []
                    const abf = bis.length > 0 && bis.every((it: any) => fixedItems.has(itemKey(it)))
                    const akf = bks.length > 0 && bks.every((it: any) => fixedItems.has(itemKey(it)))
                    return (bis.length === 0 || abf) && (bks.length === 0 || akf) && (bis.length > 0 || bks.length > 0)
                  }
                  const grp = amtMap.get(amtK)!; return grp.every((it: any) => fixedItems.has(itemKey(it)))
                }
                const sortedKeys = [...amtMap.keys()].sort((a, b) => {
                  const aFixed = isKeyAllFixed(a); const bFixed = isKeyAllFixed(b)
                  if (aFixed !== bFixed) return aFixed ? 1 : -1  // 已匹配排后面
                  const ga = amtMap.get(a)!; const gb = amtMap.get(b)!
                  const gA = sameGroups.find((sg: any) => sg.direction === card.dir && nk(sg.amount) === a)
                  const gB = sameGroups.find((sg: any) => sg.direction === card.dir && nk(sg.amount) === b)
                  const ta = gA ? gA.book_items.length + gA.bank_items.length : ga.length + (oppCountMap.get(a)||0)
                  const tb = gB ? gB.book_items.length + gB.bank_items.length : gb.length + (oppCountMap.get(b)||0)
                  const aM = ta > 1; const bM = tb > 1
                  if (aM !== bM) return aM ? -1 : 1
                  if (aM) return b - a
                  return (ga[0]?.voucher_no || '').localeCompare(gb[0]?.voucher_no || '')
                })
                const isOpen = !collapsed.has(card.key)
                return (
                  <div key={card.key} style={{ background: T.card, borderRadius: 10, boxShadow: T.shadow, overflow: 'hidden' }}>
                    <button type="button" className="finance-disclosure" aria-expanded={isOpen} onClick={() => setCollapsed(prev => { const n = new Set(prev); if (n.has(card.key)) n.delete(card.key); else n.add(card.key); return n })}
                      style={{ width: '100%', padding: '10px 16px', display: 'flex', alignItems: 'center', gap: 10, cursor: 'pointer', userSelect: 'none', textAlign: 'left', border: 'none', background: '#FAFAFA', borderBottom: isOpen ? `1px solid ${T.border}` : 'none' }}>
                      <span style={{ fontSize: 14 }}>{card.icon}</span>
                      <span style={{ fontWeight: 600, fontSize: 12, color: T.t1, flex: 1 }}>{card.label}</span>
                      <span style={{ fontSize: 10, color: T.t3, background: '#F3F4F6', borderRadius: 9999, padding: '2px 10px', fontWeight: 500 }}>{items.length}笔 · {sortedKeys.length}组</span>
                      <span style={{ fontSize: 11, color: T.t2, fontWeight: 600, ...mono }}>¥{fmt(totalAmt)}</span>
                      <span className="finance-disclosure-caret" style={{ fontSize: 12, color: T.t3, transform: isOpen ? 'rotate(180deg)' : 'rotate(0deg)' }} aria-hidden="true">▾</span>
                    </button>
                    {isOpen && sortedKeys.length > 0 && (
                      <div>
                        <div style={{ display: 'flex', alignItems: 'center', padding: '3px 16px', fontSize: 8, color: T.t3, borderBottom: `1px solid ${T.border}`, background: '#FAFAFA', userSelect: 'none' }}>
                          {card.isBank ? (
                            <><span style={{ width: colWidths.bkDate || 72, flexShrink: 0 }}>日期</span><ResizeHandle onResize={dx => resizeCol('bkDate', dx)} />
                            <span style={{ width: colWidths.bkCp || 64, flexShrink: 0 }}>收付款人</span><ResizeHandle onResize={dx => resizeCol('bkCp', dx)} />
                            <span style={{ flex: 1 }}>用途/摘要</span></>
                          ) : (
                            <><span style={{ width: colWidths.entVoucher || 54, flexShrink: 0 }}>凭证号</span><ResizeHandle onResize={dx => resizeCol('entVoucher', dx)} />
                            <span style={{ flex: 1 }}>摘要</span></>
                          )}
                          <ResizeHandle onResize={dx => resizeCol('amount', dx)} />
                          <span style={{ width: colWidths.amount || 80, flexShrink: 0, textAlign: 'right' }}>金额</span>
                          <span style={{ width: 40, flexShrink: 0 }} />
                        </div>
                        {sortedKeys.map(amtK => {
                          const group = amtMap.get(amtK)!
                          const splitIndices = splitGroupsFor(group, card.isBank)
                          const g = sameGroups.find((sg: any) => sg.direction === card.dir && nk(sg.amount) === amtK)
                          const unmatchedN = group.length; const unmatchedM = oppCountMap.get(amtK) || 0
                          // Badges show actual unmatched counts from this card's direction only
                          const totalN = unmatchedN
                          const totalM = unmatchedM
                          const isMulti = (g ? g.book_items.length + g.bank_items.length : unmatchedN + unmatchedM) > 1
                          if (isMulti) {
                            const diff = unmatchedN - unmatchedM
                            // 计算是否全部匹配
                            const bis = g ? g.book_items || [] : []
                            const bks = g ? g.bank_items || [] : []
                            const allBookFixed = bis.length > 0 && bis.every((it: any) => fixedItems.has(itemKey(it)))
                            const allBankFixed = bks.length > 0 && bks.every((it: any) => fixedItems.has(itemKey(it)))
                            const hasItems = bis.length > 0 || bks.length > 0
                            const allFixed = hasItems && (bis.length === 0 || allBookFixed) && (bks.length === 0 || allBankFixed)
                            return (
                              <div key={'g'+amtK} style={{ padding: '8px 16px', display: 'flex', alignItems: 'center', gap: 10, borderBottom: '1px solid #F3F4F6',
                                background: selectedGroup === g ? '#F9FAFB' : 'transparent', ...splitStyle(splitIndices),
                                opacity: allFixed ? 0.35 : 1, textDecoration: allFixed ? 'line-through' : 'none', transition: 'opacity .16s, color .16s' }}
                                onMouseEnter={e => { if (!splitIndices.length && (!selectedGroup || selectedGroup !== g)) (e.currentTarget as HTMLElement).style.background = '#F9FAFB' }}
                                onMouseLeave={e => { if (!splitIndices.length && (!selectedGroup || selectedGroup !== g)) (e.currentTarget as HTMLElement).style.background = 'transparent' }}>
                                {splitBadges(splitIndices)}
                                <span style={{ fontWeight: 700, fontSize: 13, color: T.t1, flexShrink: 0, minWidth: 90, ...mono }}>¥{fmt(amtK / 100)}</span>
                                <span style={{ fontSize: 9, color: T.blue, background: T.blueBg, borderRadius: 9999, padding: '2px 8px', flexShrink: 0, fontWeight: 500 }}>企:{totalN}笔</span>
                                <span style={{ fontSize: 9, color: T.green, background: T.greenBg, borderRadius: 9999, padding: '2px 8px', flexShrink: 0, fontWeight: 500 }}>银:{totalM}笔</span>
                                {diff !== 0 && <span style={{ fontSize: 9, fontWeight: 600, color: '#fff', background: diff > 0 ? T.blue : T.red, borderRadius: 4, padding: '2px 8px', flexShrink: 0 }}>差:{diff > 0 ? '+' : ''}{diff}笔</span>}
                                <span style={{ flex: 1 }} />
                                {g && <span onClick={(e) => { e.stopPropagation(); setSelectedGroup(g); setSelectedAlert(null); setBookChecked(new Set()); setBankChecked(new Set()); setSmartPairs(new Set()) }}
                                  style={{ fontSize: 10, color: allFixed ? T.t3 : T.blue, cursor: 'pointer', flexShrink: 0, whiteSpace: 'nowrap', fontWeight: 600, background: allFixed ? '#F3F4F6' : T.blueBg, borderRadius: 6, padding: '3px 10px', opacity: allFixed ? 0.6 : 1, textDecoration: allFixed ? 'line-through' : 'none' }}>{allFixed ? '⭕️ 已匹配' : '查看详情'}</span>}
                              </div>
                            )
                          } else {
                            const it = group[0]; const isMarked = fixedItems.has(itemKey(it)); const diff = unmatchedN - unmatchedM
                            return (
                              <div key={'d'+amtK} style={{ ...S.stmtRow, ...splitStyle(splitIndices), opacity: isMarked ? 0.35 : 1, textDecoration: isMarked ? 'line-through' : 'none', borderBottom: '1px solid #F3F4F6', justifyContent: 'space-between' }}
                                onMouseEnter={e => { if (!splitIndices.length) e.currentTarget.style.background = '#F9FAFB' }}
                                onMouseLeave={e => { if (!splitIndices.length) e.currentTarget.style.background = 'transparent' }}>
                                {splitBadges(splitIndices)}
                                <div style={{ display: 'flex', alignItems: 'center', gap: 6, flex: 1, minWidth: 0 }}>
                                {card.isBank ? (
                                  <><span style={{ fontSize: 10, color: T.t3, flexShrink: 0, width: colWidths.bkDate || 72, overflow:'hidden',textOverflow:'ellipsis',whiteSpace:'nowrap' }}>{it.date}</span><span style={{ color: T.t3, flexShrink: 0 }}>·</span><ResizeHandle onResize={dx => resizeCol('bkDate', dx)} /><span style={{ fontSize: 10, color: T.t2, fontWeight: 600, flexShrink: 0, width: colWidths.bkCp || 64, overflow:'hidden',textOverflow:'ellipsis',whiteSpace:'nowrap' }} title={it.counterparty}>{it.counterparty}</span><span style={{ color: T.t3, flexShrink: 0 }}>·</span><ResizeHandle onResize={dx => resizeCol('bkCp', dx)} /><span style={{ flex: 1, fontSize: 10, color: T.t2, overflow:'hidden',textOverflow:'ellipsis',whiteSpace:'nowrap' }} title={smartRemark(it)}>{smartRemark(it)}</span></>
                                ) : (
                                  <><span style={{ fontSize: 10, color: T.t2, fontWeight: 600, flexShrink: 0, width: colWidths.entVoucher || 54, overflow:'hidden',textOverflow:'ellipsis',whiteSpace:'nowrap' }} title={it.voucher_no}>{it.voucher_no}</span><span style={{ color: T.t3, flexShrink: 0 }}>·</span><ResizeHandle onResize={dx => resizeCol('entVoucher', dx)} /><span style={{ flex: 1, fontSize: 10, overflow:'hidden',textOverflow:'ellipsis',whiteSpace:'nowrap', color: isMarked ? T.t3 : T.t2 }}>{it.summary}</span></>
                                )}
                                </div>
                                <div style={{ display: 'flex', alignItems: 'center', gap: 6, flexShrink: 0 }}>
                                <span style={{ fontWeight: 600, fontSize: 12, color: T.t1, width: colWidths.amount || 80, textAlign: 'right', flexShrink: 0, ...mono }}>¥{fmt(Math.abs(it.amount))}</span>
                                <span style={{ fontSize: 9, fontWeight: 500, color: T.t3, background: '#F3F4F6', borderRadius: 4, padding: '2px 6px', flexShrink: 0 }}>{diff !== 0 ? (diff > 0 ? `+${diff}` : `${diff}`) : '+0'}</span>
                                <span onClick={(e) => { e.stopPropagation(); if (cloud || cloudBusy || loading) return; setFixedItems(prev => { const n = new Set(prev); const k = itemKey(it); if (n.has(k)) n.delete(k); else n.add(k); return n }) }}
                                  style={{ fontSize: 12, color: isMarked ? T.green : T.t3, cursor: 'pointer', flexShrink: 0, userSelect: 'none', width: 18, textAlign: 'center' }} title="标记切换">{isMarked ? '✓' : '○'}</span>
                                </div>
                              </div>
                            )
                          }
                        })}
                      </div>
                    )}
                    {isOpen && sortedKeys.length === 0 && (
                      <div style={{ padding: '16px', textAlign: 'center', fontSize: 10, color: T.t3 }}>暂无差异项</div>
                    )}
                  </div>
                )
              })}
                </div>
              ))}
            </div>

            {/* Refund alerts */}
            {refundAlerts.map((ra: any, i: number) => (
              <div key={i} style={{ padding: '6px 12px', borderRadius: 8, background: selectedAlert === ra ? T.amberBg : T.redBg, border: `1px solid ${selectedAlert === ra ? T.amber : '#FCA5A5'}`, cursor: 'pointer', fontSize: 10, display: 'flex', alignItems: 'center', gap: 6 }} onClick={() => { setSelectedAlert(ra); setSelectedGroup(null) }}>
                <span style={{ fontSize: 11 }}>⚠</span><span style={{ fontSize: 10 }}><b>疑似退款重付</b> — {ra.diagnosis}</span><span style={{ fontSize: 9, color: '#6366f1', marginLeft: 'auto' }}>查看详情→</span>
              </div>
            ))}

            {(result?.split_candidates || []).length > 0 && (
              <div style={{ ...S.stmt, padding: 12 }}>
                <div style={{ fontWeight: 600, fontSize: 12 }}>疑似拆分付款 / 收款（需核对凭证）</div>
                <div style={{ color: T.t2, fontSize: 12, margin: '6px 0' }}>以下金额可以相加对应，仍保留在未匹配列表，尚未核销。</div>
                {result.split_candidates.map((candidate: any, index: number) => (
                  <details key={index} id={`split-candidate-${index}`} style={{ padding: '8px', marginTop: 8, fontSize: 12, borderRadius: 6, ...splitStyle([index]) }}>
                    <summary style={{ cursor: 'pointer' }}>
                      <span style={{ color: splitColors[index % splitColors.length].ink, fontWeight: 600, marginRight: 8 }}>{splitLabel(index)}</span>
                      {candidate.book_item.voucher_no}：¥{fmt(candidate.book_item.amount)} = {candidate.bank_items.map((it: any) => '¥' + fmt(it.amount)).join(' + ')}
                    </summary>
                    <div style={{ padding: '6px 0', color: T.t2 }}>
                      企业：{candidate.book_item.date} · {candidate.book_item.summary}
                    </div>
                    {candidate.bank_items.map((it: any, i: number) => <div key={i} style={{ padding: '3px 0', color: T.t2 }}>
                      银行：{it.date} · {it.counterparty} · ¥{fmt(it.amount)}
                    </div>)}
                  </details>
                ))}
              </div>
            )}

            {/* Cross-period alerts — 摘要月份 vs 银行月份不符 */}
            {(result?.cross_period_alerts || []).map((ca: any, i: number) => !ca ? null : (
              <div key={'cp'+i} style={{ background: '#fef3c7', border: '1px solid #fcd34d', borderRadius: 6, padding: '6px 10px', fontSize: 10 }}>
                <span style={{ fontSize: 11 }}>📆</span> <b>可能前期未达</b> — {ca.hint}
                <div style={{ fontSize: 9, color: '#92400e', marginTop: 2 }}>¥{ca.item.amount.toLocaleString()} | {ca.item.summary}</div>
              </div>
            ))}
          </div>
          </Allotment.Pane>
          <Allotment.Pane minSize={isSidebarVisible ? 280 : 0} preferredSize={isSidebarVisible ? undefined : 0}>
          <div style={{ height: '100%', display: 'flex', flexDirection: 'column', gap: 6, overflowY: 'auto', padding: '4px 0 4px 4px', transition: 'opacity .18s cubic-bezier(.25,1,.5,1)', opacity: isSidebarVisible ? 1 : 0, pointerEvents: isSidebarVisible ? 'auto' : 'none' }}>
            {/* Actions + Collapse */}
            <div style={{ display: 'flex', gap: 6, alignItems: 'center' }}>
              <button onClick={() => {
                if (fixedItems.size > 0 && result && !cloud && !cloudBusy && !loading) {
                  setResult((prev: any) => {
                    if (!prev) return prev
                    const n = structuredClone(prev)
                    n.unmatched_book = (n.unmatched_book || []).filter((x: any) => !fixedItems.has(`${x.date}|${x.amount}|${x.summary}`))
                    n.unmatched_bank = (n.unmatched_bank || []).filter((x: any) => !fixedItems.has(`${x.date}|${x.amount}|${x.summary}`))
                    n.summary.unmatched_book = n.unmatched_book.length
                    n.summary.unmatched_bank = n.unmatched_bank.length
                    return n
                  })
                }
                setFixedItems(new Set())
              }} style={{ ...S.btn, background: T.card, color: T.t2, border: `1px solid ${T.border}`, fontSize: 11, flex: 1 }}>🔄 刷新</button>
              <button onClick={run} disabled={loading || cloudBusy} style={{ ...S.btn, background: T.brand, color: '#fff', fontSize: 11, flex: 1 }}>重新匹配</button>
              <button onClick={() => setSidebarVisible(false)} title="折叠面板 (Ctrl+B)" style={{ background: 'none', border: 'none', cursor: 'pointer', fontSize: 14, color: T.t3, padding: '2px 4px', flexShrink: 0 }}>⟩</button>
            </div>

            <button onClick={() => runCloud()} disabled={loading || cloudBusy || bankPreviewBusy || !!bankPreviewError || !fileA || !fileB} style={{ ...S.btn, background: '#6D28D9', color: '#fff' }}>{cloudBusy ? '云端分析处理中…' : '从原文件全量重新分析'}</button>
            {cloud && <div style={{ fontSize: 11, color: T.t2 }}>云端任务请在左侧分析面板确认或撤销；重新分析会重新读取原文件并生成新任务。</div>}

            {/* Diagnosis — dual tables with manual matching */}
            {!cloud && !cloudBusy && !loading && (selectedGroup || selectedAlert) && (
              <div style={{ border: '1px solid #fcd34d', borderRadius: 8, background: '#fffbeb', display: 'flex', flexDirection: 'column', position: 'relative', zIndex: 20, pointerEvents: 'auto', maxHeight: 500 }}>
                {/* 标题栏 — 固定 */}
                <div style={{ background: '#fef3c7', padding: '6px 10px', fontWeight: 600, fontSize: 11, display: 'flex', justifyContent: 'space-between', flexShrink: 0 }}>
                  <span>🔍 {selectedGroup ? `同金额比对 — ¥${fmt(selectedGroup.amount)}` : '退款重付详情'}</span>
                  <button onClick={() => { setSelectedGroup(null); setSelectedAlert(null); setBookChecked(new Set()); setBankChecked(new Set()); setSmartPairs(new Set()) }} style={{ background: 'none', border: 'none', cursor: 'pointer', fontSize: 14 }}>✕</button>
                </div>
                {/* 可滚动内容区 — flex:1 + overflow */}
                <div style={{ flex: 1, minHeight: 0, overflowY: 'auto', padding: '6px 8px' }}>
                  <div style={{ background: '#fff', border: '1px solid #fcd34d', borderRadius: 6, padding: '6px 10px', marginBottom: 8 }}>
                    <div style={{ fontWeight: 600, color: '#92400e', fontSize: 11, marginBottom: 4 }}>📋 异常诊断</div>
                    <div style={{ fontSize: 10, lineHeight: 1.5 }}><b>问题：</b>{selectedGroup ? selectedGroup.diagnosis : selectedAlert?.diagnosis}</div>
                    <div style={{ fontSize: 10, lineHeight: 1.5, marginTop: 2 }}><b>原因：</b>{selectedGroup?.cause || '银行流水一进一出多笔,企业只记了一笔'}</div>
                    <div style={{ fontSize: 10, lineHeight: 1.5, marginTop: 2 }}><b>处理：</b>{selectedGroup?.suggestion || '补录退款入账+二次付款2张凭证'}</div>
                  </div>
                  {/* 双栏明细表 */}
                  <div style={{ display: 'flex', gap: 6 }}>
                    {/* 左栏：企业明细 */}
                    <div style={{ flex: 1, minWidth: 0 }}>
                      <div style={{ fontSize: 9, fontWeight: 600, marginBottom: 2 }}>📋 企业明细 ({(selectedGroup?.book_items || selectedAlert?.book_items || []).length})</div>
                      <div style={{ border: '1px solid #e5e7eb', borderRadius: 4, overflow: 'hidden' }}>
                        <table style={{ width: '100%', fontSize: 9, borderCollapse: 'collapse' }}>
                          <thead><tr style={{ background: '#f8fafc' }}>{['', '凭证号', '摘要', '金额'].map(c => <th key={c} style={{ textAlign: 'left', padding: '3px 6px', fontSize: 9, fontWeight: 600 }}>{c}</th>)}</tr></thead>
                          <tbody>{(() => {
                            const items = (selectedGroup?.book_items || selectedAlert?.book_items || []) as any[]
                            const pairList: {bi: number, bki: number}[] = []
                            for (const p of smartPairs) { const [bi, bki] = p.split('-').map(Number); pairList.push({bi, bki}) }
                            const pairedBi = new Set(pairList.filter(p => items[p.bi]).map(p => p.bi))
                            const allItems = items.map((it: any, i: number) => ({it, i}))
                            const unmatched = allItems.filter(({i}) => !fixedItems.has(itemKey(items[i])))
                            const matched = allItems.filter(({i}) => fixedItems.has(itemKey(items[i])))
                            const sorted = [...unmatched, ...matched]
                            return sorted.map(({ it, i }) => {
                              if (!it) return null
                              const isFixed = fixedItems.has(itemKey(it))
                              const isSelected = bookChecked.has(i)
                              const isPaired = pairedBi.has(i)
                              const toggle = () => { if (isFixed) return; const n = new Set(bookChecked); if (n.has(i)) n.delete(i); else n.add(i); setBookChecked(n) }
                              return (
                                <tr key={i} onClick={toggle} style={{ borderTop: '1px solid #f1f5f9', height: 28, cursor: isFixed ? 'not-allowed' : 'pointer',
                                  background: isFixed ? '#f9fafb' : isSelected ? '#e0e7ff' : isPaired ? '#f0fdf4' : '#fff5f5',
                                  borderLeft: isFixed ? '3px solid #9CA3AF' : isSelected ? '3px solid #6366f1' : isPaired ? '3px solid #22c55e' : '3px solid #ef4444',
                                  opacity: isFixed ? 0.45 : 1, textDecoration: isFixed ? 'line-through' : 'none' }}>
                                  <td style={{ padding: '2px 4px' }}>
                                    <input type="checkbox" checked={isSelected} disabled={isFixed} readOnly
                                      style={{ cursor: isFixed ? 'not-allowed' : 'pointer', pointerEvents: 'none' }} />
                                  </td>
                                  <td style={{ padding: '2px 4px', color: '#6366f1' }}>{it.voucher_no}</td>
                                  <td style={{ padding: '2px 4px', fontSize: 9, maxWidth: 120, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{it.summary}</td>
                                  <td style={{ padding: '2px 4px', textAlign: 'right' }}>{fmt(it.amount)}</td>
                                </tr>
                              )
                            })
                          })()}</tbody>
                        </table>
                      </div>
                    </div>
                    {/* 右栏：银行明细 */}
                    <div style={{ flex: 1, minWidth: 0 }}>
                      <div style={{ fontSize: 9, fontWeight: 600, marginBottom: 2 }}>🏦 银行明细 ({(selectedGroup?.bank_items || selectedAlert?.bank_items || []).length})</div>
                      <div style={{ border: '1px solid #e5e7eb', borderRadius: 4, overflow: 'hidden' }}>
                        <table style={{ width: '100%', fontSize: 9, borderCollapse: 'collapse' }}>
                          <thead><tr style={{ background: '#f8fafc' }}>{['', '日期', '收付款人', '用途/摘要', '金额'].map(c => <th key={c} style={{ textAlign: 'left', padding: '3px 6px', fontSize: 9, fontWeight: 600 }}>{c}</th>)}</tr></thead>
                          <tbody>{(() => {
                            const items = (selectedGroup?.bank_items || selectedAlert?.bank_items || []) as any[]
                            const pairList: {bi: number, bki: number}[] = []
                            for (const p of smartPairs) { const [bi, bki] = p.split('-').map(Number); pairList.push({bi, bki}) }
                            const pairedBki = new Set(pairList.filter(p => items[p.bki]).map(p => p.bki))
                            const allItems = items.map((it: any, i: number) => ({it, i})).filter(({it}) => it)
                            const unmatched = allItems.filter(({i}) => !fixedItems.has(itemKey(items[i])))
                            const matched = allItems.filter(({i}) => fixedItems.has(itemKey(items[i])))
                            const sorted = [...unmatched, ...matched]
                            return sorted.map(({ it, i }) => {
                              if (!it) return null
                              const isFixed = fixedItems.has(itemKey(it))
                              const isSelected = bankChecked.has(i)
                              const isPaired = pairedBki.has(i)
                              const toggle = () => { if (isFixed) return; const n = new Set(bankChecked); if (n.has(i)) n.delete(i); else n.add(i); setBankChecked(n) }
                              return (
                                <tr key={i} onClick={toggle} style={{ borderTop: '1px solid #f1f5f9', height: 28, cursor: isFixed ? 'not-allowed' : 'pointer',
                                  background: isFixed ? '#f9fafb' : isSelected ? '#e0e7ff' : isPaired ? '#f0fdf4' : '#fff5f5',
                                  borderLeft: isFixed ? '3px solid #9CA3AF' : isSelected ? '3px solid #6366f1' : isPaired ? '3px solid #22c55e' : '3px solid #ef4444',
                                  opacity: isFixed ? 0.45 : 1, textDecoration: isFixed ? 'line-through' : 'none' }}>
                                  <td style={{ padding: '2px 4px' }}>
                                    <input type="checkbox" checked={isSelected} disabled={isFixed} readOnly
                                      style={{ cursor: isFixed ? 'not-allowed' : 'pointer', pointerEvents: 'none' }} />
                                  </td>
                                  <td style={{ padding: '2px 4px' }}>{it.date}</td>
                                  <td style={{ padding: '2px 4px', maxWidth: 80, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{it.counterparty}</td>
                                  <td style={{ padding: '2px 4px', fontSize: 9, color: '#6366f1', maxWidth: 120, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={smartRemark(it)}>{smartRemark(it)}</td>
                                  <td style={{ padding: '2px 4px', textAlign: 'right' }}>{fmt(it.amount)}</td>
                                </tr>
                              )
                            })
                          })()}</tbody>
                        </table>
                      </div>
                    </div>
                  </div>
                </div>
                {/* 固定底部操作栏 — 永远可见 */}
                <div style={{ flexShrink: 0, borderTop: '1px solid #fcd34d', padding: '8px', background: '#fffbeb', position: 'sticky', bottom: 0, zIndex: 20, pointerEvents: 'auto' }}>
                  <button onClick={() => {
                    const bIdxs = [...bookChecked]
                    const bkIdxs = [...bankChecked]
                    const bookItems = (selectedGroup?.book_items || selectedAlert?.book_items || []) as any[]
                    const bankItems = (selectedGroup?.bank_items || selectedAlert?.bank_items || []) as any[]
                    let matched = 0
                    const newFixed = new Set(fixedItems)
                    // Mark selected book items (if any)
                    for (const bidx of bIdxs) {
                      const bIt = bookItems[bidx]
                      if (!bIt) continue
                      newFixed.add(`${bIt.date}|${bIt.amount}|${bIt.summary}`)
                      matched++
                    }
                    // Mark selected bank items (if any)
                    for (const bkx of bkIdxs) {
                      const bkIt = bankItems[bkx]
                      if (!bkIt) continue
                      newFixed.add(`${bkIt.date}|${bkIt.amount}|${bkIt.summary}`)
                    }
                    setFixedItems(newFixed)
                    setBookChecked(new Set()); setBankChecked(new Set())
                    setCloudError('')
                    setResult((prev: any) => { const n = structuredClone(prev); n.summary.matched_count += matched; return n })
                    // Mark ALL selected book items
                    for (const bidx of bIdxs) {
                      const bIt = bookItems[bidx]
                      if (!bIt) continue
                      newFixed.add(`${bIt.date}|${bIt.amount}|${bIt.summary}`)
                      matched++
                    }
                    // Mark ALL selected bank items
                    for (const bkx of bkIdxs) {
                      const bkIt = bankItems[bkx]
                      if (!bkIt) continue
                      newFixed.add(`${bkIt.date}|${bkIt.amount}|${bkIt.summary}`)
                    }
                    setFixedItems(newFixed)
                    setBookChecked(new Set()); setBankChecked(new Set())
                    setCloudError('')
                    setResult((prev: any) => { const n = structuredClone(prev); n.summary.matched_count += matched; return n })
                    const allBookFixed = bookItems.length === 0 || (bookItems as any[]).every((it: any) => newFixed.has(itemKey(it)))
                    const allBankFixed = bankItems.length === 0 || (bankItems as any[]).every((it: any) => newFixed.has(itemKey(it)))
                    if (allBookFixed && allBankFixed) {
                      const finalFixed = new Set(newFixed)
                      for (const it of bookItems) finalFixed.add(itemKey(it))
                      for (const it of bankItems) finalFixed.add(itemKey(it))
                      setFixedItems(finalFixed)
                    }
                  }}
                  style={{ width: '100%', padding: '8px 0', border: 'none', borderRadius: 8,
                    background: (bookChecked.size > 0 || bankChecked.size > 0) ? '#6366f1' : '#d4d4d8',
                    color: '#fff', fontSize: 12, fontWeight: 600, cursor: 'pointer',
                    pointerEvents: 'auto', position: 'relative', zIndex: 20 }}>
                    ✅ {bookChecked.size > 0 && bankChecked.size > 0
                      ? `确认手工匹配 (企业 ${bookChecked.size} 笔 | 银行 ${bankChecked.size} 笔)`
                      : bookChecked.size > 0
                      ? `确认单边核销 (企业 ${bookChecked.size} 笔)`
                      : bankChecked.size > 0
                      ? `确认单边核销 (银行 ${bankChecked.size} 笔)`
                      : '请勾选要匹配的明细'}
                  </button>
                </div>
              </div>
            )}

            {/* Snapshot actions */}
            <button onClick={saveSnap} disabled={!result} style={{ ...S.btn, background: result ? T.amber : '#D1D5DB', color: '#fff', fontSize: 11 }}>💾 暂存本期</button>

            {/* Snapshots */}
            <div>
              <button onClick={() => setShowSnaps(!showSnaps)} style={{ ...S.btn, background: '#f1f5f9', color: '#475569', fontSize: 11, display: 'flex', justifyContent: 'space-between', padding: '8px 12px' }}>
                <span>📂 历史快照</span><span style={{ fontSize: 10, color: '#94a3b8' }}>({snapshots.length})</span>
              </button>
              {showSnaps && (
                <div style={{ border: '1px solid #e5e7eb', borderRadius: 8, marginTop: 4, overflow: 'hidden' }}>
                  {!snapshots?.length ? <div style={{ padding: 8, fontSize: 10, color: '#a8a29e' }}>暂无快照</div> :
                    snapshots.map((snap: any, i: number) => (
                      <div key={i} style={{ padding: '6px 10px', borderBottom: '1px solid #f1f5f9', display: 'flex', alignItems: 'center', gap: 8, fontSize: 10 }}>
                        <span style={{ fontWeight: 600 }}>{snap?.meta?.period || '未知'}</span>
                        <span style={{ color: '#a8a29e', fontSize: 9 }}>匹配率 {snap?.meta?.match_rate ?? '?'}%</span>
                        <span style={{ color: '#a8a29e', fontSize: 9 }}>未达 {snap?.meta?.unmatched_count ?? '?'}笔</span>
                        <button onClick={() => loadCarryOver(snap)} style={{ marginLeft: 'auto', background: '#6366f1', color: '#fff', border: 'none', borderRadius: 4, padding: '2px 8px', fontSize: 10, cursor: 'pointer' }}>调入本期</button>
                      </div>
                    ))}
                </div>
              )}
            </div>

            <button onClick={async () => {
              const today = new Date().toISOString().slice(0, 10)
              const minRows = 5
              const mkRows = (items: any[], getSummary: (it: any) => string) => {
                const rows: string[] = []
                const n = Math.max(items.length, minRows)
                for (let i = 0; i < n; i++) {
                  const it = items[i]
                  rows.push(`<tr><td style="text-align:center">${i+1}</td><td>${it ? getSummary(it) : ''}</td><td style="text-align:right">${it ? fmt(it.amount) : ''}</td></tr>`)
                }
                return rows.join('')
              }
              const secHdr = (title: string, bg: string) => `<tr><td colspan="3" style="background:${bg};font-weight:600;text-align:center;padding:4px">${title}</td></tr>`
              const stl = (w?: string) => `style="border:1px solid #999;padding:4px 6px;font-size:10pt;${w||''}"`
              const hdr = `<tr><th ${stl('text-align:center;width:40px')}>序号</th><th ${stl()}>摘要</th><th ${stl('text-align:right;width:120px')}>金额</th></tr>`
              const ub = result?.unmatched_book || []
              const ubk = result?.unmatched_bank || []
              const leftData = [
                {label:'银行已收、企业未收', bg:'#E8F5E9', items: ubk.filter((x:any)=>x.direction==='in'), getSum: (it:any) => it.counterparty + ' ' + it.summary},
                {label:'银行已付、企业未付', bg:'#FCE4EC', items: ubk.filter((x:any)=>x.direction==='out'), getSum: (it:any) => it.counterparty + ' ' + it.summary},
              ]
              const rightData = [
                {label:'企业已收、银行未收', bg:'#E8F5E9', items: ub.filter((x:any)=>x.direction==='in'), getSum: (it:any) => it.summary},
                {label:'企业已付、银行未付', bg:'#FCE4EC', items: ub.filter((x:any)=>x.direction==='out'), getSum: (it:any) => it.summary},
              ]
              const buildTable = (title: string, secs: typeof leftData) => {
                let h = `<table style="border-collapse:collapse;width:100%"><tr><td colspan="3" ${stl('text-align:center;font-weight:700;font-size:11pt;background:#D9E2F3')}>${title}</td></tr>`
                for (const s of secs) h += secHdr(s.label, s.bg) + hdr + mkRows(s.items, s.getSum)
                return h + '</table>'
              }
              const h = `<!DOCTYPE html><html><head><meta charset="UTF-8"><style>body{font-family:SimSun,serif;margin:20px}@media print{@page{size:A4 landscape;margin:8mm}}</style></head><body>
                <h2 style="text-align:center;margin:0 0 4px">银行余额调节表</h2>
                <table style="width:100%;font-size:10pt;margin-bottom:8px"><tr><td>日期：${today}</td><td style="text-align:right">单位名称：____________________</td></tr></table>
                <table style="border-collapse:collapse;width:100%"><tr>
                <td style="vertical-align:top;width:50%;padding-right:8px">${buildTable('企业日记账未达账项', leftData)}</td>
                <td style="vertical-align:top;width:50%;padding-left:8px;border-left:2px solid #333">${buildTable('银行对账单未达账项', rightData)}</td>
                </tr></table>
                <table style="width:100%;font-size:10pt;margin-top:12px"><tr><td>制表人：______________</td><td>复核人：______________</td><td style="text-align:right">制表日期：${today}</td></tr></table>
              </body></html>`
              try { const p = await save({ defaultPath: '银行余额调节表.xls', filters: [{ name: 'Excel', extensions: ['xls'] }] }); if (p) { await writeTextFile(p, h) } } catch (e) { }
            }} style={{ ...S.btn, background: T.green, color: '#fff', fontSize: 11 }}>📥 导出 Excel</button>

            {/* Matched details — pushed down after diagnosis */}
            <div style={{ flex: 1 }} />
            {(result?.matched?.length ?? 0) > 0 && (
              <div style={{ border: '1px solid #e5e7eb', borderRadius: 8, overflow: 'hidden', marginTop: 'auto' }}>
                <div style={{ background: '#f8fafc', padding: '5px 10px', fontWeight: 600, fontSize: 10 }}>已匹配明细 ({result.matched.length}组，预览前50组)</div>
                <div style={{ padding: '4px 8px', fontSize: 8, maxHeight: 120, overflowY: 'auto' }}>
                  {[...result.matched].sort((a: any, b: any) => Number(b.match_type === 'cloud') - Number(a.match_type === 'cloud')).slice(0, 50).map((m: any, i: number) => (
                    <div key={i} style={{ padding: '2px 0', fontSize: 8, borderBottom: '1px solid #f1f5f9' }}>
                      <div style={{ display:'flex', justifyContent:'space-between' }}>
                        <span>{m.details} ¥{fmt(m.book_amount)}</span>
                        {m.score > 0 && <span style={{ color: m.score >= 85 ? '#16a34a' : m.score >= 70 ? '#d97706' : '#a8a29e', fontWeight: 600 }}>{m.score}分</span>}
                      </div>
                      {m.evidence && <div style={{ color: '#6366f1' }}>{m.evidence}</div>}
                    </div>
                  ))}
                </div>
              </div>
            )}
          </div>
          </Allotment.Pane>
        </Allotment>
        {/* 悬浮恢复条 — 右侧面板折叠时显示 */}
        {!isSidebarVisible && (
          <div onClick={() => setSidebarVisible(true)} title="展开诊断面板 (Ctrl+B)"
            style={{ position: 'absolute', right: 0, top: '50%', transform: 'translateY(-50%)', width: 24, height: 80, background: 'rgba(243,244,246,0.9)', border: '1px solid #E5E7EB', borderRight: 'none', borderRadius: '8px 0 0 8px', display: 'flex', alignItems: 'center', justifyContent: 'center', cursor: 'pointer', zIndex: 50, backdropFilter: 'blur(4px)' }}>
            <span style={{ fontSize: 16, color: T.t3, transform: 'rotate(180deg)' }}>⟩</span>
          </div>
        )}
        </div>
      )}
    </div>
    <AISettingsPanel open={aiSettingsOpen} onClose={() => setAiSettingsOpen(false)} />
    <AILogsPanel open={aiLogsOpen} onClose={() => setAiLogsOpen(false)} />
    {formatHelp && <AiFormatAssistant file={formatHelp.file} side={formatHelp.side} onClose={() => setFormatHelp(null)} onApplied={async () => { if (formatHelp.side === 'bank') await chooseBank(formatHelp.file); else setError('') }} />}
    </ErrorBoundary>
  )
}
