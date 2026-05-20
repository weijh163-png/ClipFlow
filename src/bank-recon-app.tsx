import { useState, useEffect, useRef } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { save, message, ask } from '@tauri-apps/plugin-dialog'
import { writeTextFile } from '@tauri-apps/plugin-fs'

const fmt = (n: number) => n.toLocaleString('zh-CN', { minimumFractionDigits: 2 })

function DropZone({ file, label, onFile, dragRef }: { file: string; label: string; onFile: (v: string) => void; dragRef: React.MutableRefObject<string> }) {
  const [drag, setDrag] = useState(false)
  return (
    <div style={{ flex: 1 }}>
      <div style={{ fontSize: 11, fontWeight: 600, marginBottom: 3 }}>{label}</div>
      <div onDragOver={e => { e.preventDefault(); setDrag(true) }} onDragLeave={e => { e.preventDefault(); setDrag(false) }}
        onDragEnter={() => { dragRef.current = label }} onDrop={e => { e.preventDefault(); setDrag(false); const f = (e.dataTransfer.files[0] as any)?.path; if (f) onFile(f) }}
        onClick={async () => { try { const p = await open({ filters: [{ name: 'Excel/CSV', extensions: ['xlsx', 'xls', 'csv'] }] }); if (p) onFile(Array.isArray(p) ? p[0] ?? '' : p) } catch (e) { } }}
        style={{ border: drag ? '2px dashed #6366f1' : file ? '2px solid #22c55e' : '2px dashed #d4d4d8', borderRadius: 6, padding: '8px 12px', cursor: 'pointer', background: drag ? '#eef2ff' : file ? '#f0fdf4' : '#fafafa', fontSize: 12, color: file ? '#166534' : '#a8a29e', transition: 'all .2s' }}>
        {file ? file.split(/[/\\]/).pop() : `拖放或点击选择 ${label}`}
      </div>
    </div>
  )
}

const S = {
  stmt: { border: '1px solid #e5e7eb', borderRadius: 8, overflow: 'hidden', fontSize: 10 } as const,
  stmtHdr: { background: '#f8fafc', padding: '5px 10px', fontWeight: 600, fontSize: 10, borderBottom: '1px solid #e5e7eb' } as const,
  stmtRow: { padding: '2px 10px', display: 'flex', alignItems: 'center', gap: 4 } as const,
  stmtSec: { padding: '2px 10px', fontSize: 9, fontWeight: 600 } as const,
  warnRow: { padding: '2px 10px', display: 'flex', alignItems: 'center', gap: 4, background: '#fffbeb', borderLeft: '3px solid #f59e0b', cursor: 'pointer' } as const,
  warnLabel: { fontSize: 8, color: '#92400e' } as const,
  btn: { width: '100%', padding: '8px 0', border: 'none', borderRadius: 8, fontSize: 12, fontWeight: 600, cursor: 'pointer' } as const,
}

