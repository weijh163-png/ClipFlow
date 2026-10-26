import React, { useState } from 'react'
import './cloud-recon-panel.css'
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
      {[...d.book_items, ...d.bank_items].map((r: any) => <p key={r.id}>{r.voucher || (d.book_items.some((b: any) => b.id === r.id) ? '原表未提供凭证号' : r.id)} · {r.date} · {r.counterparty} · {r.summary} · ¥{money(r.cents)}{r.source && ` · ${r.source.sheet}第${r.source.row}行`}</p>)}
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
  const decisions = [...(report?.decisions || []), ...(report?.flagged_local || [])]
    .filter((d: any, i: number, all: any[]) => all.findIndex(x => x.id === d.id) === i)
  const attention = decisions.filter(d => ['pending', 'local_review', 'invalid'].includes(d.status))
  const history = decisions.filter(d => !['pending', 'local_review', 'invalid'].includes(d.status))
  const blocked = !!report?.parser_errors?.length || !!report?.parse_findings?.length
  // V4.0 §07：“已提交”不等于“已有效审阅”，状态口径必须分开显示。
  const settled = ['completed', 'completed_verified', 'pending_review'].includes(report?.status || '')
  const reviewed = ['completed', 'completed_verified'].includes(report?.status || '')
  // V5.1 §2.3：completed_verified 只表示"本轮规定的工作单元已执行并校验了找到的匹配"，
  // 绝不能被读成"全部交易已成功核销/无未匹配差异"。
  const statusLabel = (status?: string) => status === 'completed_verified' ? '本轮工作单元已执行并通过校验'
    : status === 'pending_review' ? '云端未产出可确认结论'
    : status === 'partial' ? '部分批次未完成'
    : status === 'failed' ? '云端复核失败'
    : status === 'completed' ? '复核完成' : '尚未全部完成'
  const labels: Record<string, string> = { applied: '已应用', confirmed: '已确认', pending: '待确认', invalid: '校验未通过', rejected: '已撤销 / 拒绝', local_review: '原匹配待复核' }
  // V5.1 §2.3 / §2.5：六个口径必须分开计数，不允许用"发现 2 组"暗示全面结账。
  const totalRows = (report?.total_book || 0) + (report?.total_bank || 0)
  const reviewedRows = (report?.sent_book || 0) + (report?.sent_bank || 0)
  const unmatchedRows = (report?.unmatched_book || 0) + (report?.unmatched_bank || 0)
  const pendingGroups = attention.filter(d => d.status === 'pending').length
  const validGroups = decisions.filter(d => ['applied', 'confirmed'].includes(d.status)).length
  const limitedOrFailed = (report?.limited_records || 0) + (report?.unreviewed_records || 0)
  const notFullyReviewed = report?.status === 'partial'
    || report?.status === 'pending_review'
    || !!report?.capacity_exceeded
    || (report?.unreviewed_records || 0) > 0
    || (report?.limited_records || 0) > 0
  const aiIndependent = typeof report?.ai_independent_groups === 'number' ? report.ai_independent_groups : null
  const hintAssisted = typeof report?.local_hint_groups === 'number' ? report.local_hint_groups : null
  const total = (rows: any[]) => rows.reduce((n, r) => n + r.cents, 0)
  const renderDecision = (d: any) => {
    const color = colors[decisions.findIndex(x => x.id === d.id) % colors.length]
    return <article key={d.id} className="cloud-match" aria-label={`${labels[d.status] || d.status} ${d.id}`} style={{ '--match-color': color } as React.CSSProperties}>
      <div className="cloud-match-heading"><b>{[...new Set(d.book_items.map((r: any) => r.voucher).filter(Boolean))].join('、') || d.id}</b><span className="cloud-status">{labels[d.status] || d.status}</span><span className="cloud-muted">账套 {d.book_items.length} 笔 ↔ 银行 {d.bank_items.length} 笔{d.candidate_source === 'local_hint_assisted' ? ' · 本地线索辅助' : d.candidate_source === 'ai_independent' ? ' · AI独立发现' : ''}</span></div>
      <div className="cloud-pair-grid">
        {([['账套记录', d.book_items], ['银行流水', d.bank_items]] as [string, any[]][]).map(([title, rows]) => <div key={title} className="cloud-pair-side">
          <div className="cloud-side-heading"><b>{title}</b><strong>¥{money(total(rows))}</strong></div>
          <div className="cloud-rows">{rows.map((r: any) => <div key={r.id} className="cloud-transaction">
            <div className="cloud-transaction-meta"><span>{r.date} · {r.direction === 'in' ? '收入' : '支出'}</span><b>¥{money(r.cents)}</b></div>
            {title === '账套记录' ? <>
              <strong className="cloud-voucher">凭证号：{r.voucher || '原表未提供凭证号'}</strong>
              <div className="cloud-ledger-summary">摘要：{r.summary || '原表未提供摘要'}</div>
              {r.counterparty && <div className="cloud-transaction-note" title={r.counterparty}>{r.counterparty}</div>}
            </> : <><div className="cloud-transaction-name" title={r.counterparty || r.summary}>{r.counterparty || r.summary || '未提供摘要'}</div>
              {r.counterparty && r.summary && <div className="cloud-transaction-note" title={r.summary}>{r.summary}</div>}</>}
          </div>)}</div>
        </div>)}
      </div>
      <div className="cloud-match-footer"><span className="cloud-validation">{d.validation || '请核实对应关系'}</span>
        <div className="cloud-actions">
          {['pending', 'applied'].includes(d.status) && <button style={button} className="cloud-primary" disabled={busy || blocked} onClick={() => onDecision(d.id, 'confirm')}>确认匹配</button>}
          {['applied', 'confirmed'].includes(d.status) && <button style={button} disabled={busy} onClick={() => onDecision(d.id, 'undo')}>撤销匹配</button>}
          {d.status === 'pending' && <button style={button} disabled={busy} onClick={() => onDecision(d.id, 'reject')}>不采用</button>}
          {d.status === 'local_review' && <button style={button} disabled={busy || blocked} onClick={() => onDecision(d.id, 'restore_local')}>恢复原匹配</button>}
        </div>
      </div>
      <details className="cloud-evidence"><summary>查看依据与原表</summary>
        {d.equation && <p><b>金额等式：</b>{d.equation}</p>}
        <p><b>AI说明：</b>{d.reason || '未提供说明'}</p>
        <div className="cloud-pair-grid">{([['账套原表', d.book_items], ['银行原表', d.bank_items]] as [string, any[]][]).map(([title, rows]) => <div key={title}><b>{title}</b>{rows.map((r: any) => <div key={r.id}>
          <p>{r.date} · {r.voucher || (title === '账套原表' ? '原表未提供凭证号' : r.id)} · ¥{money(r.cents)}<br />{r.counterparty}<br />{r.summary}</p>
          {r.source && <details><summary>{r.source.sheet} 第 {r.source.row} 行</summary><p>{r.source.direction_basis}</p><div className="cloud-source-cells">{r.source.cells.map((cell: string, i: number) => <div key={i}>第{r.source.column_start + i}列 · {r.source.headers[i] || '无列名'}：{cell || '（空）'}</div>)}</div></details>}
        </div>)}</div>)}</div>
        {d.aliases?.length > 0 && <p>待验证关系：{d.aliases.map((a: any) => `${a.full_name} ↔ ${a.alias}`).join('；')}</p>}
        {d.status === 'confirmed' && <AliasForm decision={d} busy={busy || blocked} onSave={onLearnAlias} />}
      </details>
    </article>
  }
  return <section aria-label="全量云端分析" className="cloud-review">
    <div className="cloud-review-heading"><strong>AI辅助增强结果</strong><span className="cloud-muted">{busy ? '正在核对' : report ? statusLabel(report.status) : ''}</span>
      {report && <span className="cloud-overview">待确认 <b>{pendingGroups}</b> 组 · 已应用 / 确认 <b>{validGroups}</b> 组{aiIndependent !== null && <> · AI独立发现 <b>{aiIndependent}</b> · 本地线索辅助 <b>{hintAssisted}</b></>}</span>}
    </div>
    {busy && <p role="status">{progress || '正在处理，请稍候…'}</p>}
    {(error || report?.error) && <p role="alert" className="cloud-alert">{error || report.error}</p>}
    {report && <>
      {/* V5.1 §2.3：六个口径分开显示，互不替代 */}
      <dl className="cloud-metrics" aria-label="对账口径统计">
        <div><dt>已读取记录</dt><dd>{totalRows}<small>账套 {report.total_book || 0} · 银行 {report.total_bank || 0}</small></dd></div>
        <div><dt>已执行工作单元</dt><dd>{reviewedRows}<small>占已读取 {totalRows ? Math.round(reviewedRows / totalRows * 100) : 0}%{report.resumed_batches ? ` · 含复用 ${report.resumed_batches} 批` : ''}</small></dd></div>
        <div><dt>有效匹配组</dt><dd>{validGroups}<small>已应用或已确认</small></dd></div>
        <div><dt>待确认组</dt><dd>{pendingGroups}<small>需人工核实后才生效</small></dd></div>
        <div><dt>未匹配原始记录</dt><dd>{unmatchedRows}<small>账套 {report.unmatched_book || 0} · 银行 {report.unmatched_bank || 0}</small></dd></div>
        <div><dt>受限 / 未完成</dt><dd>{limitedOrFailed}<small>{[
          (report.limited_records || 0) > 0 ? `组合受限 ${report.limited_records} 条` : '',
          (report.unreviewed_records || 0) > 0 ? `未审阅 ${report.unreviewed_records} 条` : '',
          report.capacity_exceeded ? '已达分片容量上限' : ''
        ].filter(Boolean).join(' · ') || '无'}</small></dd></div>
      </dl>
      {/* V5.1 §2.3：有受限/未完成时，绝不允许表述为"全量有效复核完成" */}
      {notFullyReviewed && <p role="alert" className="cloud-alert"><b>本轮未形成全量有效结论。</b>工作单元已执行不代表每笔均找到业务依据；请核查未匹配明细、受限项和未审阅记录。</p>}
      {!settled && !busy && <p role="alert" className="cloud-alert">复核尚未完成：已覆盖 {reviewedRows} / {totalRows} 条。已验证结果保留，其余继续待核实。</p>}
      {blocked && <div role="alert" className="cloud-alert"><b>原表解析待核实，已暂停确认匹配。</b><details><summary>查看解析问题（{(report.parser_errors?.length || 0) + (report.parse_findings?.length || 0)}）</summary>{report.parser_errors?.map((v: string, i: number) => <p key={i}>{v}</p>)}{report.parse_findings?.map((v: any, i: number) => <p key={i}>{v.side === 'book' ? '账套' : '银行'} · {v.sheet} 第{v.row}行：{v.reason}</p>)}</details></div>}
      {attention.length > 0 ? <div className="cloud-attention-list">{attention.map(renderDecision)}</div> : <p className="cloud-empty">{reviewed && !blocked ? '没有需要确认的 AI 建议。剩余差异请查看下方账套、银行未匹配明细。' : '暂无可处理的 AI 建议，请先查看上方任务状态。'}</p>}
      <div className="cloud-secondary">
        <details><summary>已处理记录（{history.length}）</summary><div className="cloud-history-list">{history.map(renderDecision)}</div></details>
        {!!report.issues?.length && <details><summary>其他核对提示（{report.issues.length}）</summary><ul>{report.issues.map((v: string, i: number) => <li key={i}>{v}</li>)}</ul></details>}
        <details><summary>模型与运行记录</summary>
          <p>{report.provider} / {report.model}<br />工作单元覆盖：账套 {report.sent_book}/{report.total_book} 条 · 银行 {report.sent_bank}/{report.total_bank} 条<br />任务：{report.session_id}<br />数据指纹：{report.dataset_id}<br />适用范围：{report.scope || '旧任务'}</p>
          <div className="cloud-source-cells">{report.tool_audit?.map((a: any, i: number) => <p key={i}>{a.event === 'model_response' ? `模型 ${a.model} · 第 ${a.round} 轮` : a.event === 'batch_start' ? `批次 ${a.batch} · ${a.rows} 行` : a.event === 'batch_completed' ? `批次 ${a.batch} 完成 · 累计 ${a.covered} 行` : a.event === 'batch_resumed' ? `复用已完成批次 · ${a.rows} 行（未重新提交）` : a.event === 'candidate_index' ? `全表候选索引 ${a.records} 条 · ${a.ms}ms${a.limited ? ` · 受限 ${a.unexpanded} 条` : ''}` : a.event === 'phase_done' ? `批次 ${a.batch} 阶段${a.phase} · ${a.ms}ms · 请求 ${a.requests} 次${a.retries ? ` · 重试 ${a.retries} 次` : ''}` : a.event === 'batch_summary' ? `复核${a.complete ? '全部' : '部分'}完成 · ${a.covered_records}/${a.total_records} 行${typeof a.total_ms === 'number' ? ` · 共 ${(a.total_ms / 1000).toFixed(1)} 秒` : ''}${a.resumed_batches ? ` · 复用 ${a.resumed_batches} 批` : ''}` : a.event === 'batch_failed' ? `批次 ${a.batch} 未完成：${a.error}` : `${a.name || a.event || '校验'} · ${a.success ? '执行成功' : '详情'} · ${JSON.stringify(a.arguments || '')}`}</p>)}</div>
        </details>
      </div>
    </>}
    <details className="cloud-learning"><summary>规则学习与管理（{rules.length}）</summary>
      {report && <LocalLearning key={report.session_id} sessionId={report.session_id} busy={busy} blocked={blocked} onDecision={onDecision} onSave={onLearnAlias} />}
    <details style={{ marginTop: 12 }}><summary>已学习规则（{rules.length}）</summary>
      <p>学习单位全称与简称/项目名的关系，按企业/账户隔离。两组独立已确认交易支持且无冲突才启用；金额、方向和防重复核销约束始终有效；日期保留原值，做账与到账滞后仅作提示。</p>
      {rules.length === 0 && <p>尚无规则。信息不足的摘要不会生成泛化规则。</p>}
      {rules.map((r: any) => <div key={r.id} style={{ padding: '8px 0', borderTop: '1px solid #E2E8F0' }}><label><input type="checkbox" checked={r.enabled} disabled={busy || (!r.enabled && (!r.full_name || r.replay_passes < 2 || r.replay_conflicts > 0))} onChange={e => onToggleRule(r.id, e.target.checked)} />启用规则 · v{r.version}</label><div>{r.scope} · {r.direction === 'in' ? '收入' : '支出'}<br />{r.full_name ? `${r.full_name} ↔ ${r.alias}（${r.kind === 'project' ? '项目关系' : '单位简称'}）` : `${r.book_summary} → ${(r.bank_parties || []).join(' + ')}`}<br />{r.replay_status || '旧规则待验证'} · 支持 {r.replay_passes || 0} 组 · 冲突 {r.replay_conflicts || 0} 组{r.user_disabled && ' · 已手动停用'}</div></div>)}
    </details>
    </details>
  </section>
}
