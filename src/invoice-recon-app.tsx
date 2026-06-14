import React, { useState, useEffect, useCallback, useMemo } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import {
  BarChart, Bar, XAxis, YAxis, CartesianGrid, Tooltip, ResponsiveContainer,
  PieChart, Pie, Cell, LineChart, Line, Legend
} from 'recharts'

// ═══════════════════════════════════════════ Types ═══

interface Invoice {
  id?: number; date: string; invoice_no: string; counterparty: string;
  summary: string; amount: number; direction: string; category: string;
  status: string; matched: boolean;
}
interface BankTxn {
  id?: number; date: string; amount: number; direction: string;
  counterparty: string; summary: string; matched: boolean;
}
interface MatchResult {
  invoice_id: number; bank_txn_id: number; invoice_date: string; bank_date: string;
  invoice_no: string; invoice_summary: string; bank_summary: string;
  counterparty: string; amount: number; diff: number; match_type: string; confidence: number;
}
interface ReconSummary {
  total_invoices: number; total_bank_txns: number; matched_count: number;
  unmatched_invoice_count: number; unmatched_bank_count: number;
  match_rate: number; invoice_match_rate: number; bank_match_rate: number;
  total_invoice_amount: number; total_matched_amount: number;
}
interface InvoiceStat { month: string; count: number; total_amount: number; tax_amount: number; }
interface ARAgingItem {
  counterparty: string; invoice_no: string; date: string; amount: number;
  days_outstanding: number; aging_bucket: string; summary: string;
}
interface ARAgingSummary { bucket: string; count: number; total_amount: number; }
interface CpStats { counterparty: string; count: number; total: number; paid: number; unpaid: number; }
interface TaxEntry { id?: number; date: string; voucher_no: string; summary: string; amount: number; counterparty: string; matched: boolean; }
interface TaxMatchResult {
  tax_entry_id: number; invoice_id: number; tax_date: string; invoice_date: string;
  voucher_no: string; invoice_no: string; tax_summary: string; invoice_summary: string;
  counterparty: string; tax_amount: number; invoice_tax: number; diff: number;
  match_type: string; confidence: number;
}
interface TaxReconSummary { total_tax_entries: number; total_invoices_with_tax: number; matched_count: number; match_rate: number; total_tax_amount: number; total_matched_tax: number; }

// ═══════════════════════════════════════════ Helpers ═══

const fmt = (n: number) => n.toLocaleString('zh-CN', { minimumFractionDigits: 2 })
const fmtDate = (d: string) => { if (!d) return ''; const parts = d.split(/[-/.]/); return parts.length >= 3 ? `${parts[0]}-${parts[1]}-${parts[2].slice(0, 2)}` : d }
const COLORS = ['#2563EB', '#059669', '#D97706', '#DC2626', '#7C3AED', '#0891B2', '#DB2777', '#65A30D']

// ═══════════════════════════════════════════ Theme ═══

const T = {
  bg: '#F8F9FA', card: '#FFFFFF', border: '#E5E7EB',
  t1: '#111827', t2: '#6B7280', t3: '#9CA3AF',
  brand: '#2563EB', green: '#059669', amber: '#D97706', red: '#DC2626',
  greenBg: '#ECFDF5', amberBg: '#FFFBEB', redBg: '#FEF2F2', blueBg: '#EFF6FF',
}
const S = {
  btn: { padding: '8px 16px', border: 'none', borderRadius: 8, fontSize: 12, fontWeight: 600, cursor: 'pointer', transition: 'all .15s', whiteSpace: 'nowrap' } as const,
  btnSm: { padding: '4px 10px', border: 'none', borderRadius: 6, fontSize: 11, fontWeight: 500, cursor: 'pointer', transition: 'all .15s' } as const,
  card: { background: T.card, borderRadius: 10, boxShadow: '0 1px 3px rgba(0,0,0,0.06)', overflow: 'hidden' } as const,
  input: { border: `1px solid ${T.border}`, borderRadius: 6, padding: '6px 10px', fontSize: 12, outline: 'none', background: '#fff', width: '100%', boxSizing: 'border-box' as const } as const,
}
const mono = { fontFamily: '"JetBrains Mono","Fira Code",monospace', fontVariantNumeric: 'tabular-nums' } as const

// ═══════════════════════════════════════════ Components ═══

function DropZone({ file, label, onFile, onError }: { file: string; label: string; onFile: (v: string) => void; onError?: (e: string) => void }) {
  const [busy, setBusy] = useState(false)
  const handleClick = async () => {
    if (busy) return; setBusy(true)
    try {
      const p = await open({ multiple: false, filters: [{ name: 'Excel/CSV', extensions: ['xlsx', 'xls', 'csv'] }] })
      if (p) onFile(Array.isArray(p) ? p[0] ?? '' : p as string)
    } catch (e: any) {
      const msg = String(e?.message ?? e)
      if (onError) onError(msg)
      console.error('[发票对账] 文件选择失败:', msg)
    } finally { setBusy(false) }
  }
  return (
    <div style={{ flex: 1 }}>
      <div style={{ fontSize: 11, fontWeight: 600, marginBottom: 3, color: T.t2 }}>{label}</div>
      <div onClick={handleClick} style={{
        border: file ? '1px solid #059669' : '1px dashed #D1D5DB', borderRadius: 6, padding: '8px 12px',
        cursor: busy ? 'wait' : 'pointer', background: file ? T.greenBg : '#fff', fontSize: 12,
        color: file ? '#065F46' : T.t3, transition: 'all .15s', opacity: busy ? 0.6 : 1, wordBreak: 'break-all'
      }}>
        {file ? file.split(/[/\\]/).pop() : busy ? '选择文件中...' : `点击选择 ${label}`}
      </div>
    </div>
  )
}

function StatCard({ label, value, color, sub }: { label: string; value: string; color: string; sub?: string }) {
  return (
    <div style={{ ...S.card, padding: '16px 20px', flex: 1 }}>
      <div style={{ fontSize: 11, color: T.t3, marginBottom: 4, fontWeight: 500 }}>{label}</div>
      <div style={{ fontSize: 22, fontWeight: 700, color, ...mono }}>{value}</div>
      {sub && <div style={{ fontSize: 10, color: T.t3, marginTop: 2 }}>{sub}</div>}
    </div>
  )
}

