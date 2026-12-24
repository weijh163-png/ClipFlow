import { useMemo, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import type { Entry, Group, Review } from './invoice-joint-review'

type NumberColumn = { label: string; numbers: string[]; invalid_rows: number[] }
type MatchPreview = {
  invoice_ids: string[]; ledger_ids: string[]; invoice_total: number; ledger_total: number
  issues: string[]; zero_tax: number; releases: Group[]; replaces_confirmed: boolean; already_assigned: boolean
}
type Preview = MatchPreview & { tax?: MatchPreview | null; tax_note?: string | null }
type Props = {
  review: Review; draft: boolean; initialDimension: string
  onClose: () => void; onSaved: (review: Review, dimension: string) => void
}
const money = (cents: number) => (cents / 100).toLocaleString('zh-CN', { minimumFractionDigits: 2, maximumFractionDigits: 2 })
const headers = new Set(['发票号', '发票号码', '数电票号码', '数电发票号码', '电子发票号码', '全电发票号码'])
const parseNumbers = (value: string) => value.normalize('NFKC').split(/[\s,，;；]+/).filter(value => value && !headers.has(value))

export function InvoiceAssignmentDialog({ review, draft, initialDimension, onClose, onSaved }: Props) {
  const [dimension, setDimension] = useState(review.files.some(f => f.side === initialDimension)
    ? initialDimension : review.files.some(f => f.side === 'income') ? 'income' : 'tax')
  const [text, setText] = useState('')
  const [columns, setColumns] = useState<NumberColumn[]>([])
  const [column, setColumn] = useState(-1)
  const [query, setQuery] = useState('')
  const [ledgerIds, setLedgerIds] = useState<string[]>([])
  const [target, setTarget] = useState<Entry[] | null>(null)
  const [shown, setShown] = useState<{ token: string; result: Preview } | null>(null)
  const [allowReplace, setAllowReplace] = useState(false)
  const [acceptDifference, setAcceptDifference] = useState(false)
  const [syncTax, setSyncTax] = useState(false)
  const [busy, setBusy] = useState('')
  const [error, setError] = useState('')
  const byId = useMemo(() => new Map(review.entries.map(e => [e.id, e])), [review])
  const vouchers = useMemo(() => {
    const groups = new Map<string, Entry[]>()
    for (const e of review.entries) {
      if (e.side !== dimension || e.excluded || !e.voucher) continue
      const key = JSON.stringify([e.file, e.sheet, e.date.slice(0, 7), e.voucher, e.id.split(':')[1]])
      const group = groups.get(key)
      if (group) group.push(e)
      else groups.set(key, [e])
    }
    return [...groups.values()]
  }, [review, dimension])
  const keyword = query.trim().normalize('NFKC').toLowerCase()
  const candidates = keyword ? vouchers.filter(group => group.some(e =>
    [e.voucher, e.summary].some(value => value.normalize('NFKC').toLowerCase().includes(keyword)))) : []
  const results = candidates.sort((a,b) => Number(b[0].voucher.toLowerCase() === keyword) - Number(a[0].voucher.toLowerCase() === keyword))
  const numbers = parseNumbers(text)
  const selectedColumn = columns[column]
  const p = shown?.result
  const difference = p ? p.ledger_total - p.invoice_total : 0
  const tax = p?.tax
  const taxDifference = tax ? tax.ledger_total - tax.invoice_total : 0
  const requiresReplacement = Boolean(p?.replaces_confirmed || (syncTax && tax?.replaces_confirmed))
  const requiresDifference = Boolean((p && !p.already_assigned && difference !== 0)
    || (syncTax && tax && !tax.already_assigned && taxDifference !== 0))
  const selection = { dimension, numbers, ledgerIds }
  const args = { id: review.id, draft, selection }
  const invalidate = () => {
    setShown(null)
    setError('')
    setAllowReplace(false)
    setAcceptDifference(false)
    setSyncTax(false)
  }
  const useColumn = (items: NumberColumn[], index: number) => {
    invalidate()
    setColumn(index)
    setText(items[index]?.numbers.join('\n') ?? '')
  }
  const importExcel = async () => {
    setBusy('正在读取 Excel…')
    setError('')
    try {
      const path = await open({ filters: [{ name: 'Excel', extensions: ['xlsx','xls','xlsm','xlsb'] }] })
      if (!path) return
      const data = await invoke<NumberColumn[]>('joint_assignment_read', { path })
      setColumns(data)
      useColumn(data, data.length === 1 ? 0 : -1)
    } catch (error) {
      setError(String(error))
    } finally {
      setBusy('')
    }
  }
  const changeTarget = (rows: Entry[] | null) => {
    invalidate()
    setTarget(rows)
    setLedgerIds(rows?.map(e => e.id) ?? [])
  }
  const runPreview = async () => {
    invalidate()
    setBusy('正在预览…')
    try {
      const next = await invoke<NonNullable<typeof shown>>('joint_assignment_preview', args)
      setShown(next)
      const linked = next.result.tax
      setSyncTax(!!linked && !linked.replaces_confirmed && !linked.issues.length
        && !linked.already_assigned && linked.invoice_total === linked.ledger_total)
    } catch (error) {
      setError(String(error))
    } finally {
      setBusy('')
    }
  }
  const commit = async () => {
    if (!shown) return
    setError('')
    setBusy('正在锁定指定关系并重新核对…')
    try {
      const result = await invoke<Review>('joint_assignment_commit', { ...args, previewToken: shown.token, allowReplace, acceptDifference, syncTax })
      onSaved(result, dimension)
    } catch (error) {
      setShown(null)
      setError(String(error))
    } finally {
      setBusy('')
    }
  }
  const describe = (ids: string[], fallback: string) => {
    const names = [...new Set(ids.map(id => byId.get(id)?.voucher).filter(Boolean))]
    return names.length ? names.join('、') : fallback
  }
  const releases = (groups: Group[], active = true) => groups.length > 0 && <details open={active}>
    <summary className="cursor-pointer">{active ? '将释放' : '同步时将释放'} {groups.length} 个冲突组</summary>
    <ul className="max-h-32 overflow-auto">
      {groups.map(g => <li key={g.id} className="py-0.5 break-words">
        {describe(g.ledger_ids, '票侧抵销')} ⇄ {describe(g.invoice_ids, '账侧冲销')}
      </li>)}
    </ul>
  </details>
  return <Dialog open onOpenChange={open => { if (!open && !busy) onClose() }}>
    <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-[46rem]" showCloseButton={!busy}>
      <DialogTitle>批量指定凭证</DialogTitle>
      <DialogDescription>{draft ? '先确认指定关系，再开始自动核对。' : `${dimension === 'tax' ? '销项税' : '收入'}核对 · 按发票号码找回原记录，指定到同一张凭证。`}</DialogDescription>
      <fieldset disabled={!!busy} className="space-y-4 min-w-0">
        {draft && <label className="flex items-center gap-2 text-sm">
          核对口径
          <select className="rounded border bg-background p-1" value={dimension} onChange={e => { setDimension(e.target.value); changeTarget(null) }}>
            {review.files.some(f => f.side === 'income') && <option value="income">收入</option>}
            {review.files.some(f => f.side === 'tax') && <option value="tax">销项税</option>}
          </select>
        </label>}
        <section className="space-y-2">
          <div className="flex items-center justify-between gap-2">
            <label htmlFor="assignment-numbers" className="text-sm font-medium">发票号码</label>
            <Button type="button" size="sm" variant="outline" onClick={() => void importExcel()}>导入 Excel 明细</Button>
          </div>
          {columns.length > 1 && <label className="flex items-center gap-2 text-sm">
            号码列
            <select className="rounded border bg-background p-1" value={column} onChange={e => useColumn(columns, Number(e.target.value))}>
              <option value={-1}>选择发票号码所在列</option>
              {columns.map((c, i) => <option key={i} value={i}>{c.label}（{c.numbers.length} 条）</option>)}
            </select>
          </label>}
          {selectedColumn && <p className="text-xs text-muted-foreground">
            {selectedColumn.label} · 读取 {selectedColumn.numbers.length} 条
            {selectedColumn.invalid_rows.length > 0 && <span className="ml-2 text-destructive">
              {selectedColumn.invalid_rows.length} 行无法读取号码，请核查原表第 {selectedColumn.invalid_rows.slice(0, 12).join('、')}{selectedColumn.invalid_rows.length > 12 ? '…' : ''} 行
            </span>}
          </p>}
          <textarea id="assignment-numbers" value={text} placeholder="从 Excel 复制一列号码粘贴，也可用换行或逗号分隔"
            className="w-full min-h-24 rounded-md border bg-background px-3 py-2 text-sm"
            onChange={e => { setText(e.target.value); invalidate() }} />
        </section>
        <section className="space-y-2">
          <label htmlFor="assignment-voucher" className="text-sm font-medium">目标凭证</label>
          <Input id="assignment-voucher" value={query} placeholder="搜索凭证号或摘要"
            onChange={e => { setQuery(e.target.value); changeTarget(null) }} />
          {!target && keyword && <div className="max-h-48 overflow-auto divide-y rounded border">
            {results.slice(0, 40).map(rows => <button key={rows[0].id} type="button"
              className="block w-full px-3 py-2 text-left hover:bg-secondary"
              onClick={() => changeTarget(rows)}>
              <strong>{rows[0].voucher} · {money(rows.reduce((sum, e) => sum + e.cents, 0))} 元</strong>
              <span className="block text-xs text-muted-foreground break-words">{rows[0].date.slice(0,7)} · {rows[0].file} / {rows[0].sheet} · {rows[0].summary}</span>
            </button>)}
            {!results.length && <p className="p-2 text-sm text-muted-foreground">没有找到对应凭证。</p>}
            {results.length > 40 && <p className="p-2 text-xs text-muted-foreground">输入更完整的凭证号可缩小范围。</p>}
          </div>}
          {target && <details className="rounded border p-2 text-sm">
            <summary className="cursor-pointer">已选 {target[0].voucher} · {ledgerIds.length}/{target.length} 笔分录 · 展开调整</summary>
            <div className="max-h-44 overflow-auto">
              {target.map(e => <label key={e.id} className="flex items-start gap-2 py-1">
                <input type="checkbox" checked={ledgerIds.includes(e.id)} onChange={event => {
                  invalidate()
                  setLedgerIds(ids => event.target.checked ? [...ids, e.id] : ids.filter(id => id !== e.id))
                }} />
                第{e.row}行 · {money(e.cents)} · {e.summary}
              </label>)}
            </div>
          </details>}
        </section>
        {p && <section aria-label="指定预览" className="space-y-2 rounded border p-3 text-sm">
          <p><strong>找回 {p.invoice_ids.length} 张发票 · {p.ledger_ids.length} 笔凭证分录</strong></p>
          <p>发票 {money(p.invoice_total)} 元 · 账套 {money(p.ledger_total)} 元 · 账套减发票 {money(difference)} 元</p>
          {p.zero_tax > 0 && <p>已跳过 {p.zero_tax} 张零税额发票。</p>}
          {p.issues.length > 0 && <div className="text-destructive" role="alert">
            <p>有 {p.issues.length} 个号码需要处理，修改上方清单后重新预览。</p>
            <ul className="max-h-32 overflow-auto">{p.issues.map((issue,i) => <li key={i}>{issue}</li>)}</ul>
          </div>}
          {p.invoice_ids.length > 0 && <details>
            <summary className="cursor-pointer">查看识别出的发票</summary>
            <ul className="max-h-36 overflow-auto">{p.invoice_ids.map(id => {
              const e = byId.get(id)
              return e ? <li key={id}>{e.voucher} · {money(dimension === 'tax' ? e.tax : e.cents)} 元 · {e.party || e.summary}</li> : null
            })}</ul>
          </details>}
          {releases(p.releases)}
          {p.already_assigned && <p>这批发票已指定到该凭证。</p>}
          {p.tax_note && <p className="border-t pt-2">销项税额 · {p.tax_note}</p>}
          {tax && <div className="space-y-2 border-t pt-2">
            {tax.already_assigned && !tax.releases.length
              ? <p className="font-medium">销项税额已按这批发票核销。</p>
              : <label className="flex items-center gap-2 font-medium">
                <input type="checkbox" checked={syncTax} disabled={!!tax.issues.length} onChange={e => {
                  setSyncTax(e.target.checked)
                  setAllowReplace(false)
                  setAcceptDifference(false)
                }} />同步锁定销项税额
              </label>}
            <p>{describe(tax.ledger_ids, '目标凭证')} · {tax.invoice_ids.length} 张发票 · {tax.ledger_ids.length} 笔税额分录</p>
            <p>发票税额 {money(tax.invoice_total)} 元 · 账套税额 {money(tax.ledger_total)} 元 · 账套减发票 {money(taxDifference)} 元</p>
            {tax.zero_tax > 0 && <p>已跳过 {tax.zero_tax} 张零税额发票。</p>}
            {tax.issues.map(issue => <p key={issue} className="text-destructive">{issue}</p>)}
            {!tax.already_assigned && taxDifference !== 0 && !syncTax && <p>税额有差额，勾选同步后可按实际对应关系确认。</p>}
            {tax.replaces_confirmed && !syncTax && <p>销项税额涉及已确认的组，勾选同步后可确认是否替换。</p>}
            {releases(tax.releases, syncTax)}
          </div>}
          {requiresReplacement && <label className="flex items-center gap-2">
            <input type="checkbox" checked={allowReplace} onChange={e => setAllowReplace(e.target.checked)} />确认替换原有的人工或 AI 已确认组
          </label>}
          {requiresDifference && <label className="flex items-center gap-2">
            <input type="checkbox" checked={acceptDifference} onChange={e => setAcceptDifference(e.target.checked)} />按实际对应关系确认，并保留差额
          </label>}
        </section>}
        {error && <p role="alert" className="text-sm text-destructive whitespace-pre-wrap">{error}</p>}
        {busy && <p role="status" className="text-sm">{busy}</p>}
        <div className="flex flex-wrap justify-end gap-2">
          <Button type="button" variant="outline" onClick={onClose}>取消</Button>
          <Button type="button" variant={p ? 'outline' : 'default'} disabled={!numbers.length || !ledgerIds.length}
            onClick={() => void runPreview()}>预览指定结果</Button>
          {p && <Button type="button" disabled={p.issues.length > 0 || !p.invoice_ids.length
            || (requiresReplacement && !allowReplace) || (requiresDifference && !acceptDifference)}
            onClick={() => void commit()}>{draft ? '确认指定并开始核对' : '确认指定并重新核对'}</Button>}
        </div>
      </fieldset>
    </DialogContent>
  </Dialog>
}
