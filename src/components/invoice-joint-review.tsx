import { BusinessHints } from "./business-hints"
import './invoice-joint-review.css'
import './invoice-amount-layout.css'
import { Fragment, useMemo, useState, useEffect } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { open, save } from '@tauri-apps/plugin-dialog'
import { writeFile, writeTextFile } from '@tauri-apps/plugin-fs'
import { AISettingsPanel } from './ai-settings-panel'
import { AiFormatAssistant } from './ai-format-assistant'
import { InvoiceAssignmentDialog } from './invoice-assignment-dialog'

export type Entry = { id:string; side:string; file:string; sheet:string; row:number; cells:string[]; date:string; voucher:string; party:string; project:string; period:string; summary:string; cents:number; tax:number; gross:number; debit:number; credit:number; account:string; red_ref:string; excluded:string }
export type Group = { id:string; dimension:string; invoice_ids:string[]; ledger_ids:string[]; reason:string; status:string; origin:string }
export type Review = { id:string; created:string; entries:Entry[]; groups:Group[]; notices:string[]; files:{name:string;company?:string;side:string;count:number;excluded:number;cents:number;tax:number}[]; ai_audit:unknown[] }
const isManualAmountOverride = (group: Group) =>
  group.origin === 'manual_amount_override' || group.origin === 'manual_cent_adjustment'
const money=(n:number)=>(n/100).toLocaleString('zh-CN',{minimumFractionDigits:2,maximumFractionDigits:2})
const inputLabels:Record<string,string>={invoice:'原始发票明细',income:'账套收入原始明细',tax:'账套销项税额原始明细'}
const amount=(e:Entry,d:string)=>e.side==='invoice'&&d==='tax'?e.tax:e.cents
const voucherKey=(e:Entry)=>JSON.stringify([e.file,e.sheet,e.date.slice(0,7),e.voucher||e.id])
const searchText = (value: string) => value.normalize('NFKC').toLowerCase().replace(/\s+/g, '')