function DataTable({ columns, data, rowKey, maxH }: {
  columns: { key: string; label: string; width?: number; align?: 'left' | 'right' | 'center'; render?: (v: any, row: any) => React.ReactNode }[];
  data: any[]; rowKey: (row: any, i: number) => string | number; maxH?: number;
}) {
  return (
    <div style={{ overflow: 'auto', maxHeight: maxH || 'none', borderRadius: 8, border: `1px solid ${T.border}` }}>
      <table style={{ width: '100%', fontSize: 12, borderCollapse: 'collapse' }}>
        <thead>
          <tr style={{ background: '#F9FAFB', position: 'sticky', top: 0, zIndex: 1 }}>
            {columns.map(c => (
              <th key={c.key} style={{
                textAlign: c.align || 'left', padding: '8px 12px', fontSize: 11, fontWeight: 600,
                color: T.t2, borderBottom: `1px solid ${T.border}`, width: c.width, whiteSpace: 'nowrap'
              }}>{c.label}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {data.map((row, i) => (
            <tr key={rowKey(row, i)} style={{ borderBottom: `1px solid ${T.border}`, background: i % 2 === 0 ? '#fff' : '#FAFAFA' }}>
              {columns.map(c => (
                <td key={c.key} style={{
                  textAlign: c.align || 'left', padding: '6px 12px', fontSize: 11, color: T.t1,
                  width: c.width, ...mono
                }}>
                  {c.render ? c.render(row[c.key], row) : (row[c.key] ?? '')}
                </td>
              ))}
            </tr>
          ))}
          {data.length === 0 && (
            <tr><td colSpan={columns.length} style={{ textAlign: 'center', padding: 24, color: T.t3, fontSize: 12 }}>暂无数据</td></tr>
          )}
        </tbody>
      </table>
    </div>
  )
}

// ═══════════════════════════════════════════ Main App ═══

type Tab = 'import-inv' | 'import-bank' | 'recon' | 'tax' | 'stats' | 'ar'

export default function App() {
  const [tab, setTab] = useState<Tab>('import-inv')
  const [fileA, setFileA] = useState('')
  const [fileB, setFileB] = useState('')
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const [success, setSuccess] = useState('')

  const [invoices, setInvoices] = useState<Invoice[]>([])
  const [bankTxns, setBankTxns] = useState<BankTxn[]>([])
  const [matches, setMatches] = useState<MatchResult[]>([])
  const [reconSummary, setReconSummary] = useState<ReconSummary | null>(null)
  const [invStats, setInvStats] = useState<InvoiceStat[]>([])
  const [arItems, setArItems] = useState<ARAgingItem[]>([])
  const [arSummary, setArSummary] = useState<ARAgingSummary[]>([])
  const [cpStats, setCpStats] = useState<CpStats[]>([])
  const [invStatusFilter, setInvStatusFilter] = useState('all')

  // Tax recon state
  const [taxFile, setTaxFile] = useState('')
  const [taxEntries, setTaxEntries] = useState<TaxEntry[]>([])
  const [taxMatches, setTaxMatches] = useState<TaxMatchResult[]>([])
  const [taxSummary, setTaxSummary] = useState<TaxReconSummary | null>(null)
  const [fileC, setFileC] = useState('')

  const toast = (msg: string) => { setSuccess(msg); setTimeout(() => setSuccess(''), 4000) }
  const showErr = (msg: string) => { setError(msg) }
  const dismissErr = () => setError('')

  // Init DB on mount
  useEffect(() => { invoke('init_invoice_db').catch(e => console.error('DB init:', e)) }, [])

  // Load data for current tab
  const loadInvoices = useCallback(async () => {
    try { setInvoices(await invoke('get_all_invoices', { statusFilter: invStatusFilter })) } catch (e) { console.error(e) }
  }, [invStatusFilter])
  const loadBankTxns = useCallback(async () => {
    try { setBankTxns(await invoke('get_all_bank_transactions')) } catch (e) { console.error(e) }
  }, [])
  const loadMatches = useCallback(async () => {
    try { setMatches(await invoke('get_match_results')) } catch (e) { console.error(e) }
  }, [])
  const loadSummary = useCallback(async () => {
    try { setReconSummary(await invoke('get_recon_summary')) } catch (e) { console.error(e) }
  }, [])
  const loadStats = useCallback(async () => {
    try { setInvStats(await invoke('get_invoice_stats')) } catch (e) { console.error(e) }
  }, [])
  const loadCpStats = useCallback(async () => {
    try { setCpStats(await invoke('get_invoice_stats_by_counterparty')) } catch (e) { console.error(e) }
  }, [])
  const loadAR = useCallback(async () => {
    try { const [items, summary] = await invoke('get_ar_aging', { todayOverride: null }) as [ARAgingItem[], ARAgingSummary[]]; setArItems(items); setArSummary(summary) } catch (e) { console.error(e) }
  }, [])
  const loadTaxEntries = useCallback(async () => { try { setTaxEntries(await invoke('get_all_tax_entries')) } catch (e) { console.error(e) } }, [])
  const loadTaxMatches = useCallback(async () => { try { setTaxMatches(await invoke('get_tax_match_results')) } catch (e) { console.error(e) } }, [])
  const loadTaxSummary = useCallback(async () => { try { setTaxSummary(await invoke('get_tax_recon_summary')) } catch (e) { console.error(e) } }, [])

  useEffect(() => {
    if (tab === 'import-inv') loadInvoices()
    else if (tab === 'import-bank') loadBankTxns()
    else if (tab === 'recon') { loadSummary(); loadMatches() }
    else if (tab === 'tax') { loadTaxEntries(); loadTaxMatches(); loadTaxSummary() }
    else if (tab === 'stats') { loadStats(); loadCpStats(); loadSummary() }
    else if (tab === 'ar') { loadAR(); loadSummary() }
  }, [tab, loadInvoices, loadBankTxns, loadMatches, loadSummary, loadStats, loadCpStats, loadAR, loadTaxEntries, loadTaxMatches, loadTaxSummary])

  // Import invoice file
  const importInvoices = async () => {
    if (!fileA) { showErr('请选择发票文件'); return }
    setLoading(true); setError('')
    try {
      const parsed: Invoice[] = await invoke('parse_invoice_file', { fp: fileA })
      if (!parsed || !parsed.length) { showErr('未解析到有效发票数据，请确认文件格式符合电子税务局导出格式'); return }
      const count = await invoke('import_invoices', { invoices: parsed })
      toast(`成功导入 ${count} 条发票记录`)
      setFileA(''); loadInvoices()
    } catch (e: any) {
      const msg = String(e?.message ?? e)
      showErr(`发票导入失败: ${msg}`)
      console.error('[发票对账] 导入发票错误:', msg)
    } finally {
      setLoading(false)
    }
  }

  // Import bank file
  const importBank = async () => {
    if (!fileB) { showErr('请选择银行流水文件'); return }
    setLoading(true); setError('')
    try {
      const parsed: BankTxn[] = await invoke('parse_bank_file', { fp: fileB })
      if (!parsed || !parsed.length) { showErr('未解析到有效银行流水，请确认文件为银行导出的Excel/CSV格式'); return }
      const count = await invoke('import_bank_transactions', { txns: parsed })
      toast(`成功导入 ${count} 条银行流水`)
      setFileB(''); loadBankTxns()
    } catch (e: any) {
      const msg = String(e?.message ?? e)
      showErr(`银行导入失败: ${msg}`)
      console.error('[发票对账] 导入银行流水错误:', msg)
    } finally {
      setLoading(false)
    }
  }

  // Run reconciliation
  const runRecon = async () => {
    setLoading(true); setError('')
    try {
      const data = await invoke('run_invoice_recon') as { matches: MatchResult[]; summary: ReconSummary }
      setMatches(data.matches); setReconSummary(data.summary)
      toast(`对账完成：匹配 ${data.summary.matched_count} 笔，匹配率 ${data.summary.match_rate}%`)
      loadInvoices(); loadBankTxns()
    } catch (e: any) { showErr(String(e)) }
    setLoading(false)
  }

  // ── Tax Recon Handlers ──
  const importTax = async () => {
    if (!taxFile) { showErr('请选择用友科目余额表文件'); return }
    setLoading(true); setError('')
    try { const parsed: TaxEntry[] = await invoke('parse_tax_file', { fp: taxFile }); if (!parsed?.length) { showErr('未解析到销项税额数据'); return }
      const count = await invoke('import_tax_entries', { entries: parsed }); toast(`成功导入 ${count} 条销项税额`); setTaxFile(''); loadTaxEntries()
    } catch (e: any) { showErr(String(e)) } finally { setLoading(false) }
  }

  const runTaxRecon = async () => {
    setLoading(true); setError('')
    try { const data = await invoke('run_tax_recon') as { matches: TaxMatchResult[]; unmatched_tax: TaxEntry[]; unmatched_invoices: Invoice[]; summary: TaxReconSummary }
      setTaxMatches(data.matches); setTaxSummary(data.summary); toast(`税务对账完成：匹配 ${data.summary.matched_count} 笔`); loadTaxEntries(); loadInvoices()
    } catch (e: any) { showErr(String(e)) } finally { setLoading(false) }
  }

  const exportTaxMatches = () => {
    exportTable('税务核销匹配表', ['用友日期','发票日期','凭证号','发票号','用友摘要','发票摘要','税额','发票税额','差额','匹配类型'],
      taxMatches.map(m => [m.tax_date, m.invoice_date, m.voucher_no, m.invoice_no, m.tax_summary, m.invoice_summary, fmt(m.tax_amount), fmt(m.invoice_tax), fmt(m.diff), m.match_type]))
  }

  // Clear all
  const clearAll = async () => {
    try { await invoke('clear_all_data'); await invoke('clear_tax_data'); setInvoices([]); setBankTxns([]); setMatches([]); setReconSummary(null); setTaxEntries([]); setTaxMatches([]); setTaxSummary(null); toast('数据已清空') } catch (e: any) { showErr(String(e)) }
  }

  // Delete invoice
  const deleteInv = async (id: number) => {
    try { await invoke('delete_invoice', { id }); loadInvoices() } catch (e: any) { showErr(String(e)) }
  }

  // Export to Excel (HTML table format)
  const exportTable = (title: string, columns: string[], rows: string[][]) => {
    const thead = `<tr>${columns.map(c => `<th style="border:1px solid #999;padding:4px 8px;font-size:10pt;background:#E5E7EB">${c}</th>`).join('')}</tr>`
    const tbody = rows.map(r => `<tr>${r.map(c => `<td style="border:1px solid #999;padding:3px 8px;font-size:10pt">${c}</td>`).join('')}</tr>`).join('')
    const html = `<!DOCTYPE html><html><head><meta charset="UTF-8"><style>body{font-family:SimSun,sans-serif;margin:16px}table{border-collapse:collapse;width:100%}</style></head><body><h3 style="text-align:center;margin:8px 0">${title}</h3><p style="font-size:10pt;color:#666;text-align:center">${new Date().toLocaleDateString('zh-CN')}</p><table>${thead}${tbody}</table></body></html>`
    const blob = new Blob([html], { type: 'application/vnd.ms-excel' })
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a'); a.href = url; a.download = `${title}.xls`; a.click()
    URL.revokeObjectURL(url)
  }

  // Export helpers for each tab
  const exportInvoices = () => {
    exportTable('发票明细表', ['日期', '发票号', '对方单位', '摘要', '金额', '状态'],
      invoices.map(i => [i.date, i.invoice_no, i.counterparty, i.summary, fmt(i.amount), i.matched ? '已到账' : '未到账']))
  }
  const exportBank = () => {
    exportTable('银行流水明细表', ['日期', '金额', '方向', '对方', '摘要', '状态'],
      bankTxns.map(t => [t.date, fmt(t.amount), t.direction === 'in' ? '收入' : '支出', t.counterparty, t.summary, t.matched ? '已匹配' : '未匹配']))
  }
  const exportMatches = () => {
    exportTable('对账匹配明细表', ['发票日期', '银行日期', '发票号', '发票摘要', '银行摘要', '对方', '金额', '差额', '匹配类型'],
      matches.map(m => [m.invoice_date, m.bank_date, m.invoice_no, m.invoice_summary, m.bank_summary, m.counterparty, fmt(m.amount), fmt(m.diff), m.match_type]))
  }
  const exportAR = () => {
    exportTable('应收账款账龄分析表', ['对方单位', '发票号', '开票日期', '金额', '逾期天数', '账龄区间', '摘要'],
      arItems.map(a => [a.counterparty, a.invoice_no, a.date, fmt(a.amount), String(a.days_outstanding), a.aging_bucket, a.summary]))
  }
  const exportStats = () => {
    exportTable('发票统计表', ['月份', '发票数量', '总金额'],
      invStats.map(s => [s.month, String(s.count), fmt(s.total_amount)]))
  }
  const exportCpStats = () => {
    exportTable('客户发票汇总表', ['对方单位', '发票数', '总金额', '已到账', '未到账'],
      cpStats.map(s => [s.counterparty, String(s.count), fmt(s.total), fmt(s.paid), fmt(s.unpaid)]))
  }

  // Chart data for stats tab
  const invChartData = useMemo(() => invStats.map(s => ({ month: s.month?.slice(5) || s.month, '开票金额': s.total_amount, 数量: s.count })).reverse(), [invStats])
  const cpChartData = useMemo(() => cpStats.slice(0, 10).map(s => ({ name: s.counterparty?.length > 8 ? s.counterparty.slice(0, 8) + '...' : s.counterparty, 已到账: s.paid, 未到账: s.unpaid })), [cpStats])
  const arPieData = useMemo(() => arSummary.map(s => ({ name: s.bucket, value: s.total_amount })), [arSummary])

  // ═══════════════════════════ RENDER ═══════════════════

  const tabDefs: { key: Tab; label: string; icon: string }[] = [
    { key: 'import-inv', label: '发票导入', icon: '📄' },
    { key: 'import-bank', label: '银行导入', icon: '🏦' },
    { key: 'recon', label: '对账结果', icon: '🔗' },
    { key: 'tax', label: '税务核销', icon: '🧾' },
    { key: 'stats', label: '开票统计', icon: '📊' },
    { key: 'ar', label: '应收统计', icon: '💰' },
  ]

  return (
    <div style={{ display: 'flex', flexDirection: 'column', height: '100vh', fontFamily: '-apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif', background: T.bg, color: T.t1 }}>
      {/* ── Header ── */}
      <div style={{ background: T.card, flexShrink: 0, borderBottom: `1px solid ${T.border}`, padding: '8px 20px', display: 'flex', alignItems: 'center', gap: 12 }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexShrink: 0 }}>
          <div style={{ width: 28, height: 28, borderRadius: 7, background: 'linear-gradient(135deg, #2563EB, #7C3AED)', display: 'flex', alignItems: 'center', justifyContent: 'center', fontSize: 13, fontWeight: 700, color: '#fff' }}>票</div>
          <div>
            <span style={{ fontWeight: 650, fontSize: 14 }}>发票对账工具</span>
            <span style={{ fontSize: 10, color: T.t3, marginLeft: 8 }}>导入·对账·统计·管理报表</span>
          </div>
        </div>
        <div style={{ flex: 1 }} />
        {reconSummary && (
          <div style={{ display: 'flex', gap: 12, fontSize: 11, color: T.t2 }}>
            <span>发票：<b style={{ color: T.t1 }}>{reconSummary.total_invoices}</b> 笔</span>
            <span>流水：<b style={{ color: T.t1 }}>{reconSummary.total_bank_txns}</b> 笔</span>
            <span>已匹配：<b style={{ color: T.green }}>{reconSummary.matched_count}</b> 笔</span>
            <span>匹配率：<b style={{ color: T.brand }}>{reconSummary.match_rate}%</b></span>
          </div>
        )}
      </div>

      {/* ── Tabs ── */}
      <div style={{ display: 'flex', gap: 0, background: T.card, borderBottom: `1px solid ${T.border}`, padding: '0 20px', flexShrink: 0 }}>
        {tabDefs.map(t => (
          <button key={t.key} onClick={() => setTab(t.key)} style={{
            ...S.btnSm, background: 'transparent', borderRadius: 0, padding: '10px 16px',
            color: tab === t.key ? T.brand : T.t2, fontWeight: tab === t.key ? 600 : 400,
            borderBottom: tab === t.key ? `2px solid ${T.brand}` : '2px solid transparent',
            cursor: 'pointer', fontSize: 12
          }}>{t.icon} {t.label}</button>
        ))}
        <div style={{ flex: 1 }} />
        <button onClick={clearAll} style={{ ...S.btnSm, background: 'transparent', color: T.red, fontSize: 11, marginLeft: 'auto' }}>🗑 清空数据</button>
      </div>

      {/* ── Content ── */}
      <div style={{ flex: 1, overflow: 'auto', padding: 16 }}>
        {/* Toast */}
        {success && <div style={{ marginBottom: 10, padding: '10px 16px', background: T.greenBg, border: '1px solid #A7F3D0', borderRadius: 6, fontSize: 12, color: '#065F46', display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}><span>✅ {success}</span><button onClick={() => setSuccess('')} style={{ background: 'none', border: 'none', cursor: 'pointer', fontSize: 14, color: '#065F46' }}>✕</button></div>}
        {error && <div style={{ marginBottom: 10, padding: '10px 16px', background: T.redBg, border: '1px solid #FCA5A5', borderRadius: 6, fontSize: 12, color: T.red, display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', gap: 12 }}>
          <span style={{ flex: 1, whiteSpace: 'pre-wrap', wordBreak: 'break-all' }}>❌ {error}</span>
          <button onClick={dismissErr} style={{ background: 'none', border: 'none', cursor: 'pointer', fontSize: 14, color: T.red, flexShrink: 0, marginTop: 1 }}>✕</button>
        </div>}

        {/* ═══ TAB: 发票导入 ═══ */}
        {tab === 'import-inv' && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            <div style={{ display: 'flex', gap: 12, alignItems: 'flex-end' }}>
              <DropZone file={fileA} label="发票明细文件 (Excel/CSV)" onFile={setFileA} onError={showErr} />
              <button onClick={importInvoices} disabled={loading || !fileA} style={{
                ...S.btn, background: loading ? '#D1D5DB' : T.brand, color: '#fff',
                cursor: loading ? 'not-allowed' : 'pointer'
              }}>{loading ? '导入中...' : '导入发票'}</button>
              {invoices.length > 0 && <button onClick={exportInvoices} style={{ ...S.btn, background: T.green, color: '#fff' }}>📥 导出Excel</button>}
            </div>
            <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
              <span style={{ fontSize: 11, color: T.t2 }}>筛选状态：</span>
              {['all', 'unpaid', 'paid'].map(s => (
                <button key={s} onClick={() => setInvStatusFilter(s)} style={{
                  ...S.btnSm, background: invStatusFilter === s ? T.brand : '#F3F4F6',
                  color: invStatusFilter === s ? '#fff' : T.t2
                }}>{s === 'all' ? '全部' : s === 'unpaid' ? '未到账' : '已到账'}</button>
              ))}
              <span style={{ fontSize: 11, color: T.t3, marginLeft: 'auto' }}>共 {invoices.length} 条</span>
            </div>
            <DataTable
              columns={[
                { key: 'date', label: '日期', width: 100, render: (v: string) => fmtDate(v) },
                { key: 'invoice_no', label: '发票号', width: 100 },
                { key: 'counterparty', label: '对方单位', width: 140 },
                { key: 'summary', label: '摘要', render: (v: string) => <span style={{ maxWidth: 200, display: 'inline-block', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={v}>{v}</span> },
                { key: 'amount', label: '金额', width: 100, align: 'right', render: (v: number) => <span style={{ fontWeight: 600 }}>¥{fmt(v)}</span> },
                { key: 'status', label: '状态', width: 80, align: 'center', render: (_: any, row: Invoice) => (
                  <span style={{ padding: '2px 8px', borderRadius: 9999, fontSize: 10, fontWeight: 500,
                    background: row.matched ? T.greenBg : T.amberBg, color: row.matched ? T.green : T.amber }}>
                    {row.matched ? '已到账' : '未到账'}
                  </span>
                )},
                { key: 'id', label: '操作', width: 60, align: 'center', render: (v: number) => (
                  <button onClick={() => deleteInv(v)} style={{ ...S.btnSm, background: '#FEE2E2', color: T.red, fontSize: 10 }}>删除</button>
                )},
              ]}
              data={invoices}
              rowKey={(r) => r.id ?? Math.random()}
              maxH={500}
            />
            <div style={{ fontSize: 11, color: T.t3, lineHeight: 1.6 }}>
              支持格式：Excel (.xlsx/.xls) 或 CSV。列名需包含：<b>日期、发票号、对方单位、摘要、金额</b>（或"借方/贷方"格式）。
            </div>
          </div>
        )}

        {/* ═══ TAB: 银行导入 ═══ */}
        {tab === 'import-bank' && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            <div style={{ display: 'flex', gap: 12, alignItems: 'flex-end' }}>
              <DropZone file={fileB} label="银行流水文件 (Excel/CSV)" onFile={setFileB} onError={showErr} />
              <button onClick={importBank} disabled={loading || !fileB} style={{
                ...S.btn, background: loading ? '#D1D5DB' : T.brand, color: '#fff',
                cursor: loading ? 'not-allowed' : 'pointer'
              }}>{loading ? '导入中...' : '导入流水'}</button>
              {bankTxns.length > 0 && <button onClick={exportBank} style={{ ...S.btn, background: T.green, color: '#fff' }}>📥 导出Excel</button>}
            </div>
            <div style={{ fontSize: 11, color: T.t3 }}>共 {bankTxns.length} 条</div>
            <DataTable
              columns={[
                { key: 'date', label: '日期', width: 100, render: (v: string) => fmtDate(v) },
                { key: 'amount', label: '金额', width: 100, align: 'right', render: (v: number) => <span style={{ fontWeight: 600 }}>¥{fmt(v)}</span> },
                { key: 'direction', label: '方向', width: 60, align: 'center', render: (v: string) => (
                  <span style={{ color: v === 'in' ? T.green : T.red, fontWeight: 600 }}>{v === 'in' ? '收' : '付'}</span>
                )},
                { key: 'counterparty', label: '对方', width: 140 },
                { key: 'summary', label: '摘要', render: (v: string) => <span style={{ maxWidth: 250, display: 'inline-block', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={v}>{v}</span> },
                { key: 'matched', label: '状态', width: 80, align: 'center', render: (v: boolean) => (
                  <span style={{ padding: '2px 8px', borderRadius: 9999, fontSize: 10, fontWeight: 500,
                    background: v ? T.greenBg : '#F3F4F6', color: v ? T.green : T.t3 }}>
                    {v ? '已匹配' : '未匹配'}
                  </span>
                )},
              ]}
              data={bankTxns}
              rowKey={(r) => r.id ?? Math.random()}
              maxH={500}
            />
          </div>
        )}

        {/* ═══ TAB: 对账结果 ═══ */}
        {tab === 'recon' && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            <div style={{ display: 'flex', gap: 12, alignItems: 'center' }}>
              <button onClick={runRecon} disabled={loading} style={{
                ...S.btn, background: loading ? '#D1D5DB' : '#7C3AED', color: '#fff',
                cursor: loading ? 'not-allowed' : 'pointer', fontSize: 14, padding: '10px 28px'
              }}>{loading ? '对账中...' : '🔗 开始自动对账'}</button>
              {matches.length > 0 && <button onClick={exportMatches} style={{ ...S.btn, background: T.green, color: '#fff' }}>📥 导出对账结果</button>}
              <span style={{ fontSize: 11, color: T.t3 }}>将发票与银行流水自动匹配，支持金额容差±0.5、日期±3天、跨期±30天</span>
            </div>
            {reconSummary && (
              <div style={{ display: 'flex', gap: 12 }}>
                <StatCard label="发票总数" value={String(reconSummary.total_invoices)} color={T.brand} sub={`总额 ¥${fmt(reconSummary.total_invoice_amount)}`} />
                <StatCard label="已匹配" value={String(reconSummary.matched_count)} color={T.green} sub={`到账金额 ¥${fmt(reconSummary.total_matched_amount)}`} />
                <StatCard label="未到账发票" value={String(reconSummary.unmatched_invoice_count)} color={T.amber} />
                <StatCard label="未匹配银行流水" value={String(reconSummary.unmatched_bank_count)} color={T.red} />
                <StatCard label="发票匹配率" value={`${reconSummary.invoice_match_rate}%`} color={reconSummary.invoice_match_rate >= 80 ? T.green : T.amber} />
                <StatCard label="银行匹配率" value={`${reconSummary.bank_match_rate}%`} color={reconSummary.bank_match_rate >= 80 ? T.green : T.amber} />
              </div>
            )}
            {matches.length > 0 && (
              <DataTable
                columns={[
                  { key: 'invoice_date', label: '发票日期', width: 90, render: (v: string) => fmtDate(v) },
                  { key: 'bank_date', label: '银行日期', width: 90, render: (v: string) => fmtDate(v) },
                  { key: 'invoice_no', label: '发票号', width: 90 },
                  { key: 'invoice_summary', label: '发票摘要', render: (v: string) => <span style={{ maxWidth: 160, display: 'inline-block', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={v}>{v}</span> },
                  { key: 'bank_summary', label: '银行摘要', render: (v: string) => <span style={{ maxWidth: 160, display: 'inline-block', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={v}>{v}</span> },
                  { key: 'counterparty', label: '对方', width: 120 },
                  { key: 'amount', label: '金额', width: 100, align: 'right', render: (v: number) => <span style={{ fontWeight: 600 }}>¥{fmt(v)}</span> },
                  { key: 'diff', label: '差额', width: 80, align: 'right', render: (v: number) => <span style={{ color: v > 0.01 ? T.amber : T.green, fontWeight: 600 }}>¥{fmt(v)}</span> },
                  { key: 'match_type', label: '匹配类型', width: 100, align: 'center', render: (v: string) => (
                    <span style={{ padding: '2px 6px', borderRadius: 4, fontSize: 10,
                      background: v === '精确匹配' ? T.greenBg : v === '容差匹配' ? T.blueBg : v === '唯一金额匹配' ? T.amberBg : '#F3F4F6',
                      color: v === '精确匹配' ? T.green : v === '容差匹配' ? T.brand : v === '唯一金额匹配' ? T.amber : T.t2 }}>
                      {v}
                    </span>
                  )},
                ]}
                data={matches}
                rowKey={(r) => `${r.invoice_id}-${r.bank_txn_id}`}
                maxH={450}
              />
            )}
            {!reconSummary && <div style={{ textAlign: 'center', padding: 60, color: T.t3, fontSize: 13 }}>请先导入发票和银行流水，然后点击"开始自动对账"</div>}
          </div>
        )}

        {/* ═══ TAB: 税务核销 ═══ */}
        {tab === 'tax' && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            {/* Import area */}
            <div style={{ display: 'flex', gap: 12, alignItems: 'flex-end' }}>
              <DropZone file={taxFile} label="用友科目余额表 (Excel/CSV)" onFile={setTaxFile} onError={showErr} />
              <button onClick={importTax} disabled={loading || !taxFile} style={{
                ...S.btn, background: loading ? '#D1D5DB' : T.brand, color: '#fff', cursor: loading ? 'not-allowed' : 'pointer'
              }}>{loading ? '导入中...' : '导入税额'}</button>
              <span style={{ fontSize: 11, color: T.t3 }}>共 {taxEntries.length} 条</span>
            </div>
            <div style={{ fontSize: 11, color: T.t3, lineHeight: 1.6 }}>
              支持格式：用友科目余额表 (月/日/凭证号/摘要/本期发生额贷方)。自动提取「应交税费-应交增值税-销项税额」贷方明细。
            </div>

            {/* Tax data table */}
            {taxEntries.length > 0 && (
              <DataTable
                columns={[
                  { key: 'date', label: '日期', width: 100, render: (v: string) => fmtDate(v) },
                  { key: 'voucher_no', label: '凭证号', width: 100 },
                  { key: 'counterparty', label: '对方单位', width: 120 },
                  { key: 'summary', label: '摘要', render: (v: string) => <span style={{ maxWidth: 200, display: 'inline-block', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={v}>{v}</span> },
                  { key: 'amount', label: '销项税额', width: 110, align: 'right', render: (v: number) => <span style={{ fontWeight: 600 }}>¥{fmt(v)}</span> },
                  { key: 'matched', label: '状态', width: 80, align: 'center', render: (v: boolean) => (
                    <span style={{ padding: '2px 8px', borderRadius: 9999, fontSize: 10, fontWeight: 500,
                      background: v ? T.greenBg : '#F3F4F6', color: v ? T.green : T.t3 }}>{v ? '已匹配' : '未匹配'}</span>
                  )},
                ]}
                data={taxEntries} rowKey={(r) => r.id ?? Math.random()} maxH={300}
              />
            )}

            {/* Recon button */}
            <div style={{ display: 'flex', gap: 12, alignItems: 'center' }}>
              <button onClick={runTaxRecon} disabled={loading} style={{
                ...S.btn, background: loading ? '#D1D5DB' : '#7C3AED', color: '#fff',
                cursor: loading ? 'not-allowed' : 'pointer', fontSize: 14, padding: '10px 28px'
              }}>{loading ? '对账中...' : '🔗 开始税务对账'}</button>
              {taxMatches.length > 0 && <button onClick={exportTaxMatches} style={{ ...S.btn, background: T.green, color: '#fff' }}>📥 导出对账结果</button>}
              <span style={{ fontSize: 11, color: T.t3 }}>将用友销项税额与发票税额自动匹配，支持精确/容差/跨期/唯一金额四级匹配</span>
            </div>

            {/* Summary cards */}
            {taxSummary && (
              <div style={{ display: 'flex', gap: 12 }}>
                <StatCard label="用友税额条目" value={String(taxSummary.total_tax_entries)} color={T.brand} sub={`总额 ¥${fmt(taxSummary.total_tax_amount)}`} />
                <StatCard label="已匹配" value={String(taxSummary.matched_count)} color={T.green} sub={`匹配税额 ¥${fmt(taxSummary.total_matched_tax)}`} />
                <StatCard label="有税发票" value={String(taxSummary.total_invoices_with_tax)} color={T.brand} />
                <StatCard label="匹配率" value={`${taxSummary.match_rate}%`} color={taxSummary.match_rate >= 80 ? T.green : T.amber} />
              </div>
            )}

            {/* Match results table */}
            {taxMatches.length > 0 && (
              <DataTable
                columns={[
                  { key: 'tax_date', label: '用友日期', width: 90, render: (v: string) => fmtDate(v) },
                  { key: 'invoice_date', label: '发票日期', width: 90, render: (v: string) => fmtDate(v) },
                  { key: 'voucher_no', label: '凭证号', width: 90 },
                  { key: 'invoice_no', label: '发票号', width: 90 },
                  { key: 'tax_summary', label: '用友摘要', render: (v: string) => <span style={{ maxWidth: 140, display: 'inline-block', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={v}>{v}</span> },
                  { key: 'counterparty', label: '对方', width: 120 },
                  { key: 'tax_amount', label: '用友税额', width: 100, align: 'right', render: (v: number) => <span style={{ fontWeight: 600 }}>¥{fmt(v)}</span> },
                  { key: 'invoice_tax', label: '发票税额', width: 100, align: 'right', render: (v: number) => <span style={{ fontWeight: 600 }}>¥{fmt(v)}</span> },
                  { key: 'diff', label: '差额', width: 80, align: 'right', render: (v: number) => <span style={{ color: v > 0.01 ? T.amber : T.green, fontWeight: 600 }}>¥{fmt(v)}</span> },
                  { key: 'match_type', label: '匹配类型', width: 100, align: 'center', render: (v: string) => (
                    <span style={{ padding: '2px 6px', borderRadius: 4, fontSize: 10,
                      background: v === '精确匹配' ? T.greenBg : v === '容差匹配' ? T.blueBg : v === '唯一金额匹配' ? T.amberBg : '#F3F4F6',
                      color: v === '精确匹配' ? T.green : v === '容差匹配' ? T.brand : v === '唯一金额匹配' ? T.amber : T.t2 }}>{v}</span>
                  )},
                ]}
                data={taxMatches} rowKey={(r) => `${r.tax_entry_id}-${r.invoice_id}`} maxH={400}
              />
            )}
            {taxEntries.length === 0 && <div style={{ textAlign: 'center', padding: 60, color: T.t3, fontSize: 13 }}>请先导入用友科目余额表（应交税费-应交增值税-销项税额），再导入发票文件</div>}
            {taxEntries.length > 0 && taxMatches.length === 0 && !loading && <div style={{ textAlign: 'center', padding: 40, color: T.t3, fontSize: 13 }}>已导入 {taxEntries.length} 条税额明细，点击「开始税务对账」进行匹配</div>}
          </div>
        )}

        {/* ═══ TAB: 开票统计 ═══ */}
        {tab === 'stats' && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 16 }}>
            {/* Charts row */}
            <div style={{ display: 'flex', gap: 16 }}>
              <div style={{ ...S.card, padding: 16, flex: 1 }}>
                <div style={{ fontSize: 13, fontWeight: 600, marginBottom: 12, color: T.t1 }}>月度开票金额趋势</div>
                <ResponsiveContainer width="100%" height={260}>
                  <BarChart data={invChartData}>
                    <CartesianGrid strokeDasharray="3 3" stroke="#F3F4F6" />
                    <XAxis dataKey="month" fontSize={11} stroke={T.t3} />
                    <YAxis fontSize={11} stroke={T.t3} />
                    <Tooltip formatter={(v: number) => `¥${fmt(v)}`} />
                    <Bar dataKey="开票金额" fill={T.brand} radius={[4, 4, 0, 0]} />
                  </BarChart>
                </ResponsiveContainer>
              </div>
              <div style={{ ...S.card, padding: 16, flex: 1 }}>
                <div style={{ fontSize: 13, fontWeight: 600, marginBottom: 12, color: T.t1 }}>应收账款账龄分布</div>
                {arPieData.length > 0 ? (
                  <ResponsiveContainer width="100%" height={260}>
                    <PieChart>
                      <Pie data={arPieData} dataKey="value" nameKey="name" cx="50%" cy="50%" outerRadius={90} label={({ name, value }) => `${name} ¥${fmt(value)}`}>
                        {arPieData.map((_, i) => <Cell key={i} fill={COLORS[i % COLORS.length]} />)}
                      </Pie>
                      <Tooltip formatter={(v: number) => `¥${fmt(v)}`} />
                    </PieChart>
                  </ResponsiveContainer>
                ) : <div style={{ textAlign: 'center', padding: 80, color: T.t3 }}>暂无应收数据</div>}
              </div>
            </div>

            {/* Client summary chart */}
            {cpChartData.length > 0 && (
              <div style={{ ...S.card, padding: 16 }}>
                <div style={{ fontSize: 13, fontWeight: 600, marginBottom: 12, color: T.t1 }}>客户发票汇总 (Top 10)</div>
                <ResponsiveContainer width="100%" height={250}>
                  <BarChart data={cpChartData} layout="vertical">
                    <CartesianGrid strokeDasharray="3 3" stroke="#F3F4F6" />
                    <XAxis type="number" fontSize={11} stroke={T.t3} />
                    <YAxis type="category" dataKey="name" width={80} fontSize={11} stroke={T.t3} />
                    <Tooltip formatter={(v: number) => `¥${fmt(v)}`} />
                    <Legend />
                    <Bar dataKey="已到账" fill={T.green} stackId="a" radius={[0, 0, 0, 0]} />
                    <Bar dataKey="未到账" fill={T.amber} stackId="a" radius={[4, 4, 0, 0]} />
                  </BarChart>
                </ResponsiveContainer>
              </div>
            )}

            {/* Monthly stats table */}
            <div style={{ display: 'flex', gap: 12, alignItems: 'center' }}>
              <span style={{ fontWeight: 600, fontSize: 13 }}>月度开票统计表</span>
              <button onClick={exportStats} style={{ ...S.btnSm, background: T.green, color: '#fff' }}>📥 导出Excel</button>
            </div>
            <DataTable
              columns={[
                { key: 'month', label: '月份', width: 100 },
                { key: 'count', label: '发票数量', width: 100, align: 'right' },
                { key: 'total_amount', label: '开票总额', width: 140, align: 'right', render: (v: number) => <span style={{ fontWeight: 600 }}>¥{fmt(v)}</span> },
                { key: 'avg', label: '均值', width: 120, align: 'right', render: (_: any, row: InvoiceStat) => <span>¥{fmt(row.count > 0 ? row.total_amount / row.count : 0)}</span> },
              ]}
              data={invStats}
              rowKey={(r) => r.month}
              maxH={300}
            />

            {/* Client stats table */}
            <div style={{ display: 'flex', gap: 12, alignItems: 'center' }}>
              <span style={{ fontWeight: 600, fontSize: 13 }}>客户发票汇总表</span>
              <button onClick={exportCpStats} style={{ ...S.btnSm, background: T.green, color: '#fff' }}>📥 导出Excel</button>
            </div>
            <DataTable
              columns={[
                { key: 'counterparty', label: '对方单位', width: 160 },
                { key: 'count', label: '发票数', width: 80, align: 'right' },
                { key: 'total', label: '总金额', width: 120, align: 'right', render: (v: number) => <span style={{ fontWeight: 600 }}>¥{fmt(v)}</span> },
                { key: 'paid', label: '已到账', width: 120, align: 'right', render: (v: number) => <span style={{ color: T.green, fontWeight: 600 }}>¥{fmt(v)}</span> },
                { key: 'unpaid', label: '未到账', width: 120, align: 'right', render: (v: number) => <span style={{ color: v > 0 ? T.amber : T.t3, fontWeight: 600 }}>¥{fmt(v)}</span> },
                { key: 'rate', label: '到账率', width: 80, align: 'right', render: (_: any, row: CpStats) => (
                  <span style={{ color: row.total > 0 && row.paid / row.total >= 0.8 ? T.green : T.amber, fontWeight: 600 }}>
                    {row.total > 0 ? (row.paid / row.total * 100).toFixed(0) + '%' : '-'}
                  </span>
                )},
              ]}
              data={cpStats}
              rowKey={(r) => r.counterparty}
              maxH={300}
            />
          </div>
        )}

        {/* ═══ TAB: 应收统计 ═══ */}
        {tab === 'ar' && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 16 }}>
            {/* AR Summary cards */}
            {arSummary.length > 0 && (
              <>
                <div style={{ display: 'flex', gap: 12 }}>
                  {arSummary.map(s => (
                    <StatCard key={s.bucket} label={s.bucket} value={`${s.count} 笔`} color={
                      s.bucket === '0-30天' ? T.green : s.bucket === '31-60天' ? T.brand : s.bucket === '61-90天' ? T.amber : T.red
                    } sub={`¥${fmt(s.total_amount)}`} />
                  ))}
                </div>
                {/* AR Aging chart */}
                <div style={{ ...S.card, padding: 16 }}>
                  <div style={{ fontSize: 13, fontWeight: 600, marginBottom: 12 }}>应收账款账龄结构</div>
                  <ResponsiveContainer width="100%" height={250}>
                    <BarChart data={arSummary.map(s => ({ name: s.bucket, 金额: s.total_amount, 笔数: s.count }))}>
                      <CartesianGrid strokeDasharray="3 3" stroke="#F3F4F6" />
                      <XAxis dataKey="name" fontSize={11} stroke={T.t3} />
                      <YAxis fontSize={11} stroke={T.t3} />
                      <Tooltip formatter={(v: number, name: string) => name === '金额' ? `¥${fmt(v)}` : v} />
                      <Legend />
                      <Bar dataKey="金额" fill={T.brand} radius={[4, 4, 0, 0]} />
                    </BarChart>
                  </ResponsiveContainer>
                </div>
              </>
            )}

            {/* AR Detail table */}
            <div style={{ display: 'flex', gap: 12, alignItems: 'center' }}>
              <span style={{ fontWeight: 600, fontSize: 13 }}>应收账款明细表（未到账发票）</span>
              <button onClick={exportAR} style={{ ...S.btnSm, background: T.green, color: '#fff' }}>📥 导出Excel</button>
              <span style={{ fontSize: 11, color: T.t3, marginLeft: 'auto' }}>
                未到账合计：<b style={{ color: T.red }}>¥{fmt(arItems.reduce((s, a) => s + a.amount, 0))}</b>（{arItems.length} 笔）
              </span>
            </div>
            <DataTable
              columns={[
                { key: 'counterparty', label: '对方单位', width: 140 },
                { key: 'invoice_no', label: '发票号', width: 100 },
                { key: 'date', label: '开票日期', width: 100, render: (v: string) => fmtDate(v) },
                { key: 'amount', label: '金额', width: 110, align: 'right', render: (v: number) => <span style={{ fontWeight: 600 }}>¥{fmt(v)}</span> },
                { key: 'days_outstanding', label: '逾期天数', width: 80, align: 'right', render: (v: number) => (
                  <span style={{ color: v <= 30 ? T.green : v <= 60 ? T.brand : v <= 90 ? T.amber : T.red, fontWeight: 600 }}>{v}天</span>
                )},
                { key: 'aging_bucket', label: '账龄区间', width: 90, align: 'center', render: (v: string) => (
                  <span style={{ padding: '2px 6px', borderRadius: 4, fontSize: 10, fontWeight: 500,
                    background: v === '0-30天' ? T.greenBg : v === '31-60天' ? T.blueBg : v === '61-90天' ? T.amberBg : T.redBg,
                    color: v === '0-30天' ? T.green : v === '31-60天' ? T.brand : v === '61-90天' ? T.amber : T.red }}>
                    {v}
                  </span>
                )},
                { key: 'summary', label: '摘要', render: (v: string) => <span style={{ maxWidth: 200, display: 'inline-block', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={v}>{v}</span> },
              ]}
              data={arItems}
              rowKey={(r, i) => `${r.invoice_no}-${i}`}
              maxH={450}
            />
            {arItems.length === 0 && <div style={{ textAlign: 'center', padding: 60, color: T.t3, fontSize: 13 }}>暂无未到账发票，请先导入发票数据并完成对账</div>}
          </div>
        )}
      </div>
    </div>
  )
}
