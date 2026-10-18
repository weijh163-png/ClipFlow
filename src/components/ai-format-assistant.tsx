import { useState } from 'react'
import { invoke } from '@tauri-apps/api/core'

type Side = 'bank' | 'bank_book' | 'invoice' | 'income' | 'tax'
type Mapping = { side: Side; file_hash: string; sheet: string; header_row: number; columns: Record<string, number>; reason: string }
type Preview = {
  mapping: Mapping; mapped_headers: Record<string, string>; count: number; excluded: number;
  amount_cents: number; secondary_cents: number; direction_basis: string;
  sample_round: number;
  samples: { row: number; date: string; voucher: string; summary: string; amount_cents: number; direction: string }[];
  warnings: string[]
}

const sideName: Record<Side, string> = { bank: '银行流水', bank_book: '账套银行明细', invoice: '发票明细', income: '收入明细', tax: '销项税额明细' }
const fieldName: Record<string, string> = { date: '日期', voucher: '凭证号', invoice_no: '发票号码', summary: '摘要', party: '对方名称', buyer: '购方名称', seller: '销方名称', status: '发票状态', debit: '借方', credit: '贷方', bank_income: '银行收入', bank_expense: '银行支出', amount: '金额', direction: '收支标志', tax: '税额', gross: '价税合计' }
const money = (n: number) => `¥${(n / 100).toLocaleString('zh-CN', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`

export function AiFormatAssistant({ file, side, onClose, onApplied }: { file: string; side: Side; onClose: () => void; onApplied: () => void | Promise<void> }) {
  const [preview, setPreview] = useState<Preview | null>(null)
  const [busy, setBusy] = useState('')
  const [error, setError] = useState('')
  const [triedBackup, setTriedBackup] = useState(false)
  const suggest = async (provider?: 'deepseek') => {
    setBusy('AI 正在识别表头和原始列，本地随后会核验全部数据行…'); setError('')
    if (provider) setTriedBackup(true)
    try { setPreview(await invoke<Preview>('ai_format_suggest', { file, side, provider })) }
    catch (e) { setError(String(e)) }
    finally { setBusy('') }
  }
  const confirm = async (remember: boolean) => {
    if (!preview) return
    setBusy('正在再次核验原文件并保存映射…'); setError('')
    try {
      await invoke<Preview>('ai_format_confirm', { file, mapping: preview.mapping, remember })
      await onApplied(); onClose()
    } catch (e) { setError(String(e)) }
    finally { setBusy('') }
  }
  return <div role="presentation" style={{ position: 'fixed', inset: 0, zIndex: 10000, background: 'rgba(15,23,42,.55)', display: 'grid', placeItems: 'center', padding: 20 }}>
    <div role="dialog" aria-modal="true" aria-label="AI 新格式导入助手" style={{ width: 'min(760px, 96vw)', maxHeight: '90vh', overflow: 'auto', background: '#fff', color: '#172033', borderRadius: 14, padding: 22, boxShadow: '0 18px 48px rgba(0,0,0,.22)', fontSize: 13 }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 12 }}><h2 style={{ margin: 0, fontSize: 18 }}>AI 识别新格式 · {sideName[side]}</h2><button onClick={onClose} disabled={!!busy} aria-label="关闭">关闭</button></div>
      <p style={{ color: '#475569', overflowWrap: 'anywhere' }}>{file.split(/[\\/]/).pop()}</p>
      {!preview ? <><p>仅向当前 AI 服务提交工作表名称、表头及少量样本行以寻找列位置；识别后由本地程序读取并校验原文件全部明细。原始文件不会被修改。</p><button onClick={() => suggest()} disabled={!!busy} style={{ padding: '8px 14px' }}>开始云端识别</button></> : <>
        <p><b>{preview.mapping.sheet}</b> · 第 {preview.sample_round}/3 次取样已通过本地整表校验 · 表头第 {preview.mapping.header_row} 行 · 有效 {preview.count} 行{preview.excluded ? ` · 排除 ${preview.excluded} 行` : ''} · 净额 {money(preview.amount_cents)}{side === 'invoice' ? ` · 税额 ${money(preview.secondary_cents)}` : ''}</p>
        <p>方向依据：<b>{preview.direction_basis}</b></p>
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit,minmax(190px,1fr))', gap: 6, margin: '12px 0' }}>{Object.entries(preview.mapping.columns).map(([field, col]) => <div key={field} style={{ background: '#f1f5f9', borderRadius: 6, padding: '6px 8px' }}>{fieldName[field] || field} ← 第 {col} 列「{preview.mapped_headers[field]}」</div>)}</div>
        <p style={{ color: '#64748b' }}>{preview.mapping.reason}</p>
        {preview.warnings.map((w, i) => <p key={i} style={{ color: '#9a3412' }}>{w}</p>)}
        <div style={{ overflowX: 'auto' }}><table style={{ width: '100%', borderCollapse: 'collapse', fontSize: 12 }}><thead><tr>{['原行', '日期', '凭证/票号', '摘要', '金额', '方向'].map(x => <th key={x} style={{ textAlign: 'left', borderBottom: '1px solid #cbd5e1', padding: 6 }}>{x}</th>)}</tr></thead><tbody>{preview.samples.map(r => <tr key={r.row}><td style={{ padding: 6 }}>{r.row}</td><td>{r.date}</td><td>{r.voucher}</td><td>{r.summary}</td><td>{money(r.amount_cents)}</td><td>{r.direction}</td></tr>)}</tbody></table></div>
        <div style={{ display: 'flex', gap: 8, marginTop: 16 }}><button onClick={() => confirm(false)} disabled={!!busy}>仅本文件使用</button><button onClick={() => confirm(true)} disabled={!!busy} style={{ background: '#2563eb', color: '#fff', padding: '8px 12px', border: 0, borderRadius: 6 }}>确认并记住此格式</button><button onClick={() => suggest()} disabled={!!busy}>重新识别</button></div>
      </>}
      {busy && <p role="status" style={{ color: '#2563eb' }}>{busy}</p>}{error && <p role="alert" style={{ color: '#b91c1c', whiteSpace: 'pre-wrap' }}>{error}</p>}
      {error && !triedBackup && /免费模型|模型均|OpenRouter|HTTP|连接|响应|上游/.test(error) && <button disabled={!!busy} onClick={() => suggest('deepseek')}>改用 DeepSeek Flash 备用识别（可能计费）</button>}
    </div>
  </div>
}
