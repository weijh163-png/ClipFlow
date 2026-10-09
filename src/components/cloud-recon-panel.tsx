import React, { useState } from 'react'
import { invoke } from '@tauri-apps/api/core'

const money = (cents: number) => (cents / 100).toLocaleString('zh-CN', { minimumFractionDigits: 2, maximumFractionDigits: 2 })
const colors = ['#EFF6FF', '#FAF5FF', '#F0FDFA', '#FFF7ED']
const button: React.CSSProperties = { border: '1px solid #CBD5E1', borderRadius: 6, padding: '6px 10px', background: '#fff', cursor: 'pointer', fontSize: 12 }
function LocalLearning({ sessionId, busy, blocked, onDecision, onSave }: { sessionId: string; busy: boolean; blocked: boolean; onDecision: (id: string, action: string) => Promise<void>; onSave: (id: string, full: string, alias: string, kind: string) => void }) {
  const [query, setQuery] = useState('')
  const [page, setPage] = useState<any>(null)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const search = async (offset = 0) => {
    setLoading(true); setError('')
    try { setPage(await invoke('cloud_recon_local_matches', { sessionId, query, offset })) }
    catch (e) { setError(String(e)) }
    finally { setLoading(false) }
  }
  return <details style={{ marginTop: 12 }}><summary>从本地已匹配记录学习单位 / 项目关系</summary>
    <p>搜索已匹配的付款人、项目名称或凭证号，复核原交易后可保存关系。</p>
    <input aria-label="搜索已匹配主体或项目" placeholder="如：安工大" value={query} onChange={e => setQuery(e.target.value)} disabled={busy || loading} />
    <button style={button} disabled={busy || loading || query.trim().length < 2} onClick={() => search()}>搜索已匹配记录</button>
    {error && <p role="alert">{error}</p>}
    {page && <p>共 {page.total} 组，本页显示 {page.items.length} 组。</p>}
    {page?.items.map((d: any) => <div key={d.id} style={{ marginTop: 10, padding: 10, background: '#F8FAFC', borderRadius: 8 }}>
      <b>{d.id} · {d.status === 'confirmed' ? '已人工复核' : '待人工复核'}</b><p>{d.equation}</p>
      {[...d.book_items, ...d.bank_items].map((r: any) => <p key={r.id}>{r.id} · {r.date} · {r.counterparty} · {r.summary} · ¥{money(r.cents)}{r.source && ` · ${r.source.sheet}第${r.source.row}行`}</p>)}
      <p>{d.validation}</p>
      <button style={button} disabled={busy || loading || blocked} onClick={async () => { await onDecision(d.id, d.status === 'confirmed' ? 'forget_local' : 'confirm_local'); await search(page.offset) }}>{d.status === 'confirmed' ? '撤回学习确认' : '核实原匹配'}</button>
      {d.status === 'confirmed' && <AliasForm decision={d} busy={busy || loading || blocked} onSave={onSave} />}
    </div>)}
    {page && <div style={{ marginTop: 8 }}><button disabled={busy || loading || page.offset === 0} onClick={() => search(Math.max(0, page.offset - 20))}>上一页</button><button disabled={busy || loading || page.offset + page.items.length >= page.total} onClick={() => search(page.offset + 20)}>下一页</button></div>}
  </details>
}
function AliasForm({ decision, busy, onSave }: { decision: any; busy: boolean; onSave: (id: string, full: string, alias: string, kind: string) => void }) {
  const suggested = decision.aliases?.[0]
  const [full, setFull] = useState(suggested?.full_name || decision.bank_items.find((r: any) => r.counterparty)?.counterparty || '')
  const [alias, setAlias] = useState(suggested?.alias || '')
  const [kind, setKind] = useState(suggested?.kind || 'party_alias')
  return <details style={{ marginTop: 10 }}><summary>学习付款人简称 / 项目关系</summary>
    <p>例如“安徽工业大学 ↔ 安工大”。全称须来自对方名称，简称或项目名须在本组原始摘要中出现。保存后回放历史，有两组独立已确认交易支持且无冲突才启用。</p>
    <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8 }}>
      <input aria-label={`单位全称 ${decision.id}`} placeholder="单位全称" value={full} onChange={e => setFull(e.target.value)} disabled={busy} />
      <select aria-label={`关系类型 ${decision.id}`} value={kind} onChange={e => setKind(e.target.value)} disabled={busy}><option value="party_alias">单位简称</option><option value="project">备注项目名</option></select>
      <input aria-label={`简称或项目名 ${decision.id}`} placeholder="如：安工大" value={alias} onChange={e => setAlias(e.target.value)} disabled={busy} />
      <button style={button} disabled={busy || !full.trim() || !alias.trim()} onClick={() => onSave(decision.id, full, alias, kind)}>保存关系并回放</button>
    </div>
  </details>
}
export function CloudReconPanel({ report, busy, progress, error, rules, onDecision, onToggleRule, onLearnAlias }: {
  report: any; busy: boolean; progress: string; error: string; rules: any[];
  onDecision: (id: string, action: string) => Promise<void>; onToggleRule: (id: string, enabled: boolean) => void;
  onLearnAlias: (id: string, full: string, alias: string, kind: string) => void;
}) {
  const labels: Record<string, string> = { applied: 'AI已匹配 · 待人工复核', confirmed: '已人工确认', pending: '待确认 · 尚未核销', invalid: '未通过本地校验', rejected: '已撤销 / 拒绝', local_review: '原本地匹配待复核' }
  return <section aria-label="全量云端分析" style={{ padding: 14, border: '1px solid #C4B5FD', borderRadius: 10, background: '#fff', fontSize: 12 }}>
    <strong style={{ fontSize: 14 }}>全量云端分析与规则学习</strong>
    {busy && <p role="status">{progress || '正在处理，请稍候…'}</p>}
    {error && <p role="alert" style={{ color: '#B91C1C', whiteSpace: 'pre-wrap' }}>{error}</p>}
    {report && <>
      <p>{report.provider} / {report.model} · {report.status === 'completed' ? '分析完成' : report.status === 'partial' ? '部分分片完成，已验证结果保留' : '分析未完成，本地结果保留'}</p>
      <p>已解析交易：企业 {report.total_book} 条、银行 {report.total_bank} 条；已完成分片覆盖：企业 {report.sent_book} 条、银行 {report.sent_bank} 条。原表读取和计算工具调用 {report.tool_audit?.filter((a: any) => a.name && a.name !== 'rejected_final').length || 0} 次。</p>
      <p>关系适用范围：{report.scope || '旧任务'}。上传包含交易明细及复核读取的原始表格内容。</p>
      {(report.parser_errors?.length > 0 || report.parse_findings?.length > 0) && <div role="alert" style={{ background: '#FEF2F2', color: '#991B1B', padding: 10 }}><b>原表解析待核实：已暂停自动核销及确认，请修复后重新导入。</b>{report.parser_errors?.map((v: string, i: number) => <p key={i}>{v}</p>)}{report.parse_findings?.map((v: any, i: number) => <p key={i}>{v.side === 'book' ? '企业' : '银行'} · {v.sheet} 第{v.row}行：{v.reason}</p>)}</div>}
      <p>已应用 {report.applied_groups} 组 · 待确认 {report.pending_groups} 组 · 原匹配待复核 {report.flagged_local_groups} 组。结果已同步到下方对账统计和未匹配明细。</p>
      {report.error && <p role="alert" style={{ color: '#B91C1C' }}>{report.error}</p>}
      <p style={{ color: '#64748B' }}>以展开后的原始字段为准。AI说明可能有误；核实后点击“确认并验证学习”，有原文证据的关系先保存为候选，历史回放通过才启用。可随时撤销或停用。</p>
      {[...(report.decisions || []), ...(report.flagged_local || [])].map((d: any, index: number) => <details key={d.id} open={d.status === 'pending' || d.status === 'local_review'} style={{ background: colors[index % colors.length], borderRadius: 8, padding: 10, marginTop: 8 }}>
        <summary style={{ cursor: 'pointer', fontWeight: 600 }}>{d.id} · {labels[d.status] || d.status} · 企业 {d.book_items.length} 笔 / 银行 {d.bank_items.length} 笔 · ¥{money(d.book_items.reduce((n: number, r: any) => n + r.cents, 0))}</summary>
        <div style={{ marginTop: 8, display: 'grid', gap: 8, gridTemplateColumns: 'repeat(auto-fit,minmax(220px,1fr))' }}>
          {[['企业原始记录', d.book_items], ['银行原始记录', d.bank_items]].map(([title, rows]: any) => <div key={title}><strong>{title}</strong>{rows.map((r: any) => <div key={r.id} style={{ padding: '6px 0', borderBottom: '1px solid #CBD5E1', overflowWrap: 'anywhere' }}>{r.date} · {r.voucher || r.id} · {r.direction === 'in' ? '收入' : '支出'} · ¥{money(r.cents)}<br />{r.summary || '无摘要'}<br />{r.counterparty || '原表未提供对方名称'}
            {r.source && <details><summary>原表：{r.source.sheet} 第{r.source.row}行</summary><p>{r.source.direction_basis}</p><div style={{ maxHeight: 200, overflow: 'auto' }}>{r.source.cells.map((cell: string, i: number) => <div key={i}>第{r.source.column_start + i}列 · {r.source.headers[i] || '无列名'}：{cell || '（空）'}</div>)}</div></details>}
          </div>)}</div>)}
        </div>
        <p><b>本地校验：</b>{d.validation}</p>
        {d.equation && <p style={{ overflowWrap: 'anywhere' }}><b>程序计算等式：</b>{d.equation}</p>}
        {d.aliases?.length > 0 && <p>AI关系候选（待证据验证）：{d.aliases.map((a: any) => `${a.full_name} ↔ ${a.alias}`).join('；')}</p>}
        <p style={{ color: '#64748B' }}><b>AI说明（需复核，置信度 {Math.round(d.confidence * 100)}%）：</b>{d.reason}</p>
        <div style={{ display: 'flex', gap: 8 }}>
          {['pending', 'applied'].includes(d.status) && <button style={button} disabled={busy || !!report.parser_errors?.length || !!report.parse_findings?.length} onClick={() => onDecision(d.id, 'confirm')}>确认并验证学习 {d.id}</button>}
          {['applied', 'confirmed'].includes(d.status) && <button style={button} disabled={busy} onClick={() => onDecision(d.id, 'undo')}>撤销匹配 {d.id}</button>}
          {d.status === 'pending' && <button style={button} disabled={busy} onClick={() => onDecision(d.id, 'reject')}>拒绝建议 {d.id}</button>}
          {d.status === 'local_review' && <button style={button} disabled={busy || !!report.parser_errors?.length || !!report.parse_findings?.length} onClick={() => onDecision(d.id, 'restore_local')}>核实并恢复原匹配 {d.id}</button>}
        </div>
        {d.status === 'confirmed' && <AliasForm decision={d} busy={busy} onSave={onLearnAlias} />}
      </details>)}
      {report.issues?.length > 0 && <details style={{ marginTop: 10 }}><summary>云端审阅提示（{report.issues.length}）</summary><ul>{report.issues.map((v: string, i: number) => <li key={i}>{v}</li>)}</ul></details>}
      <details style={{ marginTop: 10 }}><summary>任务追溯</summary><p>任务：{report.session_id}<br />数据指纹：{report.dataset_id}</p></details>
      {!!report.tool_audit?.length && <details><summary>分片、模型与计算记录</summary>{report.tool_audit.map((a: any, i: number) => <p key={i}>{a.event === 'model_response' ? `模型 ${a.model} · 第 ${a.round} 轮` : a.event === 'batch_start' ? `分片 ${a.batch} · ${a.rows} 行 · ${Math.ceil(a.payload_bytes / 1024)} KB` : a.event === 'batch_completed' ? `分片 ${a.batch} 完成 · 累计 ${a.covered} 行` : a.event === 'batch_summary' ? `分片${a.complete ? '全部' : '部分'}完成 · ${a.covered_records}/${a.total_records} 行` : a.event === 'batch_failed' ? `分片 ${a.batch} 未完成：${a.error}` : `${a.name} · ${a.success ? '执行成功' : '参数或校验未通过'} · ${JSON.stringify(a.arguments)}`}</p>)}</details>}
      <LocalLearning key={report.session_id} sessionId={report.session_id} busy={busy} blocked={!!report.parser_errors?.length || !!report.parse_findings?.length} onDecision={onDecision} onSave={onLearnAlias} />
    </>}
    <details style={{ marginTop: 12 }}><summary>已学习规则（{rules.length}）</summary>
      <p>学习单位全称与简称/项目名的关系，按企业/账户隔离。两组独立已确认交易支持且无冲突才启用；金额、方向和防重复核销约束始终有效；日期保留原值，做账与到账滞后仅作提示。</p>
      {rules.length === 0 && <p>尚无规则。信息不足的摘要不会生成泛化规则。</p>}
      {rules.map((r: any) => <div key={r.id} style={{ padding: '8px 0', borderTop: '1px solid #E2E8F0' }}><label><input type="checkbox" checked={r.enabled} disabled={busy || (!r.enabled && (!r.full_name || r.replay_passes < 2 || r.replay_conflicts > 0))} onChange={e => onToggleRule(r.id, e.target.checked)} />启用规则 · v{r.version}</label><div>{r.scope} · {r.direction === 'in' ? '收入' : '支出'}<br />{r.full_name ? `${r.full_name} ↔ ${r.alias}（${r.kind === 'project' ? '项目关系' : '单位简称'}）` : `${r.book_summary} → ${(r.bank_parties || []).join(' + ')}`}<br />{r.replay_status || '旧规则待验证'} · 支持 {r.replay_passes || 0} 组 · 冲突 {r.replay_conflicts || 0} 组{r.user_disabled && ' · 已手动停用'}</div></div>)}
    </details>
  </section>
}
