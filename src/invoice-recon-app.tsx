import React, { useState, useEffect, useCallback, useMemo, useRef } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import InvoiceJointReview from './components/invoice-joint-review'
import { FINANCE_COLORS } from './finance-theme'
import {
  BarChart, Bar, XAxis, YAxis, CartesianGrid, Tooltip, ResponsiveContainer,
  PieChart, Pie, Cell, Legend
} from 'recharts'

// ═══════════════════════════════════════════ Types ═══

interface Invoice {
  id?: number; source_batch: string; date: string; invoice_no: string; counterparty: string;
  summary: string; project_name: string; project_confirmed: boolean;
  amount: number; tax_amount: number; paid_amount: number;
  direction: string; category: string; status: string; matched: boolean;
}
interface BankTxn {
  id?: number; source_batch: string; bank_uid: string; transaction_time: string; bank_account: string;
  date: string; amount: number; direction: string;
  counterparty: string; summary: string; matched: boolean;
}
interface Project {
  id?: number; name: string; status: 'active' | 'pending' | 'inactive';
  accountant: string; contact_note: string; aliases: string; note: string; created_source: string;
}
interface IncomeAllocation { id?: number; bank_txn_id?: number; month: string; amount: number; }
interface BankImportResult {
  run_id: string; source_batch: string; total_rows: number; new_rows: number;
  duplicate_rows: number; conflict_rows: number; imported_at: string;
}
interface ReceiptLedgerItem {
  id: number; source_batch: string; bank_uid: string; date: string; transaction_time: string;
  amount: number; counterparty: string; summary: string; invoice_matched: boolean;
  project_id?: number; project_name: string; project_master_status: string;
  accountant: string; contact_note: string; project_match_source: string; project_locked: boolean;
  claim_status: string; reply_person: string; reply_at: string; reply_note: string;
  first_import_batch: string; last_seen_batch: string; allocations: IncomeAllocation[];
  allocation_total: number; allocation_diff: number; is_latest_new: boolean;
}
interface ReceiptLedgerData {
  view_mode: string; start_date: string; end_date: string; latest_run_id: string;
  items: ReceiptLedgerItem[];
  summary: {
    total_count: number; total_amount: number; project_matched_count: number;
    project_unmatched_count: number; pending_count: number; confirmed_count: number;
  };
}
interface MatchResult {
  id: number;
  invoice_id: number; bank_txn_id: number; invoice_date: string; bank_date: string;
  invoice_no: string; invoice_summary: string; bank_summary: string;
  counterparty: string; amount: number; diff: number; match_type: string; confidence: number; manual: boolean;
}
interface RedMatchResult {
  id: number; positive_invoice_id: number; red_invoice_id: number;
  positive_invoice_no: string; red_invoice_no: string; counterparty: string;
  project_name: string; amount: number; match_type: string;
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
interface TaxEntry { id?: number; source_batch: string; date: string; voucher_no: string; summary: string; amount: number; counterparty: string; matched: boolean; }
interface TaxMatchResult {
  group_id: string;
  tax_entry_id: number; invoice_id: number; tax_date: string; invoice_date: string;
  voucher_no: string; invoice_no: string; tax_summary: string; invoice_summary: string;
  counterparty: string; tax_amount: number; invoice_tax: number; diff: number;
  match_type: string; confidence: number; group_tax_total: number;
  group_invoice_total: number; tax_count: number; invoice_count: number; manual: boolean;
}
interface TaxReconSummary {
  total_tax_entries: number; total_invoices_with_tax: number; matched_count: number;
  match_rate: number; total_tax_amount: number; total_invoice_tax: number;
  total_matched_tax: number; total_diff: number;
}
interface ProjectMapping {
  id?: number; customer_name: string; project_name: string;
  customer_alias: string; remark_keyword: string;
}
interface ImportBatch {
  data_type: 'invoice' | 'bank' | 'tax'; source_batch: string;
  row_count: number; total_amount: number; imported_at: string;
}

// ═══════════════════════════════════════════ Helpers ═══

const fmt = (n: number) => n.toLocaleString('zh-CN', { minimumFractionDigits: 2 })
const fmtDate = (d: string) => { if (!d) return ''; const parts = d.split(/[-/.]/); return parts.length >= 3 ? `${parts[0]}-${parts[1]}-${parts[2].slice(0, 2)}` : d }
const COLORS = ['#2563EB', '#059669', '#D97706', '#DC2626', '#7C3AED', '#0891B2', '#DB2777', '#65A30D']
const THIRD_PARTY_PROVIDERS = ['拉卡拉', '环迅', '富友', '随行付', '收钱吧', '银联', '通联', '汇付', '易宝', '新生', '杉德', '支付宝', '微信支付']
const getThirdPartyProvider = (text: string) => THIRD_PARTY_PROVIDERS.find(provider => text.includes(provider)) ?? ''
const batchLabel = (value: string) => value.split(/[/\\]/).pop() || value
const localDate = (date = new Date()) => {
  const year = date.getFullYear()
  const month = String(date.getMonth() + 1).padStart(2, '0')
  const day = String(date.getDate()).padStart(2, '0')
  return `${year}-${month}-${day}`
}
const shiftDate = (days: number) => { const value = new Date(); value.setDate(value.getDate() + days); return localDate(value) }
const monthStart = () => `${localDate().slice(0, 7)}-01`
const receiptStatusLabel: Record<string, string> = {
  unmatched: '未匹配', auto_recommended: '推荐待确认', project_matched: '项目已匹配',
  project_pending: '项目待审核', not_mine: '非本项目', verify: '待核实',
  month_missing: '月份待填写', month_unbalanced: '月份未平', confirmed: '已确认',
}

// ═══════════════════════════════════════════ Theme ═══

const T = FINANCE_COLORS
const S = {
  btn: { padding: '8px 16px', border: 'none', borderRadius: 8, fontSize: 12, fontWeight: 600, cursor: 'pointer', transition: 'background-color .14s, color .14s, transform .12s', whiteSpace: 'nowrap' } as const,
  btnSm: { padding: '4px 10px', border: 'none', borderRadius: 6, fontSize: 11, fontWeight: 500, cursor: 'pointer', transition: 'background-color .14s, color .14s, transform .12s' } as const,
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
        color: file ? '#065F46' : T.t3, transition: 'opacity .14s, background-color .14s, border-color .14s', opacity: busy ? 0.6 : 1, wordBreak: 'break-all'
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

type Tab = 'joint' | 'import-inv' | 'import-bank' | 'receipts' | 'recon' | 'project' | 'tax' | 'batches' | 'stats' | 'ar'

export default function App() {
  const [tab, setTab] = useState<Tab>('joint')
  const contentRef = useRef<HTMLDivElement>(null)
  const previousTab = useRef<Tab>('joint')
  useEffect(() => {
    if (previousTab.current === tab) return
    previousTab.current = tab
    if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return
    const animation = contentRef.current?.animate(
      [{ opacity: 0.88, transform: 'translateY(5px)' }, { opacity: 1, transform: 'translateY(0)' }],
      { duration: 180, easing: 'cubic-bezier(0.25, 1, 0.5, 1)' },
    )
    return () => animation?.cancel()
  }, [tab])
  const [fileA, setFileA] = useState('')
  const [fileB, setFileB] = useState('')
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const [success, setSuccess] = useState('')

  const [invoices, setInvoices] = useState<Invoice[]>([])
  const [bankTxns, setBankTxns] = useState<BankTxn[]>([])
  const [lastBankImport, setLastBankImport] = useState<BankImportResult | null>(null)
  const [ledgerMode, setLedgerMode] = useState<'latest' | 'month' | 'custom'>('latest')
  const [ledgerStart, setLedgerStart] = useState(() => localStorage.getItem('receipt-ledger-start') || monthStart())
  const [ledgerEnd, setLedgerEnd] = useState(() => localStorage.getItem('receipt-ledger-end') || localDate())
  const [ledgerData, setLedgerData] = useState<ReceiptLedgerData | null>(null)
  const [projects, setProjects] = useState<Project[]>([])
  const [projectFile, setProjectFile] = useState('')
  const [selectedReceiptIds, setSelectedReceiptIds] = useState<Set<number>>(new Set())
  const [bulkProjectId, setBulkProjectId] = useState('')
  const [editingReceipt, setEditingReceipt] = useState<ReceiptLedgerItem | null>(null)
  const [claimProjectId, setClaimProjectId] = useState('')
  const [claimAllocations, setClaimAllocations] = useState<IncomeAllocation[]>([])
  const [claimReplyPerson, setClaimReplyPerson] = useState('')
  const [claimReplyNote, setClaimReplyNote] = useState('')
  const [receiptPrintMode, setReceiptPrintMode] = useState(false)
  const [pasteReplyOpen, setPasteReplyOpen] = useState(false)
  const [pasteReplyText, setPasteReplyText] = useState('')
  const [editingProjectMaster, setEditingProjectMaster] = useState<Project | null>(null)
  const [mergeTargetProjectId, setMergeTargetProjectId] = useState('')
  const [matches, setMatches] = useState<MatchResult[]>([])
  const [redMatches, setRedMatches] = useState<RedMatchResult[]>([])
  const [reconSummary, setReconSummary] = useState<ReconSummary | null>(null)
  const [invStats, setInvStats] = useState<InvoiceStat[]>([])
  const [arItems, setArItems] = useState<ARAgingItem[]>([])
  const [arSummary, setArSummary] = useState<ARAgingSummary[]>([])
  const [cpStats, setCpStats] = useState<CpStats[]>([])
  const [invStatusFilter, setInvStatusFilter] = useState('all')
  const [projectMappings, setProjectMappings] = useState<ProjectMapping[]>([])
  const [mappingFile, setMappingFile] = useState('')
  const [editingInvoice, setEditingInvoice] = useState<Invoice | null>(null)
  const [projectDraft, setProjectDraft] = useState('')
  const [aliasDraft, setAliasDraft] = useState('')
  const [keywordDraft, setKeywordDraft] = useState('')
  const [saveAsMapping, setSaveAsMapping] = useState(true)
  const [expandedRecon, setExpandedRecon] = useState<Set<string>>(new Set())
  const [expandedTax, setExpandedTax] = useState<Set<string>>(new Set())
  const [expandedThirdParty, setExpandedThirdParty] = useState<Set<string>>(new Set())
  const [importBatches, setImportBatches] = useState<ImportBatch[]>([])
  const [selectedBankInvoices, setSelectedBankInvoices] = useState<Set<number>>(new Set())
  const [selectedBankTxn, setSelectedBankTxn] = useState<number | null>(null)

  // Tax recon state
  const [taxFile, setTaxFile] = useState('')
  const [taxEntries, setTaxEntries] = useState<TaxEntry[]>([])
  const [taxMatches, setTaxMatches] = useState<TaxMatchResult[]>([])
  const [taxSummary, setTaxSummary] = useState<TaxReconSummary | null>(null)
  const [taxInvoices, setTaxInvoices] = useState<Invoice[]>([])
  const [fileC, setFileC] = useState('')
  const [selectedTaxEntries, setSelectedTaxEntries] = useState<Set<number>>(new Set())
  const [selectedTaxInvoices, setSelectedTaxInvoices] = useState<Set<number>>(new Set())

  const toast = (msg: string) => { setSuccess(msg); setTimeout(() => setSuccess(''), 4000) }
  const showErr = (msg: string) => { setError(msg) }
  const dismissErr = () => setError('')

  // Init DB on mount
  useEffect(() => { invoke('init_invoice_db').catch(e => console.error('DB init:', e)) }, [])

  // Load data for current tab
  const loadInvoices = useCallback(async () => {
    try { setInvoices(await invoke('get_all_invoices', { statusFilter: invStatusFilter })) } catch (e) { console.error(e) }
  }, [invStatusFilter])
  const loadAllInvoices = useCallback(async () => {
    try { setInvoices(await invoke('get_all_invoices', { statusFilter: 'all' })) } catch (e) { console.error(e) }
  }, [])
  const loadBankTxns = useCallback(async () => {
    try { setBankTxns(await invoke('get_all_bank_transactions')) } catch (e) { console.error(e) }
  }, [])
  const loadProjects = useCallback(async () => {
    try { setProjects(await invoke<Project[]>('get_projects', { statusFilter: 'all' })) } catch (e) { console.error(e) }
  }, [])
  const loadReceiptLedger = useCallback(async () => {
    try {
      const data = await invoke<ReceiptLedgerData>('get_receipt_ledger', {
        viewMode: ledgerMode,
        startDate: ledgerMode === 'custom' ? ledgerStart : null,
        endDate: ledgerMode === 'custom' ? ledgerEnd : null,
      })
      setLedgerData(data)
      localStorage.setItem('receipt-ledger-start', ledgerStart)
      localStorage.setItem('receipt-ledger-end', ledgerEnd)
    } catch (e: any) { showErr(`加载到账总表失败：${String(e?.message ?? e)}`) }
  }, [ledgerMode, ledgerStart, ledgerEnd])
  const loadMatches = useCallback(async () => {
    try { setMatches(await invoke('get_match_results')) } catch (e) { console.error(e) }
  }, [])
  const loadRedMatches = useCallback(async () => {
    try { setRedMatches(await invoke('get_red_match_results')) } catch (e) { console.error(e) }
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
  const loadTaxInvoices = useCallback(async () => {
    try {
      const all = await invoke<Invoice[]>('get_all_invoices', { statusFilter: 'all' })
      setTaxInvoices(all.filter(invoice => Math.abs(invoice.tax_amount) > 0.001 && invoice.status !== 'cancelled'))
    } catch (e) { console.error(e) }
  }, [])
  const loadProjectMappings = useCallback(async () => {
    try { setProjectMappings(await invoke<ProjectMapping[]>('get_project_mappings')) } catch (e) { console.error(e) }
  }, [])
  const loadImportBatches = useCallback(async () => {
    try { setImportBatches(await invoke<ImportBatch[]>('get_import_batches')) } catch (e) { console.error(e) }
  }, [])

  useEffect(() => {
    if (tab === 'import-inv') loadInvoices()
    else if (tab === 'import-bank') loadBankTxns()
    else if (tab === 'receipts') { loadReceiptLedger(); loadProjects() }
    else if (tab === 'recon') { loadSummary(); loadMatches(); loadRedMatches(); loadAllInvoices(); loadBankTxns() }
    else if (tab === 'project') { loadProjectMappings(); loadProjects(); loadInvoices() }
    else if (tab === 'tax') { loadTaxEntries(); loadTaxMatches(); loadTaxSummary(); loadTaxInvoices() }
    else if (tab === 'batches') loadImportBatches()
    else if (tab === 'stats') { loadStats(); loadCpStats(); loadSummary() }
    else if (tab === 'ar') { loadAR(); loadSummary() }
  }, [tab, loadInvoices, loadAllInvoices, loadBankTxns, loadReceiptLedger, loadProjects, loadMatches, loadRedMatches, loadSummary, loadStats, loadCpStats, loadAR, loadTaxEntries, loadTaxMatches, loadTaxSummary, loadTaxInvoices, loadProjectMappings, loadImportBatches])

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
      const result = await invoke<BankImportResult>('import_bank_transactions_incremental', { txns: parsed })
      setLastBankImport(result)
      toast(`累计流水导入完成：新增 ${result.new_rows} 笔，已存在 ${result.duplicate_rows} 笔${result.conflict_rows ? `，疑似变更 ${result.conflict_rows} 笔` : ''}`)
      setFileB('')
      setLedgerMode('latest')
      setTab('receipts')
      await loadBankTxns()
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
      const data = await invoke('run_invoice_recon') as { matches: MatchResult[]; red_matches: RedMatchResult[]; summary: ReconSummary }
      setMatches(data.matches); setRedMatches(data.red_matches); setReconSummary(data.summary)
      setSelectedBankInvoices(new Set()); setSelectedBankTxn(null)
      toast(`对账完成：匹配 ${data.summary.matched_count} 笔，匹配率 ${data.summary.match_rate}%`)
      await Promise.all([loadAllInvoices(), loadBankTxns()])
    } catch (e: any) { showErr(String(e)) }
    setLoading(false)
  }

  // ── Tax Recon Handlers ──
  const importTax = async () => {
    if (!taxFile) { showErr('请选择用友销项税额明细账文件'); return }
    setLoading(true); setError('')
    try {
      const parsed = await invoke<TaxEntry[]>('parse_tax_file', { fp: taxFile })
      if (!parsed?.length) { showErr('未解析到销项税额数据'); return }
      const count = await invoke<number>('import_tax_entries', { entries: parsed })
      toast(`成功导入 ${count} 条销项税额明细`)
      setTaxFile('')
      await Promise.all([loadTaxEntries(), loadTaxSummary()])
    } catch (e: any) {
      showErr(`销项税额导入失败：${String(e?.message ?? e)}`)
    } finally { setLoading(false) }
  }

  const importTaxInvoices = async () => {
    if (!fileC) { showErr('请选择含税额列的销项发票文件'); return }
    setLoading(true); setError('')
    try {
      const parsed = await invoke<Invoice[]>('parse_invoice_file', { fp: fileC })
      const withTax = parsed.filter(invoice => Math.abs(invoice.tax_amount) > 0.001)
      if (!withTax.length) { showErr('发票文件中未解析到有效税额，请确认包含“税额”列'); return }
      const count = await invoke<number>('import_invoices', { invoices: parsed })
      toast(`成功导入 ${count} 条发票，其中 ${withTax.length} 条含税额`)
      setFileC('')
      await Promise.all([loadTaxInvoices(), loadTaxSummary(), loadInvoices()])
    } catch (e: any) {
      showErr(`销项发票导入失败：${String(e?.message ?? e)}`)
    } finally { setLoading(false) }
  }

  const runTaxRecon = async () => {
    setLoading(true); setError('')
    try {
      const data = await invoke('run_tax_recon') as { matches: TaxMatchResult[]; unmatched_tax: TaxEntry[]; unmatched_invoices: Invoice[]; summary: TaxReconSummary }
      setTaxMatches(data.matches)
      setTaxSummary(data.summary)
      setSelectedTaxEntries(new Set()); setSelectedTaxInvoices(new Set())
      toast(`销项税额核销完成：确认 ${data.summary.matched_count} 组，匹配率 ${data.summary.match_rate}%`)
      await Promise.all([loadTaxEntries(), loadTaxInvoices(), loadTaxMatches()])
    } catch (e: any) {
      showErr(`销项税额核销失败：${String(e?.message ?? e)}`)
    } finally { setLoading(false) }
  }

  const beginProjectEdit = (invoice: Invoice) => {
    setTab('import-inv')
    setEditingInvoice(invoice)
    setProjectDraft(invoice.project_name)
    setAliasDraft('')
    setKeywordDraft(invoice.project_name || invoice.summary)
    setSaveAsMapping(true)
  }

  const saveInvoiceProject = async () => {
    if (!editingInvoice?.id || !projectDraft.trim()) { showErr('请填写项目名称'); return }
    setLoading(true); setError('')
    try {
      await invoke('save_invoice_project', {
        invoiceId: editingInvoice.id,
        projectName: projectDraft.trim(),
        customerAlias: aliasDraft.trim(),
        remarkKeyword: keywordDraft.trim(),
        saveMapping: saveAsMapping,
      })
      toast('项目名称及匹配关系已保存')
      setEditingInvoice(null)
      await Promise.all([loadInvoices(), loadProjectMappings(), loadTaxInvoices()])
    } catch (e: any) {
      showErr(`保存项目失败：${String(e?.message ?? e)}`)
    } finally { setLoading(false) }
  }

  const importProjectMappings = async () => {
    if (!mappingFile) { showErr('请选择项目匹配关系文件'); return }
    setLoading(true); setError('')
    try {
      const parsed = await invoke<ProjectMapping[]>('parse_project_mapping_file', { fp: mappingFile })
      const count = await invoke<number>('import_project_mappings', { mappings: parsed })
      toast(`成功导入 ${count} 条客商项目匹配关系`)
      setMappingFile('')
      await Promise.all([loadProjectMappings(), loadInvoices(), loadTaxInvoices()])
    } catch (e: any) {
      showErr(`项目匹配关系导入失败：${String(e?.message ?? e)}`)
    } finally { setLoading(false) }
  }

  const deleteProjectMapping = async (id?: number) => {
    if (id == null) return
    try {
      await invoke('delete_project_mapping', { id })
      await loadProjectMappings()
      toast('匹配关系已删除')
    } catch (e: any) { showErr(String(e?.message ?? e)) }
  }

  const importProjectList = async () => {
    if (!projectFile) { showErr('请选择官方项目清单文件'); return }
    setLoading(true); setError('')
    try {
      const parsed = await invoke<Project[]>('parse_project_file', { fp: projectFile })
      const count = await invoke<number>('import_projects', { projects: parsed })
      setProjectFile('')
      await loadProjects()
      toast(`成功导入或训练 ${count} 条官方项目`)
    } catch (e: any) { showErr(`官方项目清单导入失败：${String(e?.message ?? e)}`) }
    finally { setLoading(false) }
  }

  const saveProjectMaster = async () => {
    if (!editingProjectMaster?.name.trim()) { showErr('项目名称不能为空'); return }
    try {
      await invoke('save_project', { project: editingProjectMaster })
      setEditingProjectMaster(null)
      await Promise.all([loadProjects(), loadReceiptLedger()])
      toast('项目主数据已保存')
    } catch (e: any) { showErr(`保存项目失败：${String(e?.message ?? e)}`) }
  }

  const approvePendingProject = async (projectId?: number) => {
    if (projectId == null) return
    try {
      await invoke('approve_project', { projectId })
      await Promise.all([loadProjects(), loadReceiptLedger()])
      toast('项目已审核为正式项目')
    } catch (e: any) { showErr(String(e?.message ?? e)) }
  }

  const mergePendingProject = async (sourceProjectId?: number) => {
    if (sourceProjectId == null || !mergeTargetProjectId) { showErr('请选择要合并到的正式项目'); return }
    if (!window.confirm('确定将该项目及其到账记录合并到目标项目吗？')) return
    try {
      await invoke('merge_projects', { sourceProjectId, targetProjectId: Number(mergeTargetProjectId) })
      setMergeTargetProjectId('')
      await Promise.all([loadProjects(), loadReceiptLedger()])
      toast('项目已合并')
    } catch (e: any) { showErr(String(e?.message ?? e)) }
  }

  const setReceiptRange = (start: string, end: string) => {
    setLedgerStart(start); setLedgerEnd(end); setLedgerMode('custom')
  }

  const applyQuickRange = (kind: string) => {
    const today = new Date()
    if (kind === 'today') setReceiptRange(localDate(today), localDate(today))
    else if (kind === 'yesterday') setReceiptRange(shiftDate(-1), shiftDate(-1))
    else if (kind === 'last7') setReceiptRange(shiftDate(-6), localDate(today))
    else if (kind === 'month') setLedgerMode('month')
    else {
      const day = today.getDay() || 7
      const monday = new Date(today); monday.setDate(today.getDate() - day + 1)
      if (kind === 'week') setReceiptRange(localDate(monday), localDate(today))
      else if (kind === 'lastWeek') {
        const start = new Date(monday); start.setDate(start.getDate() - 7)
        const end = new Date(monday); end.setDate(end.getDate() - 1)
        setReceiptRange(localDate(start), localDate(end))
      } else if (kind === 'lastMonth') {
        const start = new Date(today.getFullYear(), today.getMonth() - 1, 1)
        const end = new Date(today.getFullYear(), today.getMonth(), 0)
        setReceiptRange(localDate(start), localDate(end))
      }
    }
  }

  const beginReceiptEdit = (item: ReceiptLedgerItem) => {
    setEditingReceipt(item)
    setClaimProjectId(item.project_id != null ? String(item.project_id) : '')
    setClaimAllocations(item.allocations.length ? item.allocations.map(row => ({ ...row })) : [])
    setClaimReplyPerson(item.reply_person || '')
    setClaimReplyNote(item.reply_note || '')
  }

  const saveReceiptClaim = async (decision = 'claimed') => {
    if (!editingReceipt) return
    if (decision === 'claimed' && !claimProjectId) { showErr('请选择官方项目清单内的项目'); return }
    setLoading(true); setError('')
    try {
      await invoke('save_receipt_claim', {
        bankTxnId: editingReceipt.id,
        projectId: claimProjectId ? Number(claimProjectId) : null,
        newProjectName: '',
        allocations: claimAllocations.map(row => ({ month: row.month, amount: Number(row.amount) || 0 })),
        decision,
        replyPerson: claimReplyPerson,
        replyNote: claimReplyNote,
        saveMapping: true,
      })
      setEditingReceipt(null)
      await Promise.all([loadReceiptLedger(), loadProjects()])
      toast(decision === 'claimed' ? '到账项目和收入月份已保存' : decision === 'not_mine' ? '已标记为非本项目并退回待识别' : '已标记为待核实')
    } catch (e: any) { showErr(`保存到账认领失败：${String(e?.message ?? e)}`) }
    finally { setLoading(false) }
  }

  const assignSelectedReceipts = async () => {
    if (!selectedReceiptIds.size || !bulkProjectId) { showErr('请选择到账流水和目标项目'); return }
    setLoading(true); setError('')
    try {
      await invoke('assign_bank_project', {
        bankTxnIds: Array.from(selectedReceiptIds),
        projectId: Number(bulkProjectId),
        saveMapping: true,
      })
      setSelectedReceiptIds(new Set()); setBulkProjectId('')
      await loadReceiptLedger()
      toast('批量项目匹配已保存并锁定')
    } catch (e: any) { showErr(`批量匹配失败：${String(e?.message ?? e)}`) }
    finally { setLoading(false) }
  }

  const refreshReceiptRecommendations = async () => {
    setLoading(true); setError('')
    try {
      const count = await invoke<number>('refresh_receipt_project_recommendations')
      await loadReceiptLedger()
      toast(`已刷新未锁定流水，推荐 ${count} 笔`)
    } catch (e: any) { showErr(`刷新项目推荐失败：${String(e?.message ?? e)}`) }
    finally { setLoading(false) }
  }

  const recognizePastedReply = () => {
    const idMatch = pasteReplyText.match(/(?:流水(?:ID|号)?|ID)\s*[:：#]?\s*(\d+)/i)
    if (!idMatch) { showErr('未识别到流水ID，请保留导出表中的“流水ID”'); return }
    const item = ledgerData?.items.find(row => row.id === Number(idMatch[1]))
    if (!item) { showErr(`当前视图中未找到流水ID ${idMatch[1]}`); return }
    beginReceiptEdit(item)
    const projectMatch = pasteReplyText.match(/项目(?:名称)?\s*[:：]\s*([^\r\n]+)/)
    if (projectMatch) {
      const name = projectMatch[1].trim()
      const project = projects.find(row => row.name === name || row.aliases.split(/[、,，;]/).map(v => v.trim()).includes(name))
      if (project?.id != null) setClaimProjectId(String(project.id))
      else { setClaimProjectId(''); showErr(`回复里的项目“${name}”不在官方项目清单内，请先导入官方清单或手动选择已有项目`) }
    }
    const allocations: IncomeAllocation[] = []
    const pattern = /(?:(20\d{2})[-年/.])?(\d{1,2})月?\s*[：:]?\s*[¥￥]?\s*([\d,.]+)/g
    for (const match of pasteReplyText.matchAll(pattern)) {
      const year = match[1] || item.date.slice(0, 4)
      allocations.push({ month: `${year}-${String(Number(match[2])).padStart(2, '0')}`, amount: Number(match[3].replace(/,/g, '')) })
    }
    if (allocations.length) setClaimAllocations(allocations)
    setClaimReplyNote(pasteReplyText)
    setPasteReplyOpen(false)
    toast('回复内容已识别，请核对后保存')
  }

  const toggleExpanded = (setter: React.Dispatch<React.SetStateAction<Set<string>>>, key: string) => {
    setter(previous => {
      const next = new Set(previous)
      if (next.has(key)) next.delete(key)
      else next.add(key)
      return next
    })
  }

  const toggleId = (setter: React.Dispatch<React.SetStateAction<Set<number>>>, id?: number) => {
    if (id == null) return
    setter(previous => {
      const next = new Set(previous)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  const saveManualBankMatch = async () => {
    if (selectedBankTxn == null || selectedBankInvoices.size === 0) {
      showErr('请选择一笔未匹配收入流水和至少一张未到账发票')
      return
    }
    setLoading(true); setError('')
    try {
      await invoke('save_manual_bank_match', {
        invoiceIds: Array.from(selectedBankInvoices),
        bankTxnId: selectedBankTxn,
      })
      setSelectedBankInvoices(new Set()); setSelectedBankTxn(null)
      await Promise.all([loadMatches(), loadRedMatches(), loadAllInvoices(), loadBankTxns(), loadSummary()])
      toast('人工到账匹配已保存并锁定')
    } catch (e: any) { showErr(`人工到账匹配失败：${String(e?.message ?? e)}`) }
    finally { setLoading(false) }
  }

  const removeBankMatch = async (row: { details: MatchResult[] }) => {
    const first = row.details[0]
    if (!first) return
    const rejectAuto = !first.manual
    const action = rejectAuto ? '驳回该自动匹配并阻止原组合再次出现' : '撤销该人工匹配'
    if (!window.confirm(`确定${action}吗？`)) return
    try {
      await invoke('remove_bank_match', { bankTxnId: first.bank_txn_id, rejectAuto })
      await Promise.all([loadMatches(), loadAllInvoices(), loadBankTxns(), loadSummary()])
      toast(rejectAuto ? '自动匹配已驳回' : '人工匹配已撤销')
    } catch (e: any) { showErr(String(e?.message ?? e)) }
  }

  const confirmBankMatch = async (match: MatchResult) => {
    try {
      await invoke('confirm_bank_match', { bankTxnId: match.bank_txn_id })
      await loadMatches()
      toast('到账匹配已审核锁定')
    } catch (e: any) { showErr(String(e?.message ?? e)) }
  }

  const saveManualTaxMatch = async () => {
    if (selectedTaxEntries.size === 0 || selectedTaxInvoices.size === 0) {
      showErr('请同时选择账务侧税额和发票侧税额')
      return
    }
    setLoading(true); setError('')
    try {
      await invoke('save_manual_tax_match', {
        taxEntryIds: Array.from(selectedTaxEntries),
        invoiceIds: Array.from(selectedTaxInvoices),
      })
      setSelectedTaxEntries(new Set()); setSelectedTaxInvoices(new Set())
      await Promise.all([loadTaxEntries(), loadTaxInvoices(), loadTaxMatches(), loadTaxSummary()])
      toast('人工税额核销已保存并锁定')
    } catch (e: any) { showErr(`人工税额核销失败：${String(e?.message ?? e)}`) }
    finally { setLoading(false) }
  }

  const removeTaxGroup = async (group: { groupId: string; rows: TaxMatchResult[] }) => {
    const rejectAuto = !group.rows[0]?.manual
    const action = rejectAuto ? '驳回该自动核销组并排除原组合' : '撤销该人工核销组'
    if (!window.confirm(`确定${action}吗？`)) return
    try {
      await invoke('remove_tax_match_group', { groupId: group.groupId, rejectAuto })
      await Promise.all([loadTaxEntries(), loadTaxInvoices(), loadTaxMatches(), loadTaxSummary()])
      toast(rejectAuto ? '自动核销组已驳回' : '人工核销组已撤销')
    } catch (e: any) { showErr(String(e?.message ?? e)) }
  }

  const confirmTaxGroup = async (groupId: string) => {
    try {
      await invoke('confirm_tax_match_group', { groupId })
      await loadTaxMatches()
      toast('税额核销组已审核锁定')
    } catch (e: any) { showErr(String(e?.message ?? e)) }
  }

  const deleteImportBatch = async (batch: ImportBatch) => {
    if (!window.confirm(`确定撤销“${batch.source_batch}”的 ${batch.row_count} 条导入数据吗？相关核销结果也会同步删除。`)) return
    try {
      await invoke('delete_import_batch', { dataType: batch.data_type, sourceBatch: batch.source_batch })
      await loadImportBatches()
      toast('导入批次已撤销')
    } catch (e: any) { showErr(String(e?.message ?? e)) }
  }

  const exportTaxMatches = () => {
    const matchedTaxIds = new Set(taxMatches.map(match => match.tax_entry_id))
    const matchedInvoiceIds = new Set(taxMatches.map(match => match.invoice_id))
    const rows = [
      ...taxGroups.flatMap(group => {
        const first = group.rows[0]
        const taxItems = Array.from(new Map(group.rows.map(row => [row.tax_entry_id, row])).values())
        const invoiceItems = Array.from(new Map(group.rows.map(row => [row.invoice_id, row])).values())
        return [[
          '已核销', first.group_id, taxItems.map(item => item.tax_date).join('、'),
          invoiceItems.map(item => item.invoice_date).join('、'),
          taxItems.map(item => item.voucher_no).join('、'),
          invoiceItems.map(item => item.invoice_no).join('、'),
          invoiceItems.map(item => invoiceById.get(item.invoice_id)?.project_name ?? '').filter(Boolean).join('、'),
          fmt(first.group_tax_total), fmt(first.group_invoice_total), fmt(first.diff), first.match_type,
        ]]
      }),
      ...taxEntries.filter(entry => entry.id == null || !matchedTaxIds.has(entry.id))
        .map(entry => ['账务税额未匹配', '', entry.date, '', entry.voucher_no, '', '', fmt(entry.amount), '', '', '']),
      ...taxInvoices.filter(invoice => invoice.id == null || !matchedInvoiceIds.has(invoice.id))
        .map(invoice => ['发票税额未核销', '', '', invoice.date, '', invoice.invoice_no, invoice.project_name, '', fmt(invoice.tax_amount), '', '']),
    ]
    exportTable('销项税额核销结果', ['核销状态', '核销组', '账务日期', '发票日期', '凭证号', '发票号', '项目名称', '账务税额', '发票税额', '差额', '匹配类型'], rows)
  }

  // Clear all
  const clearAll = async () => {
    if (!window.confirm('确定清空全部发票、银行流水、税额和核销结果吗？项目清单和客商项目关系会保留，此操作不可撤销。')) return
    try { await invoke('clear_all_data'); await invoke('clear_tax_data'); setInvoices([]); setBankTxns([]); setMatches([]); setRedMatches([]); setReconSummary(null); setTaxEntries([]); setTaxMatches([]); setTaxInvoices([]); setTaxSummary(null); setImportBatches([]); toast('业务数据已清空，项目清单和客商项目关系已保留') } catch (e: any) { showErr(String(e)) }
  }

  // Delete invoice
  const deleteInv = async (id: number) => {
    if (!window.confirm('确定删除这张发票吗？相关核销结果也会同步删除。')) return
    try { await invoke('delete_invoice', { id }); loadInvoices() } catch (e: any) { showErr(String(e)) }
  }

  // Export UTF-8 CSV for direct Excel opening without format mismatch warnings.
  function exportTable(title: string, columns: string[], rows: string[][]) {
    const csvCell = (value: string) => `"${String(value ?? '').replace(/"/g, '""')}"`
    const csv = [columns, ...rows].map(row => row.map(csvCell).join(',')).join('\r\n')
    const blob = new Blob(['\uFEFF', csv], { type: 'text/csv;charset=utf-8' })
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a'); a.href = url; a.download = `${title}.csv`; a.click()
    URL.revokeObjectURL(url)
  }

  // Export helpers for each tab
  const exportInvoices = () => {
    exportTable('发票明细表', ['日期', '发票号', '对方单位', '项目名称', '摘要', '金额', '税额', '状态'],
      invoices.map(i => [i.date, i.invoice_no, i.counterparty, i.project_name, i.summary, fmt(i.amount), fmt(i.tax_amount), i.matched ? '已到账' : '未到账']))
  }
  const exportBank = () => {
    exportTable('银行流水明细表', ['日期', '金额', '方向', '对方', '摘要', '状态'],
      bankTxns.map(t => [t.date, fmt(t.amount), t.direction === 'in' ? '收入' : '支出', t.counterparty, t.summary, t.matched ? '已匹配' : '未匹配']))
  }
  const exportMatches = () => {
    exportTable('到账核对结果', ['到账状态', '发票日期', '银行日期', '发票号', '客商', '项目名称', '发票摘要', '银行摘要', '金额', '差额', '匹配类型'],
      [
        ...matches.map(m => ['已到账', m.invoice_date, m.bank_date, m.invoice_no, invoiceById.get(m.invoice_id)?.counterparty ?? m.counterparty, invoiceById.get(m.invoice_id)?.project_name ?? '', m.invoice_summary, m.bank_summary, fmt(m.amount), fmt(m.diff), m.match_type]),
        ...redMatches.flatMap(red => [
          ['红冲核销', '', '', red.positive_invoice_no, red.counterparty, red.project_name, '原正数发票', '', fmt(red.amount), '', red.match_type],
          ['红冲核销', '', '', red.red_invoice_no, red.counterparty, red.project_name, '红字发票', '', fmt(-red.amount), '', red.match_type],
        ]),
        ...invoices.filter(invoice => invoice.status !== 'cancelled' && !invoice.matched)
          .map(invoice => ['未到账', invoice.date, '', invoice.invoice_no, invoice.counterparty, invoice.project_name, invoice.summary, '', fmt(invoice.amount), '', '未到账']),
      ])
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
  const matchedTaxIds = useMemo(() => new Set(taxMatches.map(match => match.tax_entry_id)), [taxMatches])
  const matchedTaxInvoiceIds = useMemo(() => new Set(taxMatches.map(match => match.invoice_id)), [taxMatches])
  const unmatchedTaxEntries = useMemo(() => taxEntries.filter(entry => entry.id == null || (!matchedTaxIds.has(entry.id) && !entry.matched)), [taxEntries, matchedTaxIds])
  const unmatchedTaxInvoices = useMemo(() => taxInvoices
    .filter(invoice => invoice.id == null || !matchedTaxInvoiceIds.has(invoice.id))
    .sort((left, right) => {
      const projectOrder = (left.project_name || '待确认').localeCompare(right.project_name || '待确认', 'zh-CN')
      if (projectOrder !== 0) return projectOrder
      const counterpartyOrder = (left.counterparty || '').localeCompare(right.counterparty || '', 'zh-CN')
      if (counterpartyOrder !== 0) return counterpartyOrder
      const amountOrder = Math.abs(right.tax_amount) - Math.abs(left.tax_amount)
      if (Math.abs(amountOrder) > 0.001) return amountOrder
      return right.date.localeCompare(left.date)
    }), [taxInvoices, matchedTaxInvoiceIds])
  const unmatchedTaxEntryTotal = useMemo(() => unmatchedTaxEntries.reduce((sum, entry) => sum + entry.amount, 0), [unmatchedTaxEntries])
  const unmatchedTaxInvoiceTotal = useMemo(() => unmatchedTaxInvoices.reduce((sum, invoice) => sum + invoice.tax_amount, 0), [unmatchedTaxInvoices])
  const sortedTaxEntries = useMemo(() => [...taxEntries].sort((left, right) => {
    const leftMatched = left.id != null && (matchedTaxIds.has(left.id) || left.matched)
    const rightMatched = right.id != null && (matchedTaxIds.has(right.id) || right.matched)
    if (leftMatched !== rightMatched) return leftMatched ? 1 : -1
    const amountOrder = Math.abs(right.amount) - Math.abs(left.amount)
    if (Math.abs(amountOrder) > 0.001) return amountOrder
    return right.date.localeCompare(left.date)
  }), [taxEntries, matchedTaxIds])
  const sortedTaxInvoices = useMemo(() => [...taxInvoices].sort((left, right) => {
    const leftMatched = left.id != null && matchedTaxInvoiceIds.has(left.id)
    const rightMatched = right.id != null && matchedTaxInvoiceIds.has(right.id)
    if (leftMatched !== rightMatched) return leftMatched ? 1 : -1
    const projectOrder = (left.project_name || '待确认').localeCompare(right.project_name || '待确认', 'zh-CN')
    if (projectOrder !== 0) return projectOrder
    const counterpartyOrder = (left.counterparty || '').localeCompare(right.counterparty || '', 'zh-CN')
    if (counterpartyOrder !== 0) return counterpartyOrder
    const amountOrder = Math.abs(right.tax_amount) - Math.abs(left.tax_amount)
    if (Math.abs(amountOrder) > 0.001) return amountOrder
    return right.date.localeCompare(left.date)
  }), [taxInvoices, matchedTaxInvoiceIds])
  const invoiceById = useMemo(() => new Map(invoices.filter(invoice => invoice.id != null).map(invoice => [invoice.id!, invoice])), [invoices])
  const unmatchedBankInvoices = useMemo(
    () => invoices.filter(invoice => invoice.id != null && invoice.direction === 'in' && invoice.status !== 'cancelled' && !invoice.matched),
    [invoices],
  )
  const unmatchedIncomingBanks = useMemo(
    () => bankTxns.filter(txn => txn.id != null && txn.direction === 'in' && !txn.matched),
    [bankTxns],
  )
  const selectedBankInvoiceTotal = useMemo(
    () => unmatchedBankInvoices.filter(invoice => invoice.id != null && selectedBankInvoices.has(invoice.id)).reduce((sum, invoice) => sum + invoice.amount, 0),
    [unmatchedBankInvoices, selectedBankInvoices],
  )
  const selectedBankAmount = unmatchedIncomingBanks.find(txn => txn.id === selectedBankTxn)?.amount ?? 0
  const selectedTaxEntryTotal = useMemo(
    () => unmatchedTaxEntries.filter(entry => entry.id != null && selectedTaxEntries.has(entry.id)).reduce((sum, entry) => sum + entry.amount, 0),
    [unmatchedTaxEntries, selectedTaxEntries],
  )
  const selectedTaxInvoiceTotal = useMemo(
    () => unmatchedTaxInvoices.filter(invoice => invoice.id != null && selectedTaxInvoices.has(invoice.id)).reduce((sum, invoice) => sum + invoice.tax_amount, 0),
    [unmatchedTaxInvoices, selectedTaxInvoices],
  )
  const activeProjects = useMemo(() => projects.filter(project => project.status === 'active'), [projects])
  const selectableProjects = useMemo(() => projects.filter(project => project.status !== 'inactive'), [projects])
  const claimAllocationTotal = useMemo(() => claimAllocations.reduce((sum, row) => sum + (Number(row.amount) || 0), 0), [claimAllocations])
  const claimAllocationDiff = editingReceipt ? Math.round((editingReceipt.amount - claimAllocationTotal) * 100) / 100 : 0
  const receiptGroups = useMemo(() => {
    const groups = new Map<string, { key: string; projectName: string; status: string; accountant: string; contact: string; rows: ReceiptLedgerItem[]; total: number }>()
    for (const item of ledgerData?.items ?? []) {
      const projectName = item.project_name || '待识别项目'
      const key = item.project_id != null ? `project:${item.project_id}` : 'project:unmatched'
      const current = groups.get(key) ?? {
        key, projectName, status: item.project_master_status || 'unmatched',
        accountant: item.accountant, contact: item.contact_note, rows: [], total: 0,
      }
      current.rows.push(item); current.total += item.amount
      groups.set(key, current)
    }
    return Array.from(groups.values()).sort((left, right) => {
      if (left.key === 'project:unmatched') return 1
      if (right.key === 'project:unmatched') return -1
      if (left.status === 'pending' && right.status !== 'pending') return 1
      if (right.status === 'pending' && left.status !== 'pending') return -1
      return left.projectName.localeCompare(right.projectName, 'zh-CN')
    })
  }, [ledgerData])

  const receiptExportRows = (rows: ReceiptLedgerItem[]) => rows.map(item => [
    String(item.id), item.date, item.transaction_time, item.counterparty, fmt(item.amount),
    item.summary, item.project_name || '待识别项目', item.accountant,
    item.allocations.map(row => `${row.month}:${fmt(row.amount)}`).join('；'),
    receiptStatusLabel[item.claim_status] || item.claim_status,
    item.reply_person, item.reply_note, item.invoice_matched ? '已核销发票' : '未核销发票',
  ])
  const receiptExportColumns = ['流水ID', '到账日期', '到账时间', '付款单位', '到账金额', '银行摘要', '项目名称', '报账员', '收入月份及金额', '确认状态', '回复人', '备注', '发票核销状态']
  const exportReceiptLedger = () => {
    exportTable(`到账总表_${ledgerData?.start_date || '本次新增'}_${ledgerData?.end_date || ''}`, receiptExportColumns, receiptExportRows(ledgerData?.items ?? []))
  }
  const exportReceiptProjectTables = () => {
    for (const group of receiptGroups) {
      exportTable(`到账分表_${group.projectName}_${ledgerData?.start_date || '本次新增'}`, receiptExportColumns, receiptExportRows(group.rows))
    }
  }

  const reconRows = useMemo(() => {
    const grouped = new Map<string, {
      key: string; arrived: boolean; title: string; projects: string; date: string;
      total: number; details: MatchResult[]; invoice?: Invoice; red?: RedMatchResult; matchType: string;
    }>()
    for (const match of matches) {
      const provider = getThirdPartyProvider(`${match.counterparty} ${match.bank_summary}`)
      const key = provider ? `provider:${provider}` : `bank:${match.bank_txn_id}`
      const invoice = invoiceById.get(match.invoice_id)
      const current = grouped.get(key)
      if (current) {
        current.details.push(match)
        current.total += match.amount
        current.projects = Array.from(new Set([...current.projects.split('、').filter(Boolean), invoice?.project_name].filter(Boolean))).join('、')
        current.matchType = current.details.length > 1 ? `合并到账（${current.details.length} 张发票）` : match.match_type
      } else {
        grouped.set(key, {
          key, arrived: true, title: provider ? `${provider}第三方支付` : match.counterparty,
          projects: invoice?.project_name ?? '', date: match.bank_date, total: match.amount,
          details: [match], matchType: match.match_type,
        })
      }
    }
    for (const red of redMatches) {
      const positive = invoiceById.get(red.positive_invoice_id)
      grouped.set(`red:${red.id}`, {
        key: `red:${red.id}`, arrived: true, title: red.counterparty,
        projects: red.project_name, date: positive?.date ?? '', total: 0,
        details: [], red, matchType: red.match_type,
      })
    }
    for (const invoice of invoices) {
      if (invoice.status === 'cancelled' || invoice.matched || invoice.id == null) continue
      grouped.set(`unmatched:${invoice.id}`, {
        key: `unmatched:${invoice.id}`, arrived: false, title: invoice.counterparty,
        projects: invoice.project_name, date: invoice.date, total: invoice.amount,
        details: [], invoice, matchType: invoice.direction === 'out' ? '待红冲核销' : '未到账',
      })
    }
    return Array.from(grouped.values()).sort((left, right) => {
      if (left.arrived !== right.arrived) return left.arrived ? -1 : 1
      return right.date.localeCompare(left.date)
    })
  }, [matches, redMatches, invoices, invoiceById])

  const thirdPartyGroups = useMemo(() => {
    const groups = new Map<string, { provider: string; total: number; rows: BankTxn[] }>()
    for (const txn of bankTxns) {
      if (txn.direction !== 'in') continue
      const provider = getThirdPartyProvider(`${txn.counterparty} ${txn.summary}`)
      if (!provider) continue
      const current = groups.get(provider) ?? { provider, total: 0, rows: [] }
      current.total += txn.amount
      current.rows.push(txn)
      groups.set(provider, current)
    }
    return Array.from(groups.values()).sort((left, right) => right.total - left.total)
  }, [bankTxns])

  const taxGroups = useMemo(() => {
    const groups = new Map<string, { groupId: string; rows: TaxMatchResult[] }>()
    for (const row of taxMatches) {
      const current = groups.get(row.group_id) ?? { groupId: row.group_id, rows: [] }
      current.rows.push(row)
      groups.set(row.group_id, current)
    }
    return Array.from(groups.values()).sort((left, right) => {
      const leftFirst = left.rows[0]
      const rightFirst = right.rows[0]
      const leftBad = leftFirst.diff > 0.01
      const rightBad = rightFirst.diff > 0.01
      if (leftBad !== rightBad) return leftBad ? -1 : 1
      if (leftFirst.manual !== rightFirst.manual) return leftFirst.manual ? 1 : -1
      return rightFirst.group_tax_total - leftFirst.group_tax_total
    })
  }, [taxMatches])

  // ═══════════════════════════ RENDER ═══════════════════

  const tabDefs: { key: Tab; label: string }[] = [
    { key: 'joint', label: '收入 / 销项税金额核对' },
    { key: 'import-inv', label: '发票导入' },
    { key: 'import-bank', label: '银行导入' },
    { key: 'receipts', label: '到账总表' },
    { key: 'recon', label: '对账结果' },
    { key: 'project', label: '项目管理' },
    { key: 'tax', label: '销项税额核销' },
    { key: 'batches', label: '导入批次' },
    { key: 'stats', label: '开票统计' },
    { key: 'ar', label: '应收统计' },
  ]

  return (
    <div className="finance-workspace" style={{ display: 'flex', flexDirection: 'column', height: '100vh', background: T.bg, color: T.t1 }}>
      {/* ── Header ── */}
      <div style={{ background: T.card, flexShrink: 0, borderBottom: `1px solid ${T.border}`, padding: '8px 20px', display: receiptPrintMode ? 'none' : 'flex', alignItems: 'center', gap: 12 }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexShrink: 0 }}>
          <div style={{ width: 28, height: 28, borderRadius: 7, background: T.brand, display: 'flex', alignItems: 'center', justifyContent: 'center', fontSize: 13, fontWeight: 700, color: '#fff' }}>票</div>
          <div>
            <span style={{ fontWeight: 650, fontSize: 14 }}>发票对账工具</span>
            <span style={{ fontSize: 11, color: T.t3, marginLeft: 8 }}>账套与发票明细核对</span>
          </div>
        </div>
        <div style={{ flex: 1 }} />
        {tab !== 'joint' && reconSummary && (
          <div style={{ display: 'flex', gap: 12, fontSize: 11, color: T.t2 }}>
            <span>发票：<b style={{ color: T.t1 }}>{reconSummary.total_invoices}</b> 笔</span>
            <span>流水：<b style={{ color: T.t1 }}>{reconSummary.total_bank_txns}</b> 笔</span>
            <span>已匹配：<b style={{ color: T.green }}>{reconSummary.matched_count}</b> 笔</span>
            <span>匹配率：<b style={{ color: T.brand }}>{reconSummary.match_rate}%</b></span>
          </div>
        )}
      </div>

      {/* ── Tabs ── */}
      <div style={{ display: receiptPrintMode ? 'none' : 'flex', gap: 0, background: T.card, borderBottom: `1px solid ${T.border}`, padding: '0 20px', flexShrink: 0, overflowX: 'auto' }}>
        {tabDefs.filter(t=>tab!=='joint'||t.key==='joint').map(t => (
          <button key={t.key} className="finance-nav-tab" data-active={tab === t.key} onClick={() => setTab(t.key)} style={{
            ...S.btnSm, background: 'transparent', borderRadius: 0, padding: '10px 16px',
            color: tab === t.key ? T.brand : T.t2, fontWeight: tab === t.key ? 600 : 400,
            borderBottom: '2px solid transparent',
            cursor: 'pointer', fontSize: 12, flexShrink: 0
          }}>{t.label}</button>
        ))}
        {tab==='joint'&&<details style={{padding:'10px 16px',fontSize:12,color:T.t3}}><summary style={{cursor:'pointer'}}>其他发票工具</summary><div style={{display:'flex',flexWrap:'wrap',gap:6,padding:'12px 0'}}>{tabDefs.filter(t=>t.key!=='joint').map(t=><button key={t.key} style={S.btnSm} onClick={()=>setTab(t.key)}>{t.label}</button>)}</div></details>}
        <div style={{ flex: 1 }} />
        {tab !== 'joint' && <button onClick={clearAll} style={{ ...S.btnSm, background: 'transparent', color: T.red, fontSize: 11, marginLeft: 'auto' }}>🗑 清空数据</button>}
      </div>

      {/* ── Content ── */}
      <div ref={contentRef} className="finance-tab-content" style={{ flex: 1, overflow: 'auto', padding: 16 }}>
        {/* Toast */}
        {success && <div style={{ marginBottom: 10, padding: '10px 16px', background: T.greenBg, border: '1px solid #A7F3D0', borderRadius: 6, fontSize: 12, color: '#065F46', display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}><span>✅ {success}</span><button onClick={() => setSuccess('')} style={{ background: 'none', border: 'none', cursor: 'pointer', fontSize: 14, color: '#065F46' }}>✕</button></div>}
        {error && <div style={{ marginBottom: 10, padding: '10px 16px', background: T.redBg, border: '1px solid #FCA5A5', borderRadius: 6, fontSize: 12, color: T.red, display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', gap: 12 }}>
          <span style={{ flex: 1, whiteSpace: 'pre-wrap', wordBreak: 'break-all' }}>❌ {error}</span>
          <button onClick={dismissErr} style={{ background: 'none', border: 'none', cursor: 'pointer', fontSize: 14, color: T.red, flexShrink: 0, marginTop: 1 }}>✕</button>
        </div>}

        {/* ═══ TAB: 发票导入 ═══ */}
        {tab === 'joint' && <InvoiceJointReview />}
        {tab === 'import-inv' && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            <div style={{ display: 'flex', gap: 12, alignItems: 'flex-end' }}>
              <DropZone file={fileA} label="发票明细文件 (Excel/CSV)" onFile={setFileA} onError={showErr} />
              <button onClick={importInvoices} disabled={loading || !fileA} style={{
                ...S.btn, background: loading ? '#D1D5DB' : T.brand, color: '#fff',
                cursor: loading ? 'not-allowed' : 'pointer'
              }}>{loading ? '导入中...' : '导入发票'}</button>
              {invoices.length > 0 && <button onClick={exportInvoices} style={{ ...S.btn, background: T.green, color: '#fff' }}>📥 导出CSV</button>}
            </div>
            {editingInvoice && (
              <div style={{ ...S.card, padding: 14, border: `1px solid ${T.brand}`, display: 'grid', gridTemplateColumns: '1.4fr 1fr 1fr auto', gap: 10, alignItems: 'end' }}>
                <div>
                  <div style={{ fontSize: 11, color: T.t2, marginBottom: 4 }}>项目名称：{editingInvoice.counterparty}</div>
                  <input value={projectDraft} onChange={event => setProjectDraft(event.target.value)} style={S.input} placeholder="确认或修改项目名称" />
                </div>
                <div>
                  <div style={{ fontSize: 11, color: T.t2, marginBottom: 4 }}>客商别名（可选）</div>
                  <input value={aliasDraft} onChange={event => setAliasDraft(event.target.value)} style={S.input} placeholder="例如：西浦附校" />
                </div>
                <div>
                  <div style={{ fontSize: 11, color: T.t2, marginBottom: 4 }}>备注关键词（可选）</div>
                  <input value={keywordDraft} onChange={event => setKeywordDraft(event.target.value)} style={S.input} placeholder="用于区分同一客商多个项目" />
                </div>
                <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
                  <label style={{ fontSize: 11, color: T.t2, whiteSpace: 'nowrap' }}>
                    <input type="checkbox" checked={saveAsMapping} onChange={event => setSaveAsMapping(event.target.checked)} /> 保存关系
                  </label>
                  <button onClick={saveInvoiceProject} disabled={loading} style={{ ...S.btn, background: T.brand, color: '#fff' }}>保存</button>
                  <button onClick={() => setEditingInvoice(null)} style={{ ...S.btnSm, background: '#F3F4F6', color: T.t2 }}>取消</button>
                </div>
              </div>
            )}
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
                { key: 'source_batch', label: '来源批次', width: 150, render: (value: string) => <span title={value}>{batchLabel(value)}</span> },
                { key: 'counterparty', label: '对方单位', width: 140 },
                { key: 'project_name', label: '项目名称', width: 150, render: (v: string, row: Invoice) => (
                  <button onClick={() => beginProjectEdit(row)} title="点击确认或修改项目" style={{ background: 'none', border: 'none', padding: 0, cursor: 'pointer', color: v ? T.t1 : T.amber, fontSize: 11, textAlign: 'left' }}>
                    {v || '待确认'}
                    {v && <span style={{ marginLeft: 4, color: row.project_confirmed ? T.green : T.amber }}>{row.project_confirmed ? '✓' : '?'}</span>}
                  </button>
                )},
                { key: 'summary', label: '摘要', render: (v: string) => <span style={{ maxWidth: 200, display: 'inline-block', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={v}>{v}</span> },
                { key: 'amount', label: '金额', width: 100, align: 'right', render: (v: number) => <span style={{ fontWeight: 600 }}>¥{fmt(v)}</span> },
                { key: 'tax_amount', label: '税额', width: 100, align: 'right', render: (v: number) => <span style={{ fontWeight: 600 }}>¥{fmt(v)}</span> },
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
              rowKey={(r, index) => r.id ?? `${r.source_batch}-${r.invoice_no}-${index}`}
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
              {bankTxns.length > 0 && <button onClick={exportBank} style={{ ...S.btn, background: T.green, color: '#fff' }}>📥 导出CSV</button>}
            </div>
            <div style={{ fontSize: 11, color: T.t3 }}>共 {bankTxns.length} 条</div>
            <DataTable
              columns={[
                { key: 'date', label: '日期', width: 100, render: (v: string) => fmtDate(v) },
                { key: 'source_batch', label: '来源批次', width: 150, render: (value: string) => <span title={value}>{batchLabel(value)}</span> },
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
              rowKey={(r, index) => r.id ?? `${r.source_batch}-${r.date}-${index}`}
              maxH={500}
            />
          </div>
        )}

        {/* ═══ TAB: 到账总表 ═══ */}
        {tab === 'receipts' && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            {receiptPrintMode && (
              <button onClick={() => setReceiptPrintMode(false)} style={{ ...S.btn, position: 'fixed', right: 18, top: 14, zIndex: 20, background: T.brand, color: '#fff' }}>退出截图视图</button>
            )}
            <div style={{ ...S.card, padding: receiptPrintMode ? 18 : 14 }}>
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', gap: 12 }}>
                <div>
                  <div style={{ fontSize: receiptPrintMode ? 20 : 15, fontWeight: 750 }}>到账情况总表</div>
                  <div style={{ fontSize: 11, color: T.t2, marginTop: 4 }}>
                    {ledgerMode === 'latest' ? '本次新增 + 历史待处理' : ledgerMode === 'month' ? `本月完整数据（${ledgerData?.start_date || monthStart()} 至 ${ledgerData?.end_date || localDate()}）` : `自定义到账日期（${ledgerData?.start_date || ledgerStart} 至 ${ledgerData?.end_date || ledgerEnd}）`}
                  </div>
                </div>
                {receiptPrintMode && <div style={{ textAlign: 'right', fontSize: 12 }}><b>到账总额 ¥{fmt(ledgerData?.summary.total_amount ?? 0)}</b><div>共 {ledgerData?.summary.total_count ?? 0} 笔</div></div>}
              </div>
              {!receiptPrintMode && (
                <>
                  <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', marginTop: 12 }}>
                    {[
                      { key: 'latest', label: '本次新增 + 历史待处理' },
                      { key: 'month', label: '本月完整数据' },
                      { key: 'custom', label: '自定义到账日期' },
                    ].map(item => (
                      <button key={item.key} onClick={() => setLedgerMode(item.key as typeof ledgerMode)} style={{ ...S.btnSm, background: ledgerMode === item.key ? T.brand : '#F3F4F6', color: ledgerMode === item.key ? '#fff' : T.t2 }}>{item.label}</button>
                    ))}
                  </div>
                  <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', alignItems: 'center', marginTop: 10, padding: 10, background: '#F9FAFB', borderRadius: 8 }}>
                    <span style={{ fontSize: 11, fontWeight: 600 }}>到账日期：</span>
                    <button onClick={() => applyQuickRange('today')} style={S.btnSm}>今天</button>
                    <button onClick={() => applyQuickRange('yesterday')} style={S.btnSm}>昨天</button>
                    <button onClick={() => applyQuickRange('week')} style={S.btnSm}>本周</button>
                    <button onClick={() => applyQuickRange('lastWeek')} style={S.btnSm}>上周</button>
                    <button onClick={() => applyQuickRange('month')} style={S.btnSm}>本月</button>
                    <button onClick={() => applyQuickRange('lastMonth')} style={S.btnSm}>上月</button>
                    <button onClick={() => applyQuickRange('last7')} style={S.btnSm}>最近7天</button>
                    <input type="date" value={ledgerStart} onChange={event => { setLedgerStart(event.target.value); setLedgerMode('custom') }} style={{ ...S.input, width: 135 }} />
                    <span style={{ fontSize: 11 }}>至</span>
                    <input type="date" value={ledgerEnd} onChange={event => { setLedgerEnd(event.target.value); setLedgerMode('custom') }} style={{ ...S.input, width: 135 }} />
                    <button onClick={loadReceiptLedger} style={{ ...S.btnSm, background: T.brand, color: '#fff' }}>查询</button>
                  </div>
                  <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', marginTop: 10 }}>
                    <button onClick={refreshReceiptRecommendations} disabled={loading} style={{ ...S.btn, background: '#7C3AED', color: '#fff' }}>刷新未锁定项目推荐</button>
                    <button onClick={() => setPasteReplyOpen(value => !value)} style={{ ...S.btn, background: '#EEF2FF', color: T.brand }}>粘贴微信 / QQ 回复</button>
                    <button onClick={() => setReceiptPrintMode(true)} style={{ ...S.btn, background: T.greenBg, color: T.green }}>生成截图视图</button>
                    <button onClick={exportReceiptLedger} disabled={!ledgerData?.items.length} style={{ ...S.btn, background: T.green, color: '#fff' }}>导出当前总表</button>
                    <button onClick={exportReceiptProjectTables} disabled={!receiptGroups.length} style={{ ...S.btn, background: '#0F766E', color: '#fff' }}>导出项目分表</button>
                    <button onClick={() => setTab('project')} style={{ ...S.btn, background: '#F3F4F6', color: T.t2 }}>项目清单管理</button>
                  </div>
                </>
              )}
            </div>

            {!receiptPrintMode && lastBankImport && (
              <div style={{ padding: '10px 14px', background: lastBankImport.conflict_rows ? T.amberBg : T.greenBg, borderRadius: 8, fontSize: 11, color: lastBankImport.conflict_rows ? T.amber : T.green }}>
                最近导入：总计 {lastBankImport.total_rows} 笔，新增 {lastBankImport.new_rows} 笔，已存在 {lastBankImport.duplicate_rows} 笔，疑似变更 {lastBankImport.conflict_rows} 笔。
              </div>
            )}

            {!receiptPrintMode && pasteReplyOpen && (
              <div style={{ ...S.card, padding: 14, border: `1px solid ${T.brand}` }}>
                <div style={{ fontWeight: 650, fontSize: 13 }}>粘贴报账员回复</div>
                <div style={{ fontSize: 11, color: T.t3, margin: '4px 0 8px' }}>回复中需保留“流水ID”。项目和月份金额会先识别到编辑区，核对后才保存。</div>
                <textarea value={pasteReplyText} onChange={event => setPasteReplyText(event.target.value)} rows={5} style={{ ...S.input, resize: 'vertical' }} placeholder={'流水ID：123\n项目：科桥餐饮数字化项目\n2026-04：60000，2026-05：40000'} />
                <button onClick={recognizePastedReply} style={{ ...S.btn, background: T.brand, color: '#fff', marginTop: 8 }}>识别并预览</button>
              </div>
            )}

            {!receiptPrintMode && (
              <div style={{ display: 'flex', gap: 10 }}>
                <StatCard label="当前范围到账" value={`${ledgerData?.summary.total_count ?? 0} 笔`} color={T.brand} sub={`¥${fmt(ledgerData?.summary.total_amount ?? 0)}`} />
                <StatCard label="项目已匹配" value={String(ledgerData?.summary.project_matched_count ?? 0)} color={T.green} />
                <StatCard label="项目待匹配" value={String(ledgerData?.summary.project_unmatched_count ?? 0)} color={T.amber} />
                <StatCard label="待处理" value={String(ledgerData?.summary.pending_count ?? 0)} color="#7C3AED" />
                <StatCard label="已确认" value={String(ledgerData?.summary.confirmed_count ?? 0)} color={T.green} />
              </div>
            )}

            {!receiptPrintMode && selectedReceiptIds.size > 0 && (
              <div style={{ ...S.card, padding: 12, display: 'flex', alignItems: 'center', gap: 10, border: `1px solid ${T.brand}` }}>
                <b style={{ fontSize: 12 }}>已选 {selectedReceiptIds.size} 笔</b>
                <select value={bulkProjectId} onChange={event => setBulkProjectId(event.target.value)} style={{ ...S.input, width: 320 }}>
                  <option value="">选择标准项目</option>
                  {selectableProjects.map(project => <option key={project.id} value={project.id}>{project.name}{project.status === 'pending' ? '（待审核）' : ''}</option>)}
                </select>
                <button onClick={assignSelectedReceipts} style={{ ...S.btn, background: T.brand, color: '#fff' }}>批量匹配并锁定</button>
                <button onClick={() => setSelectedReceiptIds(new Set())} style={{ ...S.btnSm, background: '#F3F4F6', color: T.t2 }}>取消选择</button>
              </div>
            )}

            {!receiptPrintMode && editingReceipt && (
              <div style={{ ...S.card, padding: 14, border: `1px solid ${T.brand}` }}>
                <div style={{ display: 'flex', justifyContent: 'space-between', gap: 12 }}>
                  <div>
                    <div style={{ fontWeight: 700, fontSize: 14 }}>编辑到账认领 · 流水ID {editingReceipt.id}</div>
                    <div style={{ fontSize: 11, color: T.t2, marginTop: 4 }}>{editingReceipt.date}　{editingReceipt.counterparty}　<b>¥{fmt(editingReceipt.amount)}</b>　{editingReceipt.summary}</div>
                  </div>
                  <button onClick={() => setEditingReceipt(null)} style={{ ...S.btnSm, background: '#F3F4F6', color: T.t2 }}>关闭</button>
                </div>
                <div style={{ display: 'grid', gridTemplateColumns: '1.2fr 1fr', gap: 10, marginTop: 12 }}>
                  <div>
                    <div style={{ fontSize: 11, color: T.t2, marginBottom: 4 }}>从项目清单选择</div>
                    <select value={claimProjectId} onChange={event => setClaimProjectId(event.target.value)} style={S.input}>
                      <option value="">未选择</option>
                      {selectableProjects.map(project => <option key={project.id} value={project.id}>{project.name}{project.status === 'pending' ? '（待审核）' : ''}</option>)}
                    </select>
                  </div>
                  <div>
                    <div style={{ fontSize: 11, color: T.t2, marginBottom: 4 }}>回复人</div>
                    <input value={claimReplyPerson} onChange={event => setClaimReplyPerson(event.target.value)} style={S.input} placeholder="报账员姓名" />
                  </div>
                </div>
                <div style={{ marginTop: 12 }}>
                  <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
                    <b style={{ fontSize: 12 }}>收入月份拆分</b>
                    <button onClick={() => setClaimAllocations(rows => [...rows, { month: editingReceipt.date.slice(0, 7), amount: 0 }])} style={{ ...S.btnSm, background: '#EEF2FF', color: T.brand }}>增加月份</button>
                  </div>
                  {claimAllocations.map((row, index) => (
                    <div key={`${row.month}-${index}`} style={{ display: 'grid', gridTemplateColumns: '180px 180px auto', gap: 8, marginTop: 8 }}>
                      <input type="month" value={row.month} onChange={event => setClaimAllocations(rows => rows.map((item, i) => i === index ? { ...item, month: event.target.value } : item))} style={S.input} />
                      <input type="number" step="0.01" value={row.amount || ''} onChange={event => setClaimAllocations(rows => rows.map((item, i) => i === index ? { ...item, amount: Number(event.target.value) } : item))} style={S.input} placeholder="金额" />
                      <button onClick={() => setClaimAllocations(rows => rows.filter((_, i) => i !== index))} style={{ ...S.btnSm, background: T.redBg, color: T.red }}>删除</button>
                    </div>
                  ))}
                  <div style={{ display: 'flex', gap: 16, marginTop: 8, fontSize: 12 }}>
                    <span>到账金额 <b>¥{fmt(editingReceipt.amount)}</b></span>
                    <span>拆分合计 <b>¥{fmt(claimAllocationTotal)}</b></span>
                    <span style={{ color: Math.abs(claimAllocationDiff) < 0.005 ? T.green : T.red }}>差额 ¥{fmt(claimAllocationDiff)}</span>
                  </div>
                </div>
                <textarea value={claimReplyNote} onChange={event => setClaimReplyNote(event.target.value)} rows={2} style={{ ...S.input, marginTop: 10, resize: 'vertical' }} placeholder="回复备注或核实说明" />
                <div style={{ display: 'flex', gap: 8, marginTop: 10 }}>
                  <button onClick={() => saveReceiptClaim('claimed')} disabled={loading} style={{ ...S.btn, background: T.brand, color: '#fff' }}>保存认领</button>
                  <button onClick={() => saveReceiptClaim('verify')} disabled={loading} style={{ ...S.btn, background: T.amberBg, color: T.amber }}>待核实</button>
                  <button onClick={() => saveReceiptClaim('not_mine')} disabled={loading} style={{ ...S.btn, background: T.redBg, color: T.red }}>非本项目</button>
                  {Math.abs(claimAllocationDiff) >= 0.005 && <span style={{ fontSize: 11, color: T.amber, alignSelf: 'center' }}>金额未平可保存，但不会进入“已确认”。</span>}
                </div>
              </div>
            )}

            {receiptGroups.map(group => (
              <div key={group.key} style={{ ...S.card, border: `1px solid ${group.key === 'project:unmatched' ? '#F3D6A2' : group.status === 'pending' ? '#DDD0F3' : T.border}` }}>
                <div style={{ padding: '10px 14px', background: group.key === 'project:unmatched' ? T.amberBg : group.status === 'pending' ? '#F5F3FF' : T.blueBg, display: 'flex', justifyContent: 'space-between', gap: 12 }}>
                  <div>
                    <b>{group.projectName}</b>
                    {group.status === 'pending' && <span style={{ marginLeft: 8, fontSize: 10, color: '#7C3AED' }}>待审核</span>}
                    {group.accountant && <span style={{ marginLeft: 12, fontSize: 11, color: T.t2 }}>报账员：{group.accountant}{group.contact ? `（${group.contact}）` : ''}</span>}
                  </div>
                  <b style={{ color: T.green }}>{group.rows.length} 笔　¥{fmt(group.total)}</b>
                </div>
                <div style={{ overflowX: 'auto' }}>
                  <table style={{ width: '100%', borderCollapse: 'collapse', fontSize: 11 }}>
                    <thead><tr style={{ background: '#F9FAFB' }}>
                      {!receiptPrintMode && <th style={{ padding: 8, width: 40 }}></th>}
                      {['流水ID', '到账日期', '付款单位', '到账金额', '摘要', '收入月份', '项目状态', '发票核销', '回复'].map(label => <th key={label} style={{ padding: '8px 10px', textAlign: label === '到账金额' ? 'right' : 'left', color: T.t2, whiteSpace: 'nowrap' }}>{label}</th>)}
                      {!receiptPrintMode && <th style={{ padding: '8px 10px' }}>操作</th>}
                    </tr></thead>
                    <tbody>
                      {group.rows.map(item => (
                        <tr key={item.id} style={{ borderTop: `1px solid ${T.border}`, background: item.is_latest_new ? '#F0FDF4' : '#fff' }}>
                          {!receiptPrintMode && <td style={{ padding: 8, textAlign: 'center' }}><input type="checkbox" checked={selectedReceiptIds.has(item.id)} onChange={() => toggleId(setSelectedReceiptIds, item.id)} /></td>}
                          <td style={{ padding: '8px 10px', color: T.t3 }}>{item.id}{item.is_latest_new && <span style={{ marginLeft: 4, color: T.green }}>新</span>}</td>
                          <td style={{ padding: '8px 10px', whiteSpace: 'nowrap' }}>{item.date}{item.transaction_time ? ` ${item.transaction_time}` : ''}</td>
                          <td style={{ padding: '8px 10px', fontWeight: 600 }}>{item.counterparty || '-'}</td>
                          <td style={{ padding: '8px 10px', textAlign: 'right', fontWeight: 700 }}>¥{fmt(item.amount)}</td>
                          <td style={{ padding: '8px 10px', maxWidth: 220 }} title={item.summary}>{item.summary || '-'}</td>
                          <td style={{ padding: '8px 10px', whiteSpace: 'nowrap' }}>{item.allocations.length ? item.allocations.map(row => `${row.month} ¥${fmt(row.amount)}`).join('；') : '待填写'}</td>
                          <td style={{ padding: '8px 10px', color: item.claim_status === 'confirmed' ? T.green : item.claim_status === 'month_unbalanced' || item.claim_status === 'project_pending' ? T.amber : T.t2 }}>{receiptStatusLabel[item.claim_status] || item.claim_status}</td>
                          <td style={{ padding: '8px 10px' }}>{item.invoice_matched ? '已核销' : '未核销'}</td>
                          <td style={{ padding: '8px 10px' }}>{item.reply_person || item.reply_note ? `${item.reply_person}${item.reply_note ? `：${item.reply_note}` : ''}` : '-'}</td>
                          {!receiptPrintMode && <td style={{ padding: '8px 10px' }}><button onClick={() => beginReceiptEdit(item)} style={{ ...S.btnSm, background: '#EEF2FF', color: T.brand }}>匹配 / 填写</button></td>}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            ))}
            {!ledgerData?.items.length && <div style={{ textAlign: 'center', padding: 50, color: T.t3 }}>当前范围暂无收入流水。导入累计银行流水后会自动显示本次新增和历史待处理项。</div>}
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
              {reconRows.length > 0 && <button onClick={exportMatches} style={{ ...S.btn, background: T.green, color: '#fff' }}>📥 导出到账明细</button>}
              <span style={{ fontSize: 11, color: T.t3 }}>已到账排在前面；支持一张发票对应一笔流水，以及多张发票合计对应一笔流水，不拆分一张发票到多笔流水。</span>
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
            {reconSummary && (unmatchedBankInvoices.length > 0 || unmatchedIncomingBanks.length > 0) && (
              <div style={{ ...S.card, padding: 12, border: `1px solid ${T.border}` }}>
                <div style={{ fontWeight: 650, fontSize: 13, marginBottom: 8 }}>人工到账匹配</div>
                <div style={{ fontSize: 11, color: T.t3, marginBottom: 10 }}>选择一笔收入流水和一张或多张发票，金额必须分毫一致；保存后自动重跑不会覆盖。</div>
                <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 12 }}>
                  <DataTable columns={[
                    { key: 'select', label: '选择', width: 50, render: (_: unknown, row: Invoice) => <input type="checkbox" checked={row.id != null && selectedBankInvoices.has(row.id)} onChange={() => toggleId(setSelectedBankInvoices, row.id)} /> },
                    { key: 'invoice_no', label: '未到账发票', width: 120 },
                    { key: 'counterparty', label: '客商' },
                    { key: 'project_name', label: '项目' },
                    { key: 'amount', label: '金额', width: 100, align: 'right', render: (value: number) => `¥${fmt(value)}` },
                  ]} data={unmatchedBankInvoices} rowKey={(row) => row.id!} maxH={220} />
                  <DataTable columns={[
                    { key: 'select', label: '选择', width: 50, render: (_: unknown, row: BankTxn) => <input type="radio" name="manual-bank" checked={selectedBankTxn === row.id} onChange={() => setSelectedBankTxn(row.id ?? null)} /> },
                    { key: 'date', label: '日期', width: 90 },
                    { key: 'counterparty', label: '付款方' },
                    { key: 'summary', label: '摘要' },
                    { key: 'amount', label: '金额', width: 100, align: 'right', render: (value: number) => `¥${fmt(value)}` },
                  ]} data={unmatchedIncomingBanks} rowKey={(row) => row.id!} maxH={220} />
                </div>
                <div style={{ display: 'flex', alignItems: 'center', gap: 14, marginTop: 10 }}>
                  <span>发票合计 <b>¥{fmt(selectedBankInvoiceTotal)}</b></span>
                  <span>流水金额 <b>¥{fmt(selectedBankAmount)}</b></span>
                  <span style={{ color: Math.abs(selectedBankInvoiceTotal - selectedBankAmount) <= 0.005 && selectedBankAmount !== 0 ? T.green : T.red }}>
                    差额 ¥{fmt(Math.abs(selectedBankInvoiceTotal - selectedBankAmount))}
                  </span>
                  <button onClick={saveManualBankMatch} disabled={loading || selectedBankTxn == null || selectedBankInvoices.size === 0} style={{ ...S.btn, background: T.brand, color: '#fff', opacity: loading ? 0.6 : 1 }}>确认并锁定</button>
                </div>
              </div>
            )}
            {reconRows.length > 0 && (
              <div style={{ overflow: 'auto', maxHeight: 470, border: `1px solid ${T.border}`, borderRadius: 8 }}>
                <table style={{ width: '100%', borderCollapse: 'collapse', fontSize: 11 }}>
                  <thead><tr style={{ background: '#F9FAFB', position: 'sticky', top: 0, zIndex: 2 }}>
                    {['状态', '到账/开票日期', '客商或渠道', '项目名称', '金额', '发票数', '匹配说明', '详情'].map(label => <th key={label} style={{ padding: '8px 10px', textAlign: label === '金额' ? 'right' : 'left', color: T.t2, borderBottom: `1px solid ${T.border}`, whiteSpace: 'nowrap' }}>{label}</th>)}
                  </tr></thead>
                  <tbody>
                    {reconRows.map(row => (
                      <React.Fragment key={row.key}>
                        <tr style={{ background: row.arrived ? T.greenBg : '#fff', borderBottom: `1px solid ${T.border}` }}>
                          <td style={{ padding: '8px 10px', color: row.red ? '#7C3AED' : row.arrived ? T.green : T.amber, fontWeight: 700 }}>{row.red ? '红冲核销' : row.arrived ? '已到账' : '未到账'}</td>
                          <td style={{ padding: '8px 10px' }}>{fmtDate(row.date)}</td>
                          <td style={{ padding: '8px 10px', fontWeight: 600 }}>{row.title}</td>
                          <td style={{ padding: '8px 10px', color: row.projects ? T.t1 : T.amber }}>{row.projects || '待确认'}</td>
                          <td style={{ padding: '8px 10px', textAlign: 'right', fontWeight: 700 }}>{row.red ? '正负抵销' : `¥${fmt(row.total)}`}</td>
                          <td style={{ padding: '8px 10px' }}>{row.red ? 2 : row.arrived ? row.details.length : 1}</td>
                          <td style={{ padding: '8px 10px' }}>{row.matchType}</td>
                          <td style={{ padding: '8px 10px' }}>
                            <button onClick={() => toggleExpanded(setExpandedRecon, row.key)} style={{ ...S.btnSm, background: '#EEF2FF', color: T.brand }}>
                              {expandedRecon.has(row.key) ? '收起' : '查看'}
                            </button>
                          </td>
                        </tr>
                        {expandedRecon.has(row.key) && (
                          <tr><td colSpan={8} style={{ padding: 10, background: '#FAFAFA' }}>
                            {row.details.length > 0 ? (
                              <DataTable columns={[
                                { key: 'invoice_date', label: '发票日期', width: 90 },
                                { key: 'bank_date', label: '到账日期', width: 90 },
                                { key: 'invoice_no', label: '发票号', width: 110 },
                                { key: 'project', label: '项目名称', width: 150, render: (_: unknown, item: MatchResult) => invoiceById.get(item.invoice_id)?.project_name || '待确认' },
                                { key: 'invoice_summary', label: '发票备注' },
                                { key: 'bank_summary', label: '银行摘要' },
                                { key: 'amount', label: '金额', width: 100, align: 'right', render: (value: number) => `¥${fmt(value)}` },
                                { key: 'action', label: '操作', width: 120, render: (_: unknown, item: MatchResult) => (
                                  <span style={{ display: 'flex', gap: 4 }}>
                                    {!item.manual && <button onClick={() => confirmBankMatch(item)} style={{ ...S.btnSm, background: T.greenBg, color: T.green }}>锁定</button>}
                                    <button onClick={() => removeBankMatch({ details: [item] })} style={{ ...S.btnSm, background: item.manual ? T.amberBg : T.redBg, color: item.manual ? T.amber : T.red }}>{item.manual ? '撤销' : '驳回'}</button>
                                  </span>
                                ) },
                              ]} data={row.details} rowKey={(item) => `${item.invoice_id}-${item.bank_txn_id}`} maxH={240} />
                            ) : row.red ? (
                              <div style={{ display: 'flex', gap: 18, alignItems: 'center' }}>
                                <span>原发票：{row.red.positive_invoice_no}</span>
                                <span>红字发票：{row.red.red_invoice_no}</span>
                                <span>抵销金额：¥{fmt(row.red.amount)}</span>
                                <span style={{ color: T.green }}>净额 ¥0.00</span>
                              </div>
                            ) : row.invoice && (
                              <div style={{ display: 'flex', gap: 16, alignItems: 'center' }}>
                                <span>发票号：{row.invoice.invoice_no}</span>
                                <span>备注：{row.invoice.summary || '-'}</span>
                                <button onClick={() => beginProjectEdit(row.invoice!)} style={{ ...S.btnSm, background: T.amberBg, color: T.amber }}>确认项目</button>
                              </div>
                            )}
                          </td></tr>
                        )}
                      </React.Fragment>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            {thirdPartyGroups.length > 0 && (
              <div style={{ ...S.card, padding: 12 }}>
                <div style={{ fontWeight: 650, fontSize: 13, marginBottom: 8 }}>第三方支付到账汇总（按渠道合并，不区分日期）</div>
                {thirdPartyGroups.map(group => (
                  <div key={group.provider} style={{ borderTop: `1px solid ${T.border}`, padding: '8px 4px' }}>
                    <div style={{ display: 'flex', alignItems: 'center', gap: 16 }}>
                      <b style={{ minWidth: 80 }}>{group.provider}</b>
                      <span>{group.rows.length} 笔</span>
                      <span style={{ color: T.green, fontWeight: 700 }}>¥{fmt(group.total)}</span>
                      <button onClick={() => toggleExpanded(setExpandedThirdParty, group.provider)} style={{ ...S.btnSm, background: '#F3F4F6', color: T.t2 }}>
                        {expandedThirdParty.has(group.provider) ? '收起明细' : '查看明细'}
                      </button>
                    </div>
                    {expandedThirdParty.has(group.provider) && <div style={{ marginTop: 8 }}><DataTable columns={[
                      { key: 'date', label: '日期', width: 100 },
                      { key: 'counterparty', label: '付款方', width: 180 },
                      { key: 'summary', label: '摘要' },
                      { key: 'amount', label: '金额', width: 110, align: 'right', render: (value: number) => `¥${fmt(value)}` },
                      { key: 'matched', label: '匹配状态', width: 80, render: (value: boolean) => value ? '已匹配' : '待分配' },
                    ]} data={group.rows} rowKey={(item, index) => item.id ?? `${group.provider}-${index}`} maxH={240} /></div>}
                  </div>
                ))}
              </div>
            )}
            {!reconSummary && <div style={{ textAlign: 'center', padding: 60, color: T.t3, fontSize: 13 }}>请先导入发票和银行流水，然后点击"开始自动对账"</div>}
          </div>
        )}

        {/* ═══ TAB: 项目管理 ═══ */}
        {tab === 'project' && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            <div style={{ ...S.card, padding: 14 }}>
              <div style={{ fontWeight: 700, fontSize: 14, marginBottom: 10 }}>标准项目清单</div>
              <div style={{ display: 'flex', gap: 12, alignItems: 'flex-end' }}>
                <DropZone file={projectFile} label="官方项目清单 (Excel/CSV)" onFile={setProjectFile} onError={showErr} />
                <button onClick={importProjectList} disabled={loading || !projectFile} style={{ ...S.btn, background: loading ? '#D1D5DB' : T.brand, color: '#fff' }}>{loading ? '导入中...' : '导入并训练项目'}</button>
                <span style={{ fontSize: 11, color: T.t3 }}>至少包含“项目名称”；以本次官方清单为准，自动删除不在清单内的旧项目；会自动生成简称用于发票备注识别。</span>
              </div>
              {editingProjectMaster && (
                <div style={{ display: 'grid', gridTemplateColumns: '1.3fr .8fr .8fr 1fr 1fr auto', gap: 8, alignItems: 'end', marginTop: 12, padding: 10, background: '#F9FAFB', borderRadius: 8 }}>
                  <div><div style={{ fontSize: 10, color: T.t2 }}>标准项目名称</div><input value={editingProjectMaster.name} onChange={event => setEditingProjectMaster({ ...editingProjectMaster, name: event.target.value })} style={S.input} /></div>
                  <div><div style={{ fontSize: 10, color: T.t2 }}>状态</div><select value={editingProjectMaster.status} onChange={event => setEditingProjectMaster({ ...editingProjectMaster, status: event.target.value as Project['status'] })} style={S.input}><option value="active">正式</option><option value="pending">待审核</option><option value="inactive">停用</option></select></div>
                  <div><div style={{ fontSize: 10, color: T.t2 }}>报账员</div><input value={editingProjectMaster.accountant} onChange={event => setEditingProjectMaster({ ...editingProjectMaster, accountant: event.target.value })} style={S.input} /></div>
                  <div><div style={{ fontSize: 10, color: T.t2 }}>微信/QQ备注</div><input value={editingProjectMaster.contact_note} onChange={event => setEditingProjectMaster({ ...editingProjectMaster, contact_note: event.target.value })} style={S.input} /></div>
                  <div><div style={{ fontSize: 10, color: T.t2 }}>项目别名</div><input value={editingProjectMaster.aliases} onChange={event => setEditingProjectMaster({ ...editingProjectMaster, aliases: event.target.value })} style={S.input} /></div>
                  <div style={{ display: 'flex', gap: 6 }}><button onClick={saveProjectMaster} style={{ ...S.btnSm, background: T.brand, color: '#fff' }}>保存</button><button onClick={() => setEditingProjectMaster(null)} style={S.btnSm}>取消</button></div>
                </div>
              )}
              <div style={{ display: 'flex', gap: 8, alignItems: 'center', margin: '12px 0 8px' }}>
                <span style={{ fontSize: 11, color: T.t2 }}>待审核项目合并到：</span>
                <select value={mergeTargetProjectId} onChange={event => setMergeTargetProjectId(event.target.value)} style={{ ...S.input, width: 280 }}>
                  <option value="">选择正式项目</option>
                  {activeProjects.map(project => <option key={project.id} value={project.id}>{project.name}</option>)}
                </select>
              </div>
              <DataTable columns={[
                { key: 'name', label: '标准项目名称', width: 220 },
                { key: 'status', label: '状态', width: 80, render: (value: string) => value === 'active' ? '正式' : value === 'pending' ? '待审核' : '停用' },
                { key: 'accountant', label: '报账员', width: 100 },
                { key: 'contact_note', label: '微信/QQ备注', width: 140 },
                { key: 'aliases', label: '别名' },
                { key: 'actions', label: '操作', width: 210, render: (_: unknown, project: Project) => <span style={{ display: 'flex', gap: 5 }}>
                  <button onClick={() => setEditingProjectMaster({ ...project })} style={{ ...S.btnSm, background: '#EEF2FF', color: T.brand }}>编辑</button>
                  {project.status === 'pending' && <button onClick={() => approvePendingProject(project.id)} style={{ ...S.btnSm, background: T.greenBg, color: T.green }}>审核通过</button>}
                  {project.status === 'pending' && <button onClick={() => mergePendingProject(project.id)} style={{ ...S.btnSm, background: T.amberBg, color: T.amber }}>合并</button>}
                </span> },
              ]} data={projects} rowKey={(project, index) => project.id ?? index} maxH={300} />
            </div>
            <div style={{ ...S.card, padding: 14 }}>
              <div style={{ fontWeight: 700, fontSize: 14, marginBottom: 10 }}>付款方与项目匹配关系</div>
              <div style={{ display: 'flex', gap: 12, alignItems: 'flex-end', marginBottom: 10 }}>
                <DropZone file={mappingFile} label="客商项目匹配关系 (Excel/CSV)" onFile={setMappingFile} onError={showErr} />
                <button onClick={importProjectMappings} disabled={loading || !mappingFile} style={{ ...S.btn, background: loading ? '#D1D5DB' : T.brand, color: '#fff' }}>
                  {loading ? '导入中...' : '导入匹配关系'}
                </button>
                <span style={{ fontSize: 11, color: T.t3 }}>人工确认到账项目后也会自动沉淀付款方关系；同一付款方多项目时可用摘要关键词区分。</span>
              </div>
              <DataTable columns={[
                { key: 'customer_name', label: '客商名称', width: 210 },
                { key: 'project_name', label: '项目名称', width: 200 },
                { key: 'customer_alias', label: '客商别名', width: 160 },
                { key: 'remark_keyword', label: '备注关键词' },
                { key: 'id', label: '操作', width: 70, render: (value: number) => <button onClick={() => deleteProjectMapping(value)} style={{ ...S.btnSm, background: T.redBg, color: T.red }}>删除</button> },
              ]} data={projectMappings} rowKey={(item, index) => item.id ?? index} maxH={260} />
            </div>
          </div>
        )}

        {/* ═══ TAB: 销项税额核销 ═══ */}
        {tab === 'tax' && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            {/* Import area */}
            <div style={{ display: 'flex', gap: 12, alignItems: 'flex-end' }}>
              <DropZone file={taxFile} label="用友销项税额明细账 (Excel/CSV)" onFile={setTaxFile} onError={showErr} />
              <button onClick={importTax} disabled={loading || !taxFile} style={{
                ...S.btn, background: loading ? '#D1D5DB' : T.brand, color: '#fff', cursor: loading ? 'not-allowed' : 'pointer'
              }}>{loading ? '导入中...' : '导入销项税额'}</button>
              <DropZone file={fileC} label="销项发票明细 (Excel/CSV)" onFile={setFileC} onError={showErr} />
              <button onClick={importTaxInvoices} disabled={loading || !fileC} style={{
                ...S.btn, background: loading ? '#D1D5DB' : T.brand, color: '#fff', cursor: loading ? 'not-allowed' : 'pointer'
              }}>{loading ? '导入中...' : '导入销项发票'}</button>
            </div>
            <div style={{ fontSize: 11, color: T.t3, lineHeight: 1.6 }}>
              账务侧支持用友销项税额三栏式明细账，以及带借方/贷方表头的科目明细；发票侧文件必须包含“税额”列。
            </div>

            {/* Recon button */}
            <div style={{ display: 'flex', gap: 12, alignItems: 'center' }}>
              <button onClick={runTaxRecon} disabled={loading || taxEntries.length === 0 || taxInvoices.length === 0} style={{
                ...S.btn, background: loading || taxEntries.length === 0 || taxInvoices.length === 0 ? '#D1D5DB' : '#7C3AED', color: '#fff',
                cursor: loading || taxEntries.length === 0 || taxInvoices.length === 0 ? 'not-allowed' : 'pointer', fontSize: 14, padding: '10px 28px'
              }}>{loading ? '核销中...' : '开始销项税额核销'}</button>
              {(taxSummary || taxEntries.length > 0 || taxInvoices.length > 0) && <button onClick={exportTaxMatches} style={{ ...S.btn, background: T.green, color: '#fff' }}>导出核销结果</button>}
              <span style={{ fontSize: 11, color: T.t3 }}>按分精确核对，支持一对一、多张发票合并到一笔账务税额，以及一张发票对应多笔账务税额；存在多种组合时不自动猜测。</span>
            </div>

            {(taxEntries.length > 0 || taxInvoices.length > 0) && (
              <div style={{ ...S.card, padding: 14, border: `1px solid ${T.border}` }}>
                <div style={{ display: 'flex', alignItems: 'flex-start', gap: 12, flexWrap: 'wrap' }}>
                  <div>
                    <div style={{ fontWeight: 700, fontSize: 14 }}>待手工核销工作台</div>
                    <div style={{ fontSize: 11, color: T.t3, marginTop: 4 }}>先处理这里：左侧选用友账务税额，右侧选销项发票税额，金额一致后直接确认锁定。</div>
                  </div>
                  <div style={{ flex: 1 }} />
                  <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', fontSize: 11 }}>
                    <span style={{ padding: '4px 8px', borderRadius: 999, background: T.redBg, color: T.red }}>账务侧未匹配 {unmatchedTaxEntries.length} 条 / ¥{fmt(unmatchedTaxEntryTotal)}</span>
                    <span style={{ padding: '4px 8px', borderRadius: 999, background: T.amberBg, color: T.amber }}>发票侧未核销 {unmatchedTaxInvoices.length} 张 / ¥{fmt(unmatchedTaxInvoiceTotal)}</span>
                  </div>
                </div>

                <div style={{ marginTop: 10, padding: 10, borderRadius: 8, background: '#F9FAFB', display: 'flex', alignItems: 'center', gap: 14, flexWrap: 'wrap', fontSize: 12 }}>
                  <span>已选账务 <b>{selectedTaxEntries.size}</b> 条，合计 <b>¥{fmt(selectedTaxEntryTotal)}</b></span>
                  <span>已选发票 <b>{selectedTaxInvoices.size}</b> 张，合计 <b>¥{fmt(selectedTaxInvoiceTotal)}</b></span>
                  <span style={{ color: Math.abs(selectedTaxEntryTotal - selectedTaxInvoiceTotal) <= 0.005 && selectedTaxEntries.size > 0 ? T.green : T.red, fontWeight: 650 }}>
                    差额 ¥{fmt(Math.abs(selectedTaxEntryTotal - selectedTaxInvoiceTotal))}
                  </span>
                  <button onClick={saveManualTaxMatch} disabled={loading || selectedTaxEntries.size === 0 || selectedTaxInvoices.size === 0} style={{ ...S.btn, background: loading || selectedTaxEntries.size === 0 || selectedTaxInvoices.size === 0 ? '#D1D5DB' : '#7C3AED', color: '#fff', padding: '8px 18px' }}>确认并锁定</button>
                  <button onClick={() => { setSelectedTaxEntries(new Set()); setSelectedTaxInvoices(new Set()) }} style={{ ...S.btnSm, background: '#EEF2FF', color: T.brand }}>清空选择</button>
                </div>

                <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(460px, 1fr))', gap: 12, marginTop: 12 }}>
                  <div>
                    <div style={{ display: 'flex', alignItems: 'center', marginBottom: 6 }}>
                      <span style={{ fontWeight: 650, fontSize: 13, color: T.red }}>账务侧未匹配税额</span>
                      <span style={{ marginLeft: 8, fontSize: 11, color: T.t3 }}>按金额从大到小，优先解决大额差异</span>
                    </div>
                    <DataTable
                      columns={[
                        { key: 'select', label: '选', width: 44, align: 'center', render: (_: unknown, row: TaxEntry) => <input type="checkbox" checked={row.id != null && selectedTaxEntries.has(row.id)} onChange={() => toggleId(setSelectedTaxEntries, row.id)} /> },
                        { key: 'date', label: '日期', width: 86, render: (v: string) => fmtDate(v) },
                        { key: 'voucher_no', label: '凭证号', width: 88 },
                        { key: 'counterparty', label: '对方单位', width: 140, render: (v: string) => v || <span style={{ color: T.t3 }}>未取到对方单位</span> },
                        { key: 'summary', label: '摘要', render: (v: string) => <span style={{ maxWidth: 240, display: 'inline-block', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={v}>{v}</span> },
                        { key: 'amount', label: '税额', width: 105, align: 'right', render: (v: number) => <span style={{ color: T.red, fontWeight: 700 }}>¥{fmt(v)}</span> },
                      ]}
                      data={unmatchedTaxEntries}
                      rowKey={(r, i) => r.id ?? `tax-unmatched-${i}`}
                      maxH={430}
                    />
                  </div>
                  <div>
                    <div style={{ display: 'flex', alignItems: 'center', marginBottom: 6 }}>
                      <span style={{ fontWeight: 650, fontSize: 13, color: T.amber }}>发票侧未核销税额</span>
                      <span style={{ marginLeft: 8, fontSize: 11, color: T.t3 }}>按项目排序，同一项目集中核销</span>
                    </div>
                    <DataTable
                      columns={[
                        { key: 'select', label: '选', width: 44, align: 'center', render: (_: unknown, row: Invoice) => <input type="checkbox" checked={row.id != null && selectedTaxInvoices.has(row.id)} onChange={() => toggleId(setSelectedTaxInvoices, row.id)} /> },
                        { key: 'date', label: '发票日期', width: 86, render: (v: string) => fmtDate(v) },
                        { key: 'invoice_no', label: '发票号', width: 120 },
                        { key: 'counterparty', label: '对方单位', width: 150, render: (v: string) => v || <span style={{ color: T.t3 }}>未取到对方单位</span> },
                        { key: 'project_name', label: '项目', width: 120, render: (v: string) => v || <span style={{ color: T.t3 }}>待确认</span> },
                        { key: 'summary', label: '发票摘要', render: (v: string) => <span style={{ maxWidth: 220, display: 'inline-block', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={v}>{v}</span> },
                        { key: 'tax_amount', label: '税额', width: 105, align: 'right', render: (v: number) => <span style={{ color: T.amber, fontWeight: 700 }}>¥{fmt(v)}</span> },
                      ]}
                      data={unmatchedTaxInvoices}
                      rowKey={(r, i) => r.id ?? `invoice-unmatched-${i}`}
                      maxH={430}
                    />
                  </div>
                </div>
              </div>
            )}

            {/* Summary cards */}
            {taxSummary && (
              <div style={{ display: 'flex', gap: 12, flexWrap: 'wrap' }}>
                <StatCard label="账务税额条目" value={String(taxSummary.total_tax_entries)} color={T.brand} sub={`总额 ¥${fmt(taxSummary.total_tax_amount)}`} />
                <StatCard label="发票税额明细" value={String(taxSummary.total_invoices_with_tax)} color={T.brand} sub={`总额 ¥${fmt(taxSummary.total_invoice_tax)}`} />
                <StatCard label="已确认核销组" value={String(taxSummary.matched_count)} color={T.green} sub={`账务已核销 ¥${fmt(taxSummary.total_matched_tax)}`} />
                <StatCard label="匹配率" value={`${taxSummary.match_rate}%`} color={taxSummary.match_rate >= 80 ? T.green : T.amber} />
                <StatCard label="两侧总额差异" value={`¥${fmt(taxSummary.total_diff)}`} color={taxSummary.total_diff <= 0.01 ? T.green : T.red} sub={taxSummary.total_diff <= 0.01 ? '总额一致' : '总额不一致，请检查导入范围'} />
              </div>
            )}

            {(taxEntries.length > 0 || taxInvoices.length > 0) && (
              <div style={{ ...S.card, padding: 14 }}>
                <div style={{ fontWeight: 700, fontSize: 14, marginBottom: 10 }}>完整明细（未匹配优先）</div>
                <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(460px, 1fr))', gap: 12 }}>
                  <div>
                    <div style={{ fontWeight: 650, fontSize: 12, marginBottom: 6 }}>用友销项税额明细账</div>
                    <DataTable
                      columns={[
                        { key: 'status', label: '状态', width: 82, align: 'center', render: (_: unknown, row: TaxEntry) => {
                          const matched = row.id != null && (matchedTaxIds.has(row.id) || row.matched)
                          return <span style={{ padding: '2px 8px', borderRadius: 999, background: matched ? T.greenBg : T.redBg, color: matched ? T.green : T.red, fontSize: 10, fontWeight: 650 }}>{matched ? '已匹配' : '未匹配'}</span>
                        }},
                        { key: 'date', label: '日期', width: 86, render: (v: string) => fmtDate(v) },
                        { key: 'voucher_no', label: '凭证号', width: 90 },
                        { key: 'counterparty', label: '对方单位', width: 140, render: (v: string) => v || <span style={{ color: T.t3 }}>未取到对方单位</span> },
                        { key: 'summary', label: '摘要', render: (v: string) => <span style={{ maxWidth: 260, display: 'inline-block', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={v}>{v}</span> },
                        { key: 'amount', label: '销项税额', width: 110, align: 'right', render: (v: number) => <span style={{ fontWeight: 700 }}>¥{fmt(v)}</span> },
                      ]}
                      data={sortedTaxEntries}
                      rowKey={(r, index) => r.id ?? `${r.source_batch}-${r.voucher_no}-${index}`}
                      maxH={320}
                    />
                  </div>
                  <div>
                    <div style={{ fontWeight: 650, fontSize: 12, marginBottom: 6 }}>销项发票税额明细（按项目排序）</div>
                    <DataTable
                      columns={[
                        { key: 'status', label: '状态', width: 82, align: 'center', render: (_: unknown, row: Invoice) => {
                          const matched = row.id != null && matchedTaxInvoiceIds.has(row.id)
                          return <span style={{ padding: '2px 8px', borderRadius: 999, background: matched ? T.greenBg : T.amberBg, color: matched ? T.green : T.amber, fontSize: 10, fontWeight: 650 }}>{matched ? '已核销' : '未核销'}</span>
                        }},
                        { key: 'date', label: '发票日期', width: 86, render: (v: string) => fmtDate(v) },
                        { key: 'invoice_no', label: '发票号', width: 120 },
                        { key: 'counterparty', label: '对方单位', width: 150, render: (v: string) => v || <span style={{ color: T.t3 }}>未取到对方单位</span> },
                        { key: 'project_name', label: '项目', width: 120, render: (v: string) => v || <span style={{ color: T.t3 }}>待确认</span> },
                        { key: 'summary', label: '发票摘要', render: (v: string) => <span style={{ maxWidth: 240, display: 'inline-block', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={v}>{v}</span> },
                        { key: 'tax_amount', label: '发票税额', width: 110, align: 'right', render: (v: number) => <span style={{ fontWeight: 700 }}>¥{fmt(v)}</span> },
                      ]}
                      data={sortedTaxInvoices}
                      rowKey={(r, index) => r.id ?? `${r.source_batch}-${r.invoice_no}-${index}`}
                      maxH={320}
                    />
                  </div>
                </div>
              </div>
            )}

            {/* Match results table */}
            {taxGroups.length > 0 && (
              <div style={{ ...S.card, padding: 0, overflow: 'hidden' }}>
                <div style={{ padding: '12px 14px', borderBottom: `1px solid ${T.border}` }}>
                  <div style={{ fontWeight: 700, fontSize: 14 }}>已匹配核销组（异常/未锁定优先）</div>
                  <div style={{ fontSize: 11, color: T.t3, marginTop: 4 }}>这里用于复核、展开查看明细、锁定或驳回；未匹配项已经放在上方优先处理。</div>
                </div>
                <div style={{ overflow: 'auto', maxHeight: 430 }}>
                  <table style={{ width: '100%', borderCollapse: 'collapse', fontSize: 11 }}>
                    <thead><tr style={{ background: '#F9FAFB', position: 'sticky', top: 0, zIndex: 2 }}>
                      {['核销组', '类型', '账务笔数', '发票笔数', '账务税额', '发票税额', '差额', '详情', '操作'].map(label => <th key={label} style={{ padding: '8px 10px', textAlign: label.includes('税额') || label === '差额' ? 'right' : 'left', color: T.t2, borderBottom: `1px solid ${T.border}` }}>{label}</th>)}
                    </tr></thead>
                    <tbody>
                      {taxGroups.map(group => {
                        const first = group.rows[0]
                        const taxItems = Array.from(new Map(group.rows.map(row => [row.tax_entry_id, row])).values())
                        const invoiceItems = Array.from(new Map(group.rows.map(row => [row.invoice_id, row])).values())
                        return (
                          <React.Fragment key={group.groupId}>
                            <tr style={{ background: first.diff <= 0.01 ? T.greenBg : T.redBg, borderBottom: `1px solid ${T.border}` }}>
                              <td style={{ padding: '8px 10px', fontWeight: 700 }}>{first.group_id}</td>
                              <td style={{ padding: '8px 10px' }}>{first.match_type}</td>
                              <td style={{ padding: '8px 10px' }}>{first.tax_count}</td>
                              <td style={{ padding: '8px 10px' }}>{first.invoice_count}</td>
                              <td style={{ padding: '8px 10px', textAlign: 'right', fontWeight: 700 }}>¥{fmt(first.group_tax_total)}</td>
                              <td style={{ padding: '8px 10px', textAlign: 'right', fontWeight: 700 }}>¥{fmt(first.group_invoice_total)}</td>
                              <td style={{ padding: '8px 10px', textAlign: 'right', color: first.diff <= 0.01 ? T.green : T.red, fontWeight: 700 }}>¥{fmt(first.diff)}</td>
                              <td style={{ padding: '8px 10px' }}><button onClick={() => toggleExpanded(setExpandedTax, group.groupId)} style={{ ...S.btnSm, background: '#EEF2FF', color: T.brand }}>{expandedTax.has(group.groupId) ? '收起' : '展开'}</button></td>
                              <td style={{ padding: '8px 10px' }}>
                                <span style={{ display: 'flex', gap: 4 }}>
                                  {!first.manual && <button onClick={() => confirmTaxGroup(group.groupId)} style={{ ...S.btnSm, background: T.greenBg, color: T.green }}>锁定</button>}
                                  <button onClick={() => removeTaxGroup(group)} style={{ ...S.btnSm, background: first.manual ? T.amberBg : T.redBg, color: first.manual ? T.amber : T.red }}>{first.manual ? '撤销' : '驳回'}</button>
                                </span>
                              </td>
                            </tr>
                            {expandedTax.has(group.groupId) && (
                              <tr><td colSpan={9} style={{ padding: 10, background: '#FAFAFA' }}>
                                <div style={{ fontWeight: 650, marginBottom: 6 }}>账务侧</div>
                                <DataTable columns={[
                                  { key: 'tax_date', label: '日期', width: 90 },
                                  { key: 'voucher_no', label: '凭证号', width: 100 },
                                  { key: 'tax_summary', label: '摘要' },
                                  { key: 'tax_amount', label: '税额', width: 100, align: 'right', render: (value: number) => `¥${fmt(value)}` },
                                ]} data={taxItems} rowKey={(item) => item.tax_entry_id} maxH={170} />
                                <div style={{ fontWeight: 650, margin: '10px 0 6px' }}>发票侧</div>
                                <DataTable columns={[
                                  { key: 'invoice_date', label: '日期', width: 90 },
                                  { key: 'invoice_no', label: '发票号', width: 110 },
                                  { key: 'project', label: '项目名称', width: 150, render: (_: unknown, item: TaxMatchResult) => invoiceById.get(item.invoice_id)?.project_name || '待确认' },
                                  { key: 'invoice_summary', label: '备注' },
                                  { key: 'invoice_tax', label: '税额', width: 100, align: 'right', render: (value: number) => `¥${fmt(value)}` },
                                ]} data={invoiceItems} rowKey={(item) => item.invoice_id} maxH={170} />
                              </td></tr>
                            )}
                          </React.Fragment>
                        )
                      })}
                    </tbody>
                  </table>
                </div>
              </div>
            )}
            {taxEntries.length === 0 && taxInvoices.length === 0 && <div style={{ textAlign: 'center', padding: 60, color: T.t3, fontSize: 13 }}>请导入用友销项税额明细和包含“税额”列的销项发票文件</div>}
            {(taxEntries.length === 0 || taxInvoices.length === 0) && taxEntries.length + taxInvoices.length > 0 && <div style={{ textAlign: 'center', padding: 40, color: T.t3, fontSize: 13 }}>当前已导入 {taxEntries.length} 条账务税额、{taxInvoices.length} 条含税额发票，请补齐另一侧数据后运行核销</div>}
            {taxEntries.length > 0 && taxInvoices.length > 0 && !taxSummary && <div style={{ textAlign: 'center', padding: 40, color: T.t3, fontSize: 13 }}>数据已就绪，点击「开始销项税额核销」进行匹配</div>}
          </div>
        )}

        {/* ═══ TAB: 导入批次 ═══ */}
        {tab === 'batches' && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            <div style={{ ...S.card, padding: 14 }}>
              <div style={{ fontWeight: 650, fontSize: 13 }}>导入来源与批次撤销</div>
              <div style={{ fontSize: 11, color: T.t3, marginTop: 4 }}>每个文件作为一个来源批次保存。撤销批次会同步删除该批次对应的核销结果，项目映射不受影响。</div>
            </div>
            <DataTable columns={[
              { key: 'data_type', label: '数据类型', width: 100, render: (value: ImportBatch['data_type']) => ({ invoice: '发票', bank: '银行流水', tax: '销项税额' }[value]) },
              { key: 'source_batch', label: '来源文件', render: (value: string) => <span title={value}>{batchLabel(value)}</span> },
              { key: 'row_count', label: '记录数', width: 90, align: 'right' },
              { key: 'total_amount', label: '金额合计', width: 130, align: 'right', render: (value: number) => `¥${fmt(value)}` },
              { key: 'imported_at', label: '最近导入', width: 150 },
              { key: 'action', label: '操作', width: 90, render: (_: unknown, row: ImportBatch) => <button onClick={() => deleteImportBatch(row)} style={{ ...S.btnSm, background: T.redBg, color: T.red }}>撤销批次</button> },
            ]} data={importBatches} rowKey={(row) => `${row.data_type}-${row.source_batch}`} maxH={600} />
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
              <button onClick={exportStats} style={{ ...S.btnSm, background: T.green, color: '#fff' }}>📥 导出CSV</button>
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
              <button onClick={exportCpStats} style={{ ...S.btnSm, background: T.green, color: '#fff' }}>📥 导出CSV</button>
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
              <button onClick={exportAR} style={{ ...S.btnSm, background: T.green, color: '#fff' }}>📥 导出CSV</button>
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