export default function App() {
  const [fileA, setFileA] = useState(''); const [fileB, setFileB] = useState('')
  const [loading, setLoading] = useState(false); const [result, setResult] = useState<any>(null)
  const [error, setError] = useState(''); const dragRef = useRef('')
  const [selectedGroup, setSelectedGroup] = useState<any>(null)
  const [selectedAlert, setSelectedAlert] = useState<any>(null)
  const [checked, setChecked] = useState<Set<string>>(new Set())
  const [snapshots, setSnapshots] = useState<any[]>([])
  const [showSnaps, setShowSnaps] = useState(false)
  const [carryOver, setCarryOver] = useState<any>(null) // 期初未达数据

  useEffect(() => { getCurrentWindow().onDragDropEvent(ev => { if (ev.payload.type === 'drop' && ev.payload.paths.length > 0) { if (dragRef.current.includes('B') || dragRef.current.includes('银行')) setFileB(ev.payload.paths[0]); else setFileA(ev.payload.paths[0]) } }) }, [])
  useEffect(() => { loadSnaps() }, [])

  const loadSnaps = async () => { try { setSnapshots(await invoke('load_snapshots')) } catch (e) { } }

  const run = async () => {
    if (!fileA || !fileB) { setError('请选择两个文件'); return }
    setLoading(true); setError(''); setResult(null); setSelectedGroup(null); setSelectedAlert(null); setChecked(new Set()); setCarryOver(null)
    try {
      const r = await invoke('run_recon', { fileBook: fileA, fileBank: fileB, opts: { key_col: null, amount_col: null, date_col: null, tolerance: 0.5, date_tolerance: 30 } })
      setResult(r)
      // 诊断默认展开第一个异常
      setTimeout(() => {
        const r2 = r as any
        if (r2.same_amount_groups?.length > 0) setSelectedGroup(r2.same_amount_groups[0])
        else if (r2.refund_alerts?.length > 0) setSelectedAlert(r2.refund_alerts[0])
      }, 100)
    } catch (e: any) { setError(String(e)) }
    setLoading(false)
  }

  const saveSnap = async () => {
    if (!result) return
    const period = new Date().toISOString().slice(0, 7)
    const meta = { period, created_at: new Date().toISOString(), matched_count: result.summary.matched_count, unmatched_count: result.summary.unmatched_book + result.summary.unmatched_bank, match_rate: result.summary.match_rate, bank_balance: 0, book_balance: 0 }
    await invoke('save_snapshot', { period, meta, data: JSON.stringify(result) })
    await loadSnaps(); alert(`已暂存: ${period}`)
  }

  const loadCarryOver = async (snap: any) => {
    try { setCarryOver(JSON.parse(snap.data)); setShowSnaps(false) } catch (e) { }
  }

  const s = result?.summary
  const sameGroups = result?.same_amount_groups || []
  const refundAlerts = result?.refund_alerts || []

  return (
    <div style={{ display: 'flex', flexDirection: 'column', height: '100vh', fontFamily: 'system-ui, sans-serif', background: '#f5f5f5' }}>
      <div style={{ background: '#fff', borderBottom: '1px solid #e5e7eb', padding: '8px 16px', display: 'flex', alignItems: 'center', gap: 12, flexShrink: 0 }}>
        <span style={{ fontWeight: 700, fontSize: 15 }}>银行对账工具</span>
        <div style={{ display: 'flex', gap: 8, flex: 1 }}>
          <DropZone file={fileA} label="来源A：银行科目明细" onFile={setFileA} dragRef={dragRef} />
          <DropZone file={fileB} label="来源B：银行对账单" onFile={setFileB} dragRef={dragRef} />
        </div>
        <button onClick={run} disabled={loading || !fileA || !fileB} style={{ background: loading ? '#d4d4d8' : '#6366f1', color: '#fff', border: 'none', borderRadius: 6, padding: '6px 20px', fontSize: 13, fontWeight: 600, cursor: loading ? 'not-allowed' : 'pointer', whiteSpace: 'nowrap' }}>{loading ? '匹配中...' : '开始对账'}</button>
        {error && <span style={{ color: '#ef4444', fontSize: 11 }}>{error}</span>}
      </div>

      {!s ? (
        <div style={{ flex: 1, display: 'flex', alignItems: 'center', justifyContent: 'center', color: '#a8a29e', fontSize: 13 }}>选择两个文件后点击"开始对账"</div>
      ) : (
        <div style={{ flex: 1, display: 'flex', gap: 10, padding: 10, overflow: 'hidden', minHeight: 0 }}>
          <div style={{ flex: 1.5, display: 'flex', flexDirection: 'column', gap: 8, overflowY: 'auto' }}>
            {/* Stats */}
            <div style={{ display: 'flex', gap: 8 }}>
              {[{ l: '已匹配', v: s.matched_count, bg: '#dcfce7', c: '#166534' }, { l: '企业未达', v: s.unmatched_book, bg: '#fef3c7', c: '#92400e' }, { l: '银行未达', v: s.unmatched_bank, bg: '#dbeafe', c: '#1e40af' }, { l: '匹配率', v: s.match_rate + '%', bg: '#f1f5f9', c: '#475569' }].map(x => (
                <div key={x.l} style={{ background: x.bg, borderRadius: 6, padding: '5px 12px', textAlign: 'center' }}><div style={{ fontSize: 18, fontWeight: 700, color: x.c }}>{x.v}</div><div style={{ fontSize: 9, color: x.c }}>{x.l}</div></div>
              ))}
            </div>

            {/* 期初未达（调入历史快照后显示） */}
            {carryOver && (
              <div style={{ ...S.stmt, border: '2px solid #f59e0b' }}>
                <div style={{ ...S.stmtHdr, background: '#fef3c7', fontWeight: 700, display: 'flex', justifyContent: 'space-between' }}>
                  <span>📋 期初未达 — {carryOver.meta?.period || '历史'}结转 ({carryOver.summary?.unmatched_book + carryOver.summary?.unmatched_bank || 0}笔未核销)</span>
                  <button onClick={() => setCarryOver(null)} style={{ background: 'none', border: 'none', cursor: 'pointer', fontSize: 14 }}>✕</button>
                </div>
                <div style={{ ...S.stmtSec, background: '#f0fdf4', color: '#166534' }}>+ 企业已收银行未收 ({carryOver.unmatched_book?.filter((x: any) => x.amount > 0).length || 0})</div>
                {carryOver.unmatched_book?.filter((x: any) => x.amount > 0).map((it: any, i: number) => (
                  <div key={i} style={S.stmtRow}><span style={{ fontSize: 9, color: '#a8a29e' }}>来源: {carryOver.meta?.period || '-'}</span><span style={{ flex: 1, fontSize: 10 }}>{it.counterparty || it.summary}</span><span style={{ fontWeight: 600, fontSize: 10 }}>¥{fmt(it.amount)}</span></div>
                ))}
                <div style={{ ...S.stmtSec, background: '#fef2f2', color: '#dc2626' }}>- 企业已付银行未付 ({carryOver.unmatched_book?.filter((x: any) => x.amount < 0).length || 0})</div>
                {carryOver.unmatched_book?.filter((x: any) => x.amount < 0).map((it: any, i: number) => (
                  <div key={i} style={S.stmtRow}><span style={{ fontSize: 8, color: '#a8a29e', width: 35 }}>{it.date}</span><span style={{ flex: 1, fontSize: 10 }}>{it.summary}</span><span style={{ fontWeight: 600, fontSize: 10 }}>¥{fmt(Math.abs(it.amount))}</span></div>
                ))}
              </div>
            )}

            {/* BRS Dual */}
            <div style={{ display: 'flex', gap: 8 }}>
              {[{
                title: '银行对账单调节', secs: [
                  { bg: '#f0fdf4', c: '#166534', label: '+ 企业已收，银行未收', items: result.unmatched_book?.filter((x: any) => x.amount > 0) || [] },
                  { bg: '#fef2f2', c: '#dc2626', label: '- 企业已付，银行未付', items: result.unmatched_book?.filter((x: any) => x.amount < 0) || [] },
                ]
              }, {
                title: '企业账面调节', secs: [
                  { bg: '#fef2f2', c: '#dc2626', label: '± 银行已收，企业未收', items: result.unmatched_bank?.filter((x: any) => x.amount > 0) || [] },
                  { bg: '#fef2f2', c: '#dc2626', label: '± 银行已付，企业未付', items: result.unmatched_bank?.filter((x: any) => x.amount < 0) || [] },
                ]
              }].map((col, ci) => (
                <div key={ci} style={{ flex: 1, ...S.stmt }}>
                  <div style={S.stmtHdr}>{col.title}</div>
                  {col.secs.map((sec, si) => (
                    <div key={si}>
                      <div style={{ ...S.stmtSec, background: sec.bg, color: sec.c }}>{sec.label} ({sec.items.length})</div>
                      {sec.items.map((it: any, i: number) => {
                        const isWarn = it.warn_label
                        const g = isWarn ? sameGroups.find((g: any) => g.book_items?.some((bi: any) => bi.date === it.date && Math.abs(bi.amount - it.amount) < 0.01) || g.bank_items?.some((bi: any) => bi.date === it.date && Math.abs(bi.amount - it.amount) < 0.01)) : null
                        return (
                          <div key={i} style={isWarn ? { ...S.warnRow, background: selectedGroup === g ? '#fef3c7' : '#fffbeb' } : S.stmtRow}
                            onClick={() => { if (isWarn && g) { setSelectedGroup(g); setSelectedAlert(null) } }}>
                            <span style={{ fontSize: 8, color: '#a8a29e', width: 35 }}>{it.date}</span>
                            <span style={{ flex: 1, fontSize: 10 }}>{it.summary || it.counterparty}</span>
                            <span style={{ fontWeight: 600, fontSize: 10 }}>¥{fmt(Math.abs(it.amount))}</span>
                            {isWarn ? <span style={S.warnLabel}>{it.warn_label}</span> : <span style={{ fontSize: 8, color: '#22c55e', width: 20 }}>✓</span>}
                          </div>
                        )
                      })}
                    </div>
                  ))}
                </div>
              ))}
            </div>

            {/* Refund alerts */}
            {refundAlerts.map((ra: any, i: number) => (
              <div key={i} style={{ ...S.warnRow, padding: '6px 10px', borderRadius: 6, background: selectedAlert === ra ? '#fef3c7' : '#fffbeb', border: '1px solid #fcd34d' }} onClick={() => { setSelectedAlert(ra); setSelectedGroup(null) }}>
                <span style={{ fontSize: 11 }}>⚠</span><span style={{ fontSize: 10 }}><b>疑似退款重付</b> — {ra.diagnosis}</span><span style={{ fontSize: 9, color: '#6366f1', marginLeft: 'auto' }}>查看详情→</span>
              </div>
            ))}
          </div>

          {/* RIGHT panel */}
          <div style={{ flex: 0.7, display: 'flex', flexDirection: 'column', gap: 6, overflowY: 'auto', minWidth: 280 }}>
            {/* Diagnosis — default expanded */}
            {(selectedGroup || selectedAlert) && (
              <div style={{ border: '1px solid #fcd34d', borderRadius: 8, overflow: 'hidden', background: '#fffbeb' }}>
                <div style={{ background: '#fef3c7', padding: '6px 10px', fontWeight: 600, fontSize: 11, display: 'flex', justifyContent: 'space-between' }}>
                  <span>🔍 {selectedGroup ? `同金额比对 — ¥${fmt(selectedGroup.amount)}` : '退款重付详情'}</span>
                  <button onClick={() => { setSelectedGroup(null); setSelectedAlert(null); setChecked(new Set()) }} style={{ background: 'none', border: 'none', cursor: 'pointer', fontSize: 14 }}>✕</button>
                </div>
                <div style={{ padding: '6px 8px' }}>
                  <div style={{ background: '#fff', border: '1px solid #fcd34d', borderRadius: 6, padding: '6px 10px', marginBottom: 8 }}>
                    <div style={{ fontWeight: 600, color: '#92400e', fontSize: 11, marginBottom: 4 }}>📋 异常诊断</div>
                    <div style={{ fontSize: 10, lineHeight: 1.5 }}><b>问题：</b>{selectedGroup ? selectedGroup.diagnosis : selectedAlert?.diagnosis}</div>
                    <div style={{ fontSize: 10, lineHeight: 1.5, marginTop: 2 }}><b>原因：</b>{selectedGroup?.cause || '银行流水一进一出多笔,企业只记了一笔'}</div>
                    <div style={{ fontSize: 10, lineHeight: 1.5, marginTop: 2 }}><b>处理：</b>{selectedGroup?.suggestion || '补录退款入账+二次付款2张凭证'}</div>
                  </div>
                  {(selectedGroup || selectedAlert) && (
                    <>
                      <div style={{ fontSize: 9, fontWeight: 600, marginBottom: 2 }}>📋 企业科目明细</div>
                      <table style={{ width: '100%', fontSize: 9, borderCollapse: 'collapse', marginBottom: 6 }}>
                        <thead><tr style={{ background: '#f8fafc' }}>{['日期', '凭证号', '摘要', '金额'].map(c => <th key={c} style={{ textAlign: 'left', padding: '3px 6px', fontSize: 9, fontWeight: 600 }}>{c}</th>)}</tr></thead>
                        <tbody>{(selectedGroup?.book_items || selectedAlert?.book_items || []).map((it: any, i: number) => (
                          <tr key={i} style={{ borderTop: '1px solid #f1f5f9', background: i === 0 ? '#fef2f2' : 'transparent' }}>
                            <td style={{ padding: '3px 6px' }}>{it.date}</td><td style={{ padding: '3px 6px' }}>{it.voucher_no}</td><td style={{ padding: '3px 6px' }}>{it.summary}</td><td style={{ padding: '3px 6px', textAlign: 'right' }}>{fmt(it.amount)}</td>
                          </tr>
                        ))}</tbody>
                      </table>
                      <div style={{ fontSize: 9, fontWeight: 600, marginBottom: 2 }}>🏦 银行流水 — 智能提取备注</div>
                      <table style={{ width: '100%', fontSize: 9, borderCollapse: 'collapse', marginBottom: 6 }}>
                        <thead><tr style={{ background: '#f8fafc' }}>{['日期', '收付款人', '提取备注', '金额'].map(c => <th key={c} style={{ textAlign: 'left', padding: '3px 6px', fontSize: 9, fontWeight: 600 }}>{c}</th>)}</tr></thead>
                        <tbody>{(selectedGroup?.bank_items || selectedAlert?.bank_items || []).map((it: any, i: number) => (
                          <tr key={i} style={{ borderTop: '1px solid #f1f5f9', background: i === 0 ? '#fef2f2' : 'transparent' }}>
                            <td style={{ padding: '3px 6px' }}>{it.date}</td><td style={{ padding: '3px 6px' }}>{it.counterparty}</td><td style={{ padding: '3px 6px', color: '#6366f1' }}>{it.extracted_remark}</td><td style={{ padding: '3px 6px', textAlign: 'right' }}>{fmt(it.amount)}</td>
                          </tr>
                        ))}</tbody>
                      </table>
                      <div style={{ display: 'flex', flexDirection: 'column', gap: 2, marginBottom: 6 }}>
                        {(selectedGroup?.book_items || []).map((it: any, i: number) => (
                          <label key={i} style={{ fontSize: 9, display: 'flex', alignItems: 'center', gap: 4, cursor: 'pointer' }}>
                            <input type="checkbox" checked={checked.has(`${it.date}-${it.amount}`)} onChange={() => { const n = new Set(checked); n.has(`${it.date}-${it.amount}`) ? n.delete(`${it.date}-${it.amount}`) : n.add(`${it.date}-${it.amount}`); setChecked(n) }} />
                            {it.summary} ¥{fmt(it.amount)}
                          </label>
                        ))}
                      </div>
                      <button onClick={() => { setResult((prev: any) => { const n = { ...prev }; n.same_amount_groups = n.same_amount_groups.filter((g: any) => g !== selectedGroup); n.summary.matched_count += checked.size; return n }); setChecked(new Set()); setSelectedGroup(null) }} style={{ ...S.btn, background: '#6366f1', color: '#fff', fontSize: 11 }}>✅ 确认手工匹配 ({checked.size})</button>
                    </>
                  )}
                </div>
              </div>
            )}

            {/* Matched list */}
            {result.matched.length > 0 && (
              <div style={{ border: '1px solid #e5e7eb', borderRadius: 8, overflow: 'hidden' }}>
                <div style={{ background: '#f8fafc', padding: '5px 10px', fontWeight: 600, fontSize: 10 }}>已匹配明细 ({result.matched.length})</div>
                <div style={{ padding: '4px 8px', fontSize: 8, maxHeight: 100, overflowY: 'auto' }}>
                  {result.matched.slice(0, 50).map((m: any, i: number) => (
                    <div key={i} style={{ padding: '1px 0' }}>{m.details} ¥{fmt(m.book_amount)}</div>
                  ))}
                </div>
              </div>
            )}

            {/* Actions */}
            <button onClick={run} style={{ ...S.btn, background: '#6366f1', color: '#fff' }}>🔄 重新匹配</button>

            {/* Snapshots */}
            <div>
              <button onClick={() => setShowSnaps(!showSnaps)} style={{ ...S.btn, background: '#f1f5f9', color: '#475569', fontSize: 11, display: 'flex', justifyContent: 'space-between', padding: '8px 12px' }}>
                <span>📂 历史快照</span><span style={{ fontSize: 10, color: '#94a3b8' }}>({snapshots.length})</span>
              </button>
              {showSnaps && (
                <div style={{ border: '1px solid #e5e7eb', borderRadius: 8, marginTop: 4, overflow: 'hidden' }}>
                  {snapshots.length === 0 ? <div style={{ padding: 8, fontSize: 10, color: '#a8a29e' }}>暂无快照</div> :
                    snapshots.map((snap: any, i: number) => (
                      <div key={i} style={{ padding: '6px 10px', borderBottom: '1px solid #f1f5f9', display: 'flex', alignItems: 'center', gap: 8, fontSize: 10 }}>
                        <span style={{ fontWeight: 600 }}>{snap.meta.period}</span>
                        <span style={{ color: '#a8a29e', fontSize: 9 }}>匹配率 {snap.meta.match_rate}%</span>
                        <span style={{ color: '#a8a29e', fontSize: 9 }}>未达 {snap.meta.unmatched_count}笔</span>
                        <button onClick={() => loadCarryOver(snap)} style={{ marginLeft: 'auto', background: '#6366f1', color: '#fff', border: 'none', borderRadius: 4, padding: '2px 8px', fontSize: 10, cursor: 'pointer' }}>调入本期</button>
                      </div>
                    ))}
                </div>
              )}
            </div>

            <button onClick={saveSnap} disabled={!result} style={{ ...S.btn, background: result ? '#f59e0b' : '#e5e7eb', color: '#fff', fontSize: 11 }}>💾 暂存本期</button>
            <button onClick={async () => {
              if (!result) return
              let csv = '类型,日期,凭证号/对方户名,摘要,金额,提取备注\n'
              for (const m of result?.matched || []) csv += `已匹配,,,"${m.details}",${fmt(m.book_amount)},\n`
              for (const it of result?.unmatched_book || []) csv += `企业未达,${it.date},${it.voucher_no},${it.summary},${fmt(it.amount)},\n`
              for (const it of result?.unmatched_bank || []) csv += `银行未达,${it.date},${it.counterparty},${it.summary},${fmt(it.amount)},${it.extracted_remark}\n`
              try { const p = await save({ defaultPath: '对账报告.csv', filters: [{ name: 'CSV', extensions: ['csv'] }] }); if (p) { await writeTextFile(p, csv) } } catch (e) { }
            }} disabled={!result} style={{ ...S.btn, background: '#22c55e', color: '#fff', fontSize: 11 }}>📥 导出 Excel</button>
          </div>
        </div>
      )}
    </div>
  )
}