function searchAmount(query: string): number | null {
  const parts = query.replace(/¥/g, '').replace(/元$/, '').match(/^([+-]?)(\d+|\d{1,3}(?:,\d{3})+)(?:\.(\d{1,2}))?$/)
  if (!parts) return null
  const cents = Number(parts[2].replace(/,/g, '') + (parts[3] || '').padEnd(2, '0'))
  return Number.isSafeInteger(cents) ? (parts[1] === '-' ? -cents : cents) : null
}
function Evidence({e}:{e:Entry}) {return <details className="amount-evidence"><summary>原行</summary><div>{e.file} · {e.sheet} 第{e.row}行<br/>原始借方 {money(e.debit)} / 贷方 {money(e.credit)}<pre>{e.cells.map((v,i)=>`${i+1}列：${v}`).join('\n')}</pre></div></details>}
export default function InvoiceJointReview(){
  const [review,setReview]=useState<Review|null>(null)
  const [paths,setPaths]=useState<Record<string,string[]>>({invoice:[],income:[],tax:[]})
  const [dim,setDim]=useState('income'),[query,setQuery]=useState(''),[busy,setBusy]=useState(''),[error,setError]=useState('')
  const [traceEntryId, setTraceEntryId] = useState<string | null>(null)
  const [selected,setSelected]=useState<string[]>([]),[large,setLarge]=useState(()=>localStorage.getItem('invoice-joint-large-font')==='true')
  const [aiStatus,setAiStatus]=useState('')
  const [aiRunning,setAiRunning]=useState(false)
  const [formatHelp,setFormatHelp]=useState<{file:string;side:'invoice'|'income'|'tax'}|null>(null)
  const [formatReady,setFormatReady]=useState('')
  const [autoCloud,setAutoCloud]=useState(false)
  const [clusterFilter,setClusterFilter]=useState('全部')
  const [exporting,setExporting]=useState(false)
  const [assignment,setAssignment]=useState<{review:Review; draft:boolean}|null>(null)
  const [residualExport,setResidualExport]=useState<{dimension:string; message:string; failed?:boolean}|null>(null)
  useEffect(()=>{let disposed=false;let stop:(()=>void)|undefined;listen<{id:string;message:string}>('joint-ai-progress',e=>{if(e.payload.id===review?.id){setAiStatus(e.payload.message);setBusy(b=>b?e.payload.message:b)}}).then(f=>{if(disposed)f();else stop=f}).catch(()=>{});return()=>{disposed=true;stop?.()}},[review?.id])
  const [aiSettings,setAiSettings]=useState(false),[aiOpen,setAiOpen]=useState(false)
  const setSearch=(value:string)=>{setQuery(value);setTraceEntryId(null)}
  const run=async(label:string,action:()=>Promise<Review|null>)=>{if(busy)return;setBusy(label);setError('');setFormatReady('');try{const r=await action();if(r){setReview(r);setSelected([]);if(!r.files.some(f=>f.side===dim))setDim(r.files.some(f=>f.side==='income')?'income':'tax')}else setError('暂无已保存任务')}catch(e){setError(String(e))}finally{setBusy('')}}
  const choose=async(side:string)=>{try{const p=await open({multiple:side!=='invoice',filters:[{name:'Excel',extensions:['xls','xlsx','xlsm','xlsb']}]});if(p){setFormatReady('');setPaths(x=>({...x,[side]:Array.isArray(p)?p:[p]}))}}catch(e){setError(String(e))}}
  const entries=review?.entries||[]
  const byId=useMemo(()=>new Map(entries.map(e=>[e.id,e])),[entries])
  const confirmed=(review?.groups||[]).filter(g=>g.dimension===dim&&g.status==='confirmed')
  const confirmedByEntry = new Map(confirmed.flatMap(g => [...g.invoice_ids, ...g.ledger_ids].map(id => [id, g] as const)))
  const eligible=(e:Entry)=>!e.excluded&&(e.side===dim||e.side==='invoice')&&!(dim==='tax'&&e.side==='invoice'&&e.tax===0)
  const pending=entries.filter(e=>eligible(e)&&!confirmedByEntry.has(e.id))
  const invoices=pending.filter(e=>e.side==='invoice').sort((a,b)=>Math.abs(amount(b,dim))-Math.abs(amount(a,dim))||a.row-b.row),ledger=pending.filter(e=>e.side===dim)
  const aiSuggestions=(review?.groups||[]).filter(g=>g.dimension===dim&&g.status==='suggested'&&g.origin==='ai')
  const aiBatchSummary=[...(review?.ai_audit||[])].reverse().find(a=>(a as {event?:string}).event==='batch_summary') as {complete?:boolean;capacity_exceeded?:boolean;unreviewed_record_ids?:string[]}|undefined
  const aiUnreviewed=(aiBatchSummary?.unreviewed_record_ids||[]).map(id=>byId.get(id)).filter((e):e is Entry=>!!e)
  const aiUnreviewedIds=new Set(aiUnreviewed.map(e=>e.id))
  const suggestedIds=new Set(aiSuggestions.flatMap(g=>[...g.invoice_ids,...g.ledger_ids]))
  const aiRemaining=pending.filter(e=>!suggestedIds.has(e.id))
  const aiReviewedRemaining=aiBatchSummary?aiRemaining.filter(e=>!aiUnreviewedIds.has(e.id)):[]
  const aiMissingInvoices=aiReviewedRemaining.filter(e=>e.side==='invoice'),aiMissingLedger=aiReviewedRemaining.filter(e=>e.side===dim)
  const finding=(e:Entry)=>{const audit=review?.ai_audit as {event?:string;entry_ids?:string[];reason?:string}[]|undefined;return audit?.find(a=>a.event==='record_findings'&&a.entry_ids?.includes(e.id))?.reason}
  const category=(e:Entry)=>{const reason=finding(e)||'';if(/解析|表头|借贷|方向|原表/.test(reason))return '解析待核';if(/简称|别名|名称/.test(reason))return '名称待核';if(/拆分|合并|组合/.test(reason))return '组合待核';if(e.project||/项目/.test(e.summary))return '项目待核';return '无对应记录'}
  const clusters=['全部',...new Set(aiReviewedRemaining.map(category))]
  const cloudVisible=(e:Entry)=>clusterFilter==='全部'||category(e)===clusterFilter
  const keyword = searchText(query)
  const queriedCents = searchAmount(keyword)
  const extraAmountLabel = (e: Entry) => {
    if (e.side !== 'invoice' || queriedCents === null || amount(e, dim) === queriedCents) return ''
    if (e.gross === queriedCents) return '价税合计'
    return e.cents === queriedCents ? '不含税金额' : ''
  }
  const traceMatch = (e: Entry) => {
    if (!keyword) return false
    if (searchText(e.voucher) === keyword) return true
    if (queriedCents !== null) return amount(e, dim) === queriedCents || !!extraAmountLabel(e)
    return [e.voucher, e.party, e.summary, e.project, e.date].some(value => searchText(value).includes(keyword))
  }
  const traceRows = entries.filter(e => eligible(e) && traceMatch(e))
    .sort((a, b) => Number(b.side === 'invoice') - Number(a.side === 'invoice'))
  const traceMatched = traceRows.filter(e => confirmedByEntry.has(e.id)).length
  const buckets=new Map<string,Entry[]>();for(const e of ledger){const k=voucherKey(e);buckets.set(k,[...(buckets.get(k)||[]),e])}
  const sortedBuckets=[...buckets.entries()].sort(([,a],[,b])=>Math.abs(b.reduce((n,e)=>n+e.cents,0))-Math.abs(a.reduce((n,e)=>n+e.cents,0)))
  const scopeLedger=entries.filter(e=>eligible(e)&&e.side===dim),scopeInvoices=entries.filter(e=>eligible(e)&&e.side==='invoice')
  const ledgerTotal=ledger.reduce((n,e)=>n+e.cents,0),invoiceTotal=invoices.reduce((n,e)=>n+amount(e,dim),0)
  const toggle=(id:string)=>setSelected(xs=>xs.includes(id)?xs.filter(x=>x!==id):[...xs,id])
  const selectRows=selected.map(id=>byId.get(id)).filter((e):e is Entry=>!!e&&eligible(e)&&!confirmedByEntry.has(e.id))
  const selectedInvoice=selectRows.filter(e=>e.side==='invoice'),selectedLedger=selectRows.filter(e=>e.side===dim)
  const selectedLedgerTotal = selectedLedger.reduce((n, e) => n + e.cents, 0)
  const selectedInvoiceTotal = selectedInvoice.reduce((n, e) => n + amount(e, dim), 0)
  const selectedDiff = selectedLedgerTotal - selectedInvoiceTotal
  const hasBothSides = selectedInvoice.length > 0 && selectedLedger.length > 0
  const decide=(g:Group,action:string)=>run('更新核对结果…',()=>invoke<Review>('joint_review_decide',{id:review!.id,groupId:g.id,action}))
  const runAI=()=>{setAiOpen(true);setAiRunning(true);setAiStatus('正在读取检查点并准备云端复核…');return run('AI 正在准备数据与计算索引…',async()=>{try{const r=await invoke<Review>('joint_review_ai',{id:review!.id});setAiStatus(r.notices.filter(n=>n.startsWith('AI分片复核')).at(-1)||'AI 复核已返回');return r}catch(e){setError(`AI辅助增强未完成：${String(e)}；已验证批次保留`);setAiStatus('点击 AI辅助增强可从已完成批次继续');return invoke<Review|null>('joint_review_load',{id:review!.id})}finally{setAiRunning(false)}})}
  const completeReview=async(local:Review)=>{
    setReview(local)
    if(!autoCloud)return local
    setAiOpen(true);setAiRunning(true);setAiStatus('本地结果已完成，正在云端复核…');setBusy('AI 正在复核原始记录…')
    try{const cloud=await invoke<Review>('joint_review_ai',{id:local.id});setAiStatus('AI 复核已返回');return cloud}
    catch(e){setError(`云端复核未完成：${String(e)}；本地核对结果已保留`);setAiStatus('云端可稍后重试');return await invoke<Review|null>('joint_review_load',{id:local.id}).catch(()=>null)||local}
    finally{setAiRunning(false)}
  }
  const inputFiles = () => ({invoice:paths.invoice[0],income:paths.income,tax:paths.tax})
  const startReview=()=>run('按凭证优先组合金额…',async()=>{
    const local=await invoke<Review>('joint_review_create',inputFiles())
    return completeReview(local)
  })
  const prepareAssignment = async () => {
    if (busy) return
    setError('')
    setBusy('读取发票和账套，准备指定凭证…')
    try {
      const draft = await invoke<Review>('joint_assignment_prepare', inputFiles())
      setAssignment({review:draft,draft:true})
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy('')
    }
  }
  const exportResult=async()=>{if(!review)return;try{const rows:(string|number)[][]=[['维度','状态','方向','凭证/发票号','日期','金额','客商/购方','摘要','文件','工作表','行号','匹配组','规则']];for(const d of ['income','tax']){if(!review.files.some(f=>f.side===d))continue;for(const e of entries.filter(e=>!e.excluded&&(e.side===d||e.side==='invoice')&&!(d==='tax'&&e.side==='invoice'&&e.tax===0))){const g=review.groups.find(g=>g.dimension===d&&g.status==='confirmed'&&[...g.invoice_ids,...g.ledger_ids].includes(e.id));rows.push([d==='income'?'收入':'税额',g?'已通过':'未匹配',e.side==='invoice'?'票侧':'账侧',e.voucher,e.date,amount(e,d)/100,e.party,e.summary,e.file,e.sheet,e.row,g?.id||'',g?.reason||''])}}
      const header=rows.shift()!;rows.sort((a,b)=>Number(a[1]==='已通过')-Number(b[1]==='已通过')||Math.abs(Number(b[5]))-Math.abs(Number(a[5])));rows.unshift(header)
      const cell=(v:string|number)=>{let t=String(v);if(typeof v==='string'&&(/^\d{16,}$/.test(t)||/^[\s]*[=+@\-]/.test(t)))t="'"+t;return '"'+t.replace(/"/g,'""')+'"'}
      const path=await save({defaultPath:'发票金额核对结果.csv',filters:[{name:'CSV',extensions:['csv']}]});if(path)await writeTextFile(path,'\uFEFF'+rows.map(r=>r.map(cell).join(',')).join('\r\n'))
    }catch(e){setError(String(e))}}
  const exportResiduals = async () => {
    if (busy || exporting || !pending.length) return
    const dimensionLabel = dim === 'tax' ? '销项税' : '收入'
    setResidualExport(null)
    setExporting(true)
    try {
      const path = await save({
        defaultPath: `发票${dimensionLabel}核对剩余明细.xlsx`,
        filters: [{ name: 'Excel 工作簿', extensions: ['xlsx'] }],
      })
      if (!path) return
      if (!path.toLowerCase().endsWith('.xlsx')) throw new Error('请使用 .xlsx 文件扩展名')
      const workbook = await invoke<ArrayBuffer>('joint_residual_workbook', {
        dimension: dim,
        ledgerGroups: sortedBuckets.map(([, rows]) => rows),
        invoices,
      })
      await writeFile(path, new Uint8Array(workbook))
      setResidualExport({dimension: dim, message: `已导出账套 ${ledger.length} 笔、发票 ${invoices.length} 张。`})
    } catch (error) {
      setResidualExport({dimension: dim, message: `导出失败：${String(error)}`, failed: true})
    } finally {
      setExporting(false)
    }
  }
  const row=(e:Entry)=><tr key={e.id}><td><input type="checkbox" aria-label={`选择${e.voucher}第${e.row}行`} checked={selected.includes(e.id)} onChange={()=>toggle(e.id)}/></td><td><strong>{e.voucher||(e.side==='invoice'?'原表未提供发票号':'原表未提供凭证号')}</strong><small>{e.date} · 第{e.row}行</small></td><td className="amount-memo">{e.summary||'原表未提供摘要'}{(e.party||e.project)&&<small><button type="button" title="反查业务关系" onClick={()=>void invoke("lookup_business",{query:e.party||e.project})}>反查 · {e.party||e.project}</button></small>}</td><td className="amount-number">{money(amount(e,dim))}</td><td><Evidence e={e}/></td></tr>
  const groupView=(g:Group)=><div id={`joint-group-${g.id}`} className="amount-passed-row" key={g.id}><details open={g.status==='suggested'}><summary><span>{g.origin==='invoice_netting'?'票内正负金额抵销':g.origin==='invoice_offset'?'红蓝发票对冲':g.origin==='ledger_offset'?'正负账内冲销':[...new Set(g.ledger_ids.map(id=>byId.get(id)?.voucher))].join('、')} · {['invoice_offset','invoice_netting'].includes(g.origin)?g.invoice_ids.length+'张票净额为零':g.origin==='ledger_offset'?g.ledger_ids.length+'笔账内净额为零':g.ledger_ids.length+'笔账套 ↔ '+g.invoice_ids.length+'张票'}{g.origin === 'manual_assignment' && ' · 批量指定凭证'}{isManualAmountOverride(g) && ' · 人工确认（有差额）'}</span><b>{money(g.ledger_ids.reduce((n,id)=>n+(byId.get(id)?.cents||0),0))}</b></summary><div className="amount-pending-grid amount-group-grid">{[[g.ledger_ids,'账套凭证'],[g.invoice_ids,'发票明细']].map(([ids,title])=><section key={title as string}><h3>{title as string}</h3><div className="amount-scroll"><table><tbody>{(ids as string[]).map(id=>{const e=byId.get(id);return e?<tr key={id}><td><strong>{e.voucher||'原表未提供号码'}</strong><small>{e.sheet} 第{e.row}行</small></td><td className="amount-memo">{e.summary||'原表未提供摘要'}</td><td className="amount-number">{money(amount(e,dim))}</td><td><Evidence e={e}/></td></tr>:null})}</tbody></table></div></section>)}</div><details><summary>匹配依据</summary><p>{g.reason}</p></details></details>{g.status==='confirmed'?<button disabled={!!busy} onClick={()=>decide(g,'undo')}>撤销</button>:g.status==='suggested'?<button disabled={!!busy} onClick={()=>decide(g,'confirm')}>通过</button>:null}</div>
  const traceGraph = (group: Group) => <article className="amount-trace-graph">
    <header>
      <strong>匹配明细 · {group.ledger_ids.length} 笔账面 ↔ {group.invoice_ids.length} 张发票</strong>
      <button disabled={!!busy} onClick={() => decide(group, 'undo')}>撤销并调整</button>
    </header>
    <div className="amount-trace-graph-grid">
      {([['账面记录', group.ledger_ids], ['票面记录', group.invoice_ids]] as const).map(([title, ids]) => <section key={title}>
        <h4>{title}</h4>
        <div className="amount-trace-node-list">{ids.map(id => {
          const e = byId.get(id)
          if (!e) return null
          return <div className="amount-trace-node" key={id}>
            <strong>{e.voucher || '原表未提供号码'}</strong><b>{money(amount(e, dim))}</b>
            <small>{e.date} · 第{e.row}行 · {e.party || '未提供客商'}</small>
            <span>{e.summary || '原表未提供摘要'}</span>
          </div>
        })}</div>
      </section>)}
    </div>
    <p className="amount-trace-reason">{group.reason}</p>
  </article>
  const traceRow = (e: Entry) => {
    const group = confirmedByEntry.get(e.id)
    const expanded = !!group && traceEntryId === e.id
    const extraLabel = extraAmountLabel(e)
    return <Fragment key={e.id}>
      <tr className={!group ? 'amount-trace-unmatched' : ''}>
        <td>
          <span className={`amount-trace-status ${group ? 'amount-trace-status-matched' : 'amount-trace-status-unmatched'}`}>{group ? '已匹配' : '未匹配'}</span>
          {group && isManualAmountOverride(group) && <small>人工确认 · 有差额</small>}
        </td>
        <td>{e.side === 'invoice' ? '发票' : '账面'}</td>
        <td><strong>{e.voucher || '原表未提供号码'}</strong><small>{e.date} · {e.sheet} 第{e.row}行</small></td>
        <td className="amount-number">
          {money(amount(e, dim))}
          {extraLabel && queriedCents !== null && <small>{extraLabel} {money(queriedCents)}</small>}
        </td>
        <td className="amount-memo">{e.party || '未提供名称'}<small>{e.summary || '原表未提供摘要'}</small></td>
        <td>{group
          ? <button className="amount-trace-link" aria-expanded={expanded} onClick={() => setTraceEntryId(expanded ? null : e.id)}>
              {expanded ? '收起匹配明细' : '查看匹配明细'}
            </button>
          : <label><input type="checkbox" aria-label={`选择${e.voucher}第${e.row}行`} checked={selected.includes(e.id)} onChange={() => toggle(e.id)} /> 勾选</label>
        }</td>
        <td><Evidence e={e} /></td>
      </tr>
      {expanded && group && <tr><td colSpan={7}>{traceGraph(group)}</td></tr>}
    </Fragment>
  }
  return <div className={`joint-review amount-review ${large?'joint-review-large':''}`}>
    <header className="amount-heading"><div><h1>发票金额核对</h1><p>同凭证先组合 · 金额相等自动通过 · 同额时客商、项目优先</p></div><button onClick={()=>void invoke("lookup_business",{query:window.getSelection()?.toString()||""})}>项目与客商</button><button onClick={()=>{setLarge(!large);localStorage.setItem('invoice-joint-large-font',String(!large))}}>{large?'标准字号':'大字号'}</button></header>
    {aiRunning&&review&&<div role="status"><button onClick={()=>void invoke('joint_cancel_ai',{id:review.id}).then(()=>setAiStatus('正在停止；已完成批次保留，可稍后继续')).catch(e=>setError(String(e)))}>停止 AI复核并保留检查点</button><span> {aiStatus}</span></div>}
    <details className="amount-import" open={!review}><summary>{review?'更换文件 / 新建核对':'导入本月文件'}</summary><div className="amount-file-grid">{['invoice','income','tax'].map(side=><div key={side}><button disabled={!!busy} onClick={()=>choose(side)}>选择{inputLabels[side]}{side==='invoice'?'':'（可多选）'}</button><small>{paths[side].length?paths[side].map(p=>p.split(/[\\/]/).pop()).join('；'):'未选择'}</small><small>{side==='invoice'?'税务局或开票系统原始导出':'用友原始导出或直接复制；不选差异比对表'}</small></div>)}</div><div className="amount-import-options"><label><input type="checkbox" checked={autoCloud} onChange={e=>setAutoCloud(e.target.checked)}/> 本地完成后运行 AI辅助增强</label><button disabled={!!busy} onClick={()=>setAiSettings(true)}>AI 设置</button><small>默认只在本地核对；勾选后向云端发送必要字段，原表证据按需读取。</small></div><div className="amount-actions"><button className="amount-primary" disabled={!!busy||!paths.invoice.length||(!paths.income.length&&!paths.tax.length)} onClick={startReview}>开始核对</button><button disabled={!!busy||!paths.invoice.length||(!paths.income.length&&!paths.tax.length)} onClick={prepareAssignment}>先指定凭证</button><button disabled={!!busy} onClick={()=>run('恢复任务…',()=>invoke<Review|null>('joint_review_load',{id:null}))}>恢复上次任务</button></div></details>
    {busy&&<div role="status" className="joint-progress"><span className="joint-spinner"/>{busy}</div>}{formatReady&&<div role="status" className="amount-note">{formatReady}</div>}{error&&<div role="alert" className="amount-error">{error}{/未识别到.*有效明细|缺少列/.test(error)&&<div style={{display:'flex',gap:8,flexWrap:'wrap',marginTop:8}}>{(['invoice','income','tax'] as const).flatMap(side=>paths[side].map(file=><button key={side+file} onClick={()=>setFormatHelp({file,side})}>AI 识别{inputLabels[side]}：{file.split(/[\\/]/).pop()}</button>))}</div>}</div>}
    {review&&<>
      {aiStatus&&!busy&&<p role="status" style={{fontSize:13,color:error?'#b91c1c':'#475569'}}>{error?'AI 未完成，请查看错误信息；本地结果已保留':aiStatus}</p>}<div className="amount-toolbar"><div className="amount-tabs">{['income','tax'].map(d=><button key={d} aria-pressed={dim===d} disabled={!review.files.some(f=>f.side===d)} onClick={()=>{setDim(d);setSelected([]);setSearch('')}}>{d==='income'?'收入核对':'销项税核对'}</button>)}</div><div className="amount-actions"><button disabled={!!busy} onClick={()=>run('重新组合剩余与本地自动记录…',()=>invoke<Review>('joint_rerun_local',{id:review.id}))}>重新本地核对</button><button disabled={!!busy} onClick={()=>setAssignment({review,draft:false})}>批量指定凭证</button><button className="amount-primary" disabled={!!busy} onClick={runAI} title="提交必要字段；原表证据按需读取，容量不足时最多拆成三批">AI辅助增强</button><button disabled={!!busy} onClick={exportResult}>导出</button></div></div>
      <div className="amount-stats"><div><span>账套剩余 · {buckets.size}张凭证 / {ledger.length}笔</span><strong>{money(ledgerTotal)}</strong></div><div><span>发票剩余 · {invoices.length}张</span><strong>{money(invoiceTotal)}</strong></div><div className={ledgerTotal!==invoiceTotal?'amount-warning':''}><span>未匹配净差 · 发票 − 账套</span><strong>{money(invoiceTotal-ledgerTotal)}</strong></div></div>
      <p className="amount-scope"><BusinessHints input={[...ledger,...invoices]} account={review.files.find(f=>f.company)?.company}/>　本次范围：账套 {scopeLedger.length} 行 / {money(scopeLedger.reduce((n,e)=>n+e.cents,0))} 元 · 发票 {scopeInvoices.length} 张 / {money(scopeInvoices.reduce((n,e)=>n+amount(e,dim),0))} 元</p>
      <section className="amount-search" aria-label="核对明细搜索">
        <div className="amount-trace-toolbar">
          <label htmlFor="joint-trace-search">搜索核对明细</label>
          <input id="joint-trace-search" type="search" placeholder="发票金额、抬头、发票号、凭证号或摘要"
            value={query} onChange={e => setSearch(e.target.value)} />
          {query && <button onClick={() => setSearch('')}>清空搜索</button>}
        </div>
        {keyword && <>
          <div className="amount-trace-summary" role="status">
            <span>共 {traceRows.length} 条</span>
            <span className="amount-trace-summary-matched">已匹配 {traceMatched} 条</span>
            <span className="amount-trace-summary-unmatched">未匹配 {traceRows.length - traceMatched} 条</span>
          </div>
          {traceRows.length ? <div className="amount-scroll amount-trace-scroll" tabIndex={0} aria-label="搜索结果">
            <table>
              <thead><tr><th>状态</th><th>来源</th><th>发票号 / 凭证号</th>
                <th>{dim === 'tax' ? '税额' : '不含税金额'}</th><th>发票抬头 / 客商与摘要</th><th>操作</th><th>原行</th></tr></thead>
              <tbody>{traceRows.map(traceRow)}</tbody>
            </table>
          </div> : <p className="amount-empty">当前核对维度没有命中记录，试试发票抬头中的一部分或核对金额。</p>}
        </>}
      </section>
      {(aiOpen||review.ai_audit.some(x=>(x as {event?:string}).event==='batch_summary'))&&<section className="amount-ai-panel"><div className="amount-section-heading"><h2>{aiBatchSummary?.complete===false?'AI辅助增强 · 本轮未完成':'AI辅助增强结果'}</h2><strong>已有待确认 {aiSuggestions.length} 组 · 已复核账侧待核 {aiMissingLedger.length} 笔 · 已复核票侧待核 {aiMissingInvoices.length} 张</strong></div>
        {aiBatchSummary?.complete===false&&<details className="amount-fold"><summary>云端复核未完成{aiBatchSummary.capacity_exceeded?'：模型容量不足':''} · {aiUnreviewed.length} 条尚未完成本轮分析</summary>{aiUnreviewed.slice(0,80).map(e=><p key={e.id}>{e.side==='invoice'?'发票':'账套'} {e.voucher||'原表无号码'} · {e.sheet} 第{e.row}行 · {money(e.side==='invoice'?amount(e,dim):e.cents)} 元 · {e.summary||'原表未提供摘要'}</p>)}{aiUnreviewed.length>80&&<p>其余 {aiUnreviewed.length-80} 条可在原始明细中查看。</p>}</details>}
        {!aiBatchSummary&&<p className="amount-note">本轮云端尚未返回审阅范围；下方本地剩余明细仍可查看。</p>}
        <div className="amount-clusters" aria-label="差异归因筛选">{clusters.map(key=><button key={key} aria-pressed={clusterFilter===key} onClick={()=>setClusterFilter(key)}>{key} {key==='全部'?aiReviewedRemaining.length:aiReviewedRemaining.filter(e=>category(e)===key).length}</button>)}</div>
        {aiSuggestions.length>0&&<div className="amount-ai-suggestions">{aiSuggestions.map(groupView)}</div>}
        <div className="amount-pending-grid"><section><h3>账有票未对应 <small>{aiMissingLedger.length}笔</small></h3><div className="amount-scroll"><table><tbody>{aiMissingLedger.filter(cloudVisible).map(row)}</tbody></table>{!aiMissingLedger.length&&<p className="amount-empty">{aiBatchSummary?.complete===false?'本轮尚无已复核账侧差异':'账侧没有待核差异'}</p>}</div></section><section><h3>票有账未对应 <small>{aiMissingInvoices.length}张</small></h3><div className="amount-scroll"><table><tbody>{aiMissingInvoices.filter(cloudVisible).map(row)}</tbody></table>{!aiMissingInvoices.length&&<p className="amount-empty">{aiBatchSummary?.complete===false?'本轮尚无已复核票侧差异':'票侧没有待核差异'}</p>}</div></section></div>
        <details className="amount-fold"><summary>AI 逐条说明与运行提示</summary>{aiReviewedRemaining.filter(e=>finding(e)).map(e=><p key={e.id}><b>{e.voucher||`${e.sheet} 第${e.row}行`}</b>：{finding(e)}</p>)}{review.notices.filter(n=>n.startsWith('AI')).map((n,i)=><p key={i}>{n}</p>)}</details>
      </section>}
      {!keyword && <>
        <div className="amount-section-heading">
          <h2>{pending.length?'需要核查的剩余记录':'本维度金额已全部核对'}</h2>
          {pending.length > 0 && <button type="button" disabled={!!busy || exporting} onClick={exportResiduals}>
            {exporting ? '正在导出…' : '导出剩余明细 Excel'}
          </button>}
        </div>
        {residualExport?.dimension === dim && <p
          role={residualExport.failed ? 'alert' : 'status'}
          className={residualExport.failed ? 'amount-error' : 'amount-note'}
        >{residualExport.message}</p>}
        {!!pending.length&&ledgerTotal===invoiceTotal&&<p className="amount-note">净差为零，仍有以下记录未成组。先核查这些凭证与发票，无需翻找已通过记录。</p>}
        <div className="amount-pending-grid"><section><h3>账有票未对应 <small>{ledger.length}笔 · 按金额降序</small></h3><div className="amount-scroll">{sortedBuckets.map(([k,xs])=><div className="amount-voucher" key={k}><div className="amount-voucher-title"><strong>{xs[0].voucher||'无凭证号'} <small>{xs.length}笔 · {xs[0].date.slice(0,7)}</small></strong><b>{money(xs.reduce((n,e)=>n+e.cents,0))}</b></div><table><tbody>{xs.map(row)}</tbody></table></div>)}{!ledger.length&&<p className="amount-empty">账套本维度已全部通过</p>}</div></section><section><h3>票有账未对应 <small>{invoices.length}张 · 按金额降序</small></h3><div className="amount-scroll"><table><tbody>{invoices.map(row)}</tbody></table>{!invoices.length&&<p className="amount-empty">发票本维度已全部通过</p>}</div></section></div>
      </>}
      <details className="amount-fold">
        <summary>人工组合 / 调整 {selected.length ? `· 已选${selected.length}条` : ''}</summary>
        <p>在搜索结果或剩余记录中勾选两侧。发票 {money(selectedInvoiceTotal)}，账套 {money(selectedLedgerTotal)}，账套减发票 {money(selectedDiff)}</p>
        {hasBothSides && selectedDiff !== 0 && <p className="amount-note">确认后将记录本次匹配和导入差额。</p>}
        <div className="amount-actions">
          <button disabled={!!busy || !hasBothSides} onClick={() => run('保存金额组合…', () =>
            invoke<Review>('joint_review_manual', {
              id: review.id,
              dimension: dim,
              invoiceIds: selectedInvoice.map(e => e.id),
              ledgerIds: selectedLedger.map(e => e.id),
              reason: '人工确认账票对应',
            })
          )}>确认匹配</button>
          <button onClick={() => setSelected([])}>清空选择</button>
        </div>
      </details>
      <details className="amount-fold"><summary>已通过 {confirmed.length}组 · 展开查看或撤销</summary>{confirmed.map(groupView)}</details>
      <details className="amount-fold"><summary>文件范围、规则说明与原始诊断</summary><p>先对应负数凭证与红字发票；同凭证优先组合，同客商或项目的完整组合优先于跨项目凑数。剩余唯一正负票金额、税额同时为零时按金额抵销，保留原红冲号码。客商和日期不是后续金额匹配门槛；同额时全名、简称相近优先，其余按来源顺序分配。原始金额与正负号保留，已通过表示金额核对通过。</p><p>重新本地核对会重建本地自动组合，保留人工和AI已确认组；已撤销的本地组会重新参与组合。</p><table><thead><tr><th>文件</th><th>有效行</th><th>排除行</th><th>净额</th></tr></thead><tbody>{review.files.map((f,i)=><tr key={i}><td>{f.name}</td><td>{f.count}</td><td>{f.excluded}</td><td>{money(f.cents)}</td></tr>)}</tbody></table>{review.notices.map((n,i)=><p key={i}>{n}</p>)}<details><summary>AI调用记录</summary><pre>{JSON.stringify(review.ai_audit,null,2)}</pre></details></details>
    </>}
    <AISettingsPanel open={aiSettings} onClose={()=>setAiSettings(false)}/>
    {assignment && <InvoiceAssignmentDialog
      review={assignment.review} draft={assignment.draft} initialDimension={dim}
      onClose={()=>setAssignment(null)}
      onSaved={(result, dimension)=>{
        setReview(result)
        setDim(dimension)
        setSelected([])
        setSearch('')
        setError('')
        setAssignment(null)
        if (assignment.draft && autoCloud) void run('准备云端复核…',()=>completeReview(result))
      }}
    />}
    {formatHelp&&<AiFormatAssistant file={formatHelp.file} side={formatHelp.side} onClose={()=>setFormatHelp(null)} onApplied={()=>{setError('');setFormatReady('新格式已通过整表校验，可重新点击“开始核对”。')}}/>}
  </div>
}
