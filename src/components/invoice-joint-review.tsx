import './invoice-joint-review.css'
import './invoice-amount-layout.css'
import { useMemo, useState, useEffect } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { open, save } from '@tauri-apps/plugin-dialog'
import { writeTextFile } from '@tauri-apps/plugin-fs'
import { AISettingsPanel } from './ai-settings-panel'
import { AiFormatAssistant } from './ai-format-assistant'

type Entry = { id:string; side:string; file:string; sheet:string; row:number; cells:string[]; date:string; voucher:string; party:string; project:string; period:string; summary:string; cents:number; tax:number; gross:number; debit:number; credit:number; account:string; red_ref:string; excluded:string }
type Group = { id:string; dimension:string; invoice_ids:string[]; ledger_ids:string[]; reason:string; status:string; origin:string }
type Review = { id:string; created:string; entries:Entry[]; groups:Group[]; notices:string[]; files:{name:string;side:string;count:number;excluded:number;cents:number;tax:number}[]; ai_audit:unknown[] }
const money=(n:number)=>(n/100).toLocaleString('zh-CN',{minimumFractionDigits:2,maximumFractionDigits:2})
const inputLabels:Record<string,string>={invoice:'原始发票明细',income:'账套收入原始明细',tax:'账套销项税额原始明细'}
const amount=(e:Entry,d:string)=>e.side==='invoice'&&d==='tax'?e.tax:e.cents
const voucherKey=(e:Entry)=>JSON.stringify([e.file,e.sheet,e.date.slice(0,7),e.voucher||e.id])
function Evidence({e}:{e:Entry}) {return <details className="amount-evidence"><summary>原行</summary><div>{e.file} · {e.sheet} 第{e.row}行<br/>原始借方 {money(e.debit)} / 贷方 {money(e.credit)}<pre>{e.cells.map((v,i)=>`${i+1}列：${v}`).join('\n')}</pre></div></details>}
export default function InvoiceJointReview(){
  const [review,setReview]=useState<Review|null>(null)
  const [paths,setPaths]=useState<Record<string,string[]>>({invoice:[],income:[],tax:[]})
  const [dim,setDim]=useState('income'),[query,setQuery]=useState(''),[traceQuery,setTraceQuery]=useState(''),[busy,setBusy]=useState(''),[error,setError]=useState('')
  const [selected,setSelected]=useState<string[]>([]),[large,setLarge]=useState(()=>localStorage.getItem('invoice-joint-large-font')==='true')
  const [aiStatus,setAiStatus]=useState('')
  const [aiRunning,setAiRunning]=useState(false)
  const [formatHelp,setFormatHelp]=useState<{file:string;side:'invoice'|'income'|'tax'}|null>(null)
  const [formatReady,setFormatReady]=useState('')
  const [autoCloud,setAutoCloud]=useState(false)
  const [clusterFilter,setClusterFilter]=useState('全部')
  useEffect(()=>{let disposed=false;let stop:(()=>void)|undefined;listen<{id:string;message:string}>('joint-ai-progress',e=>{if(e.payload.id===review?.id){setAiStatus(e.payload.message);setBusy(b=>b?e.payload.message:b)}}).then(f=>{if(disposed)f();else stop=f}).catch(()=>{});return()=>{disposed=true;stop?.()}},[review?.id])
  const [aiSettings,setAiSettings]=useState(false),[aiOpen,setAiOpen]=useState(false)
  const setSearch=(value:string)=>{setQuery(value);setTraceQuery(value)}
  const run=async(label:string,action:()=>Promise<Review|null>)=>{if(busy)return;setBusy(label);setError('');setFormatReady('');try{const r=await action();if(r){setReview(r);setSelected([]);if(!r.files.some(f=>f.side===dim))setDim(r.files.some(f=>f.side==='income')?'income':'tax')}else setError('暂无已保存任务')}catch(e){setError(String(e))}finally{setBusy('')}}
  const choose=async(side:string)=>{try{const p=await open({multiple:side!=='invoice',filters:[{name:'Excel',extensions:['xls','xlsx','xlsm','xlsb']}]});if(p){setFormatReady('');setPaths(x=>({...x,[side]:Array.isArray(p)?p:[p]}))}}catch(e){setError(String(e))}}
  const entries=review?.entries||[]
  const byId=useMemo(()=>new Map(entries.map(e=>[e.id,e])),[entries])
  const confirmed=(review?.groups||[]).filter(g=>g.dimension===dim&&g.status==='confirmed')
  const used=new Set(confirmed.flatMap(g=>[...g.invoice_ids,...g.ledger_ids]))
  const eligible=(e:Entry)=>!e.excluded&&(e.side===dim||e.side==='invoice')&&!(dim==='tax'&&e.side==='invoice'&&e.tax===0)
  const pending=entries.filter(e=>eligible(e)&&!used.has(e.id))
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
  const visible=(e:Entry)=>`${e.voucher} ${e.summary} ${e.party} ${e.project}`.toLowerCase().includes(query.trim().toLowerCase())
  const cloudVisible=(e:Entry)=>visible(e)&&(clusterFilter==='全部'||category(e)===clusterFilter)
  const traceAmountQuery=(q:string)=>{const v=q.trim().replace(/[\s,，￥¥]/g,'');return /^[-+]?\d+(?:\.\d{1,2})?$/.test(v)?Math.round(Number(v)*100):null}
  const traceMatch=(e:Entry)=>{const q=traceQuery.trim().toLowerCase();if(!q)return false;const n=traceAmountQuery(traceQuery);if(n!==null)return amount(e,dim)===n;return `${e.voucher} ${e.summary} ${e.party} ${e.project} ${e.date} ${money(amount(e,dim))}`.toLowerCase().includes(q)}
  const traceRows=entries.filter(e=>eligible(e)&&traceMatch(e))
  const traceGroups=confirmed.filter(g=>[...g.invoice_ids,...g.ledger_ids].some(id=>{const e=byId.get(id);return !!e&&eligible(e)&&traceMatch(e)}))
  const traceUnmatched=traceRows.filter(e=>!used.has(e.id))
  const traceMatched=traceRows.length-traceUnmatched.length
  const traceLedger=traceRows.filter(e=>e.side===dim),traceInvoices=traceRows.filter(e=>e.side==='invoice')
  const traceGroupName=(g:Group,index:number)=>`匹配组 ${index+1} · ${g.ledger_ids.length}笔账面 ↔ ${g.invoice_ids.length}张发票`
  const buckets=new Map<string,Entry[]>();for(const e of ledger){const k=voucherKey(e);buckets.set(k,[...(buckets.get(k)||[]),e])}
  const sortedBuckets=[...buckets.entries()].sort(([,a],[,b])=>Math.abs(b.reduce((n,e)=>n+e.cents,0))-Math.abs(a.reduce((n,e)=>n+e.cents,0)))
  const scopeLedger=entries.filter(e=>eligible(e)&&e.side===dim),scopeInvoices=entries.filter(e=>eligible(e)&&e.side==='invoice')
  const ledgerTotal=ledger.reduce((n,e)=>n+e.cents,0),invoiceTotal=invoices.reduce((n,e)=>n+amount(e,dim),0)
  const toggle=(id:string)=>setSelected(xs=>xs.includes(id)?xs.filter(x=>x!==id):[...xs,id])
  const selectRows=selected.map(id=>byId.get(id)).filter((e):e is Entry=>!!e&&eligible(e)&&!used.has(e.id))
  const selectedInvoice=selectRows.filter(e=>e.side==='invoice'),selectedLedger=selectRows.filter(e=>e.side===dim)
  const selectedDiff=selectedLedger.reduce((n,e)=>n+e.cents,0)-selectedInvoice.reduce((n,e)=>n+amount(e,dim),0)
  const decide=(g:Group,action:string)=>run('更新核对结果…',()=>invoke<Review>('joint_review_decide',{id:review!.id,groupId:g.id,action}))
  const runAI=()=>{setAiOpen(true);setAiRunning(true);setAiStatus('正在读取检查点并准备云端复核…');return run('AI 正在准备数据与计算索引…',async()=>{try{const r=await invoke<Review>('joint_review_ai',{id:review!.id});setAiStatus(r.notices.filter(n=>n.startsWith('AI分片复核')).at(-1)||'AI 复核已返回');return r}catch(e){setError(`AI辅助增强未完成：${String(e)}；已验证批次保留`);setAiStatus('点击 AI辅助增强可从已完成批次继续');return invoke<Review|null>('joint_review_load',{id:review!.id})}finally{setAiRunning(false)}})}
  const startReview=()=>run('按凭证优先组合金额…',async()=>{
    const local=await invoke<Review>('joint_review_create',{invoice:paths.invoice[0],income:paths.income,tax:paths.tax})
    setReview(local)
    if(!autoCloud)return local
    setAiOpen(true);setAiRunning(true);setAiStatus('本地结果已完成，正在云端复核…');setBusy('AI 正在复核原始记录…')
    try{const cloud=await invoke<Review>('joint_review_ai',{id:local.id});setAiStatus('AI 复核已返回');return cloud}
    catch(e){setError(`云端复核未完成：${String(e)}；本地核对结果已保留`);setAiStatus('云端可稍后重试');return await invoke<Review|null>('joint_review_load',{id:local.id}).catch(()=>null)||local}
    finally{setAiRunning(false)}
  })
  const exportResult=async()=>{if(!review)return;try{const rows:(string|number)[][]=[['维度','状态','方向','凭证/发票号','日期','金额','客商/购方','摘要','文件','工作表','行号','匹配组','规则']];for(const d of ['income','tax']){if(!review.files.some(f=>f.side===d))continue;for(const e of entries.filter(e=>!e.excluded&&(e.side===d||e.side==='invoice')&&!(d==='tax'&&e.side==='invoice'&&e.tax===0))){const g=review.groups.find(g=>g.dimension===d&&g.status==='confirmed'&&[...g.invoice_ids,...g.ledger_ids].includes(e.id));rows.push([d==='income'?'收入':'税额',g?'已通过':'未匹配',e.side==='invoice'?'票侧':'账侧',e.voucher,e.date,amount(e,d)/100,e.party,e.summary,e.file,e.sheet,e.row,g?.id||'',g?.reason||''])}}
      const header=rows.shift()!;rows.sort((a,b)=>Number(a[1]==='已通过')-Number(b[1]==='已通过')||Math.abs(Number(b[5]))-Math.abs(Number(a[5])));rows.unshift(header)
      const cell=(v:string|number)=>{let t=String(v);if(typeof v==='string'&&(/^\d{16,}$/.test(t)||/^[\s]*[=+@\-]/.test(t)))t="'"+t;return '"'+t.replace(/"/g,'""')+'"'}
      const path=await save({defaultPath:'发票金额核对结果.csv',filters:[{name:'CSV',extensions:['csv']}]});if(path)await writeTextFile(path,'\uFEFF'+rows.map(r=>r.map(cell).join(',')).join('\r\n'))
    }catch(e){setError(String(e))}}
  const row=(e:Entry)=><tr key={e.id}><td><input type="checkbox" aria-label={`选择${e.voucher}第${e.row}行`} checked={selected.includes(e.id)} onChange={()=>toggle(e.id)}/></td><td><strong>{e.voucher||(e.side==='invoice'?'原表未提供发票号':'原表未提供凭证号')}</strong><small>{e.date} · 第{e.row}行</small></td><td className="amount-memo">{e.summary||'原表未提供摘要'}{e.party&&!e.summary.includes(e.party)&&<small>{e.party}</small>}</td><td className="amount-number">{money(amount(e,dim))}</td><td><Evidence e={e}/></td></tr>
  const groupView=(g:Group)=><div id={`joint-group-${g.id}`} className="amount-passed-row" key={g.id}><details open={g.status==='suggested'}><summary><span>{g.origin==='invoice_netting'?'票内正负金额抵销':g.origin==='invoice_offset'?'红蓝发票对冲':g.origin==='ledger_offset'?'正负账内冲销':[...new Set(g.ledger_ids.map(id=>byId.get(id)?.voucher))].join('、')} · {['invoice_offset','invoice_netting'].includes(g.origin)?g.invoice_ids.length+'张票净额为零':g.origin==='ledger_offset'?g.ledger_ids.length+'笔账内净额为零':g.ledger_ids.length+'笔账套 ↔ '+g.invoice_ids.length+'张票'}</span><b>{money(g.ledger_ids.reduce((n,id)=>n+(byId.get(id)?.cents||0),0))}</b></summary><div className="amount-pending-grid amount-group-grid">{[[g.ledger_ids,'账套凭证'],[g.invoice_ids,'发票明细']].map(([ids,title])=><section key={title as string}><h3>{title as string}</h3><div className="amount-scroll"><table><tbody>{(ids as string[]).map(id=>{const e=byId.get(id);return e?<tr key={id}><td><strong>{e.voucher||'原表未提供号码'}</strong><small>{e.sheet} 第{e.row}行</small></td><td className="amount-memo">{e.summary||'原表未提供摘要'}</td><td className="amount-number">{money(amount(e,dim))}</td><td><Evidence e={e}/></td></tr>:null})}</tbody></table></div></section>)}</div><details><summary>匹配依据</summary><p>{g.reason}</p></details></details>{g.status==='confirmed'?<button disabled={!!busy} onClick={()=>decide(g,'undo')}>撤销</button>:g.status==='suggested'?<button disabled={!!busy} onClick={()=>decide(g,'confirm')}>通过</button>:null}</div>
  const traceRow=(e:Entry)=>{const g=confirmed.find(x=>[...x.invoice_ids,...x.ledger_ids].includes(e.id));return <tr key={e.id} className={!g?'amount-trace-unmatched':''}><td><span className={`amount-trace-status ${g?'amount-trace-status-matched':'amount-trace-status-unmatched'}`}>{g?'已通过':'未匹配'}</span></td><td>{e.side==='invoice'?'票侧':'账侧'}</td><td><strong>{e.voucher||'原表未提供号码'}</strong><small>{e.date} · {e.sheet} 第{e.row}行</small></td><td className="amount-number">{money(amount(e,dim))}</td><td className="amount-memo">{e.party||'未提供客商'}<small>{e.summary||'原表未提供摘要'}</small></td><td>{g?<button className="amount-trace-link" onClick={()=>document.getElementById(`joint-group-${g.id}`)?.scrollIntoView({behavior:'smooth',block:'center'})}>匹配组 {g.id.slice(0,8)}</button>:'—'}</td><td><Evidence e={e}/></td></tr>}
  const traceGraph=(g:Group,index:number)=><article id={`joint-group-${g.id}`} className="amount-trace-graph"><header><div><strong>{traceGroupName(g,index)}</strong><small>{g.origin==='manual'?'人工匹配':g.origin==='local_auto'?'本地自动匹配':g.origin==='ai'?'AI建议':'金额核对组'}</small></div><div className="amount-trace-graph-actions"><b>{money(g.ledger_ids.reduce((n,id)=>n+(byId.get(id)?.cents||0),0))}</b>{g.status==='confirmed'&&<button disabled={!!busy} onClick={()=>decide(g,'undo')}>撤销并调整</button>}</div></header><div className="amount-trace-graph-grid"><section><h4>账面记录 <small>{g.ledger_ids.length}笔</small></h4><div className="amount-trace-node-list">{g.ledger_ids.map(id=>{const e=byId.get(id);return e?<div className="amount-trace-node" key={id}><strong>{e.voucher||'无凭证号'}</strong><b>{money(e.cents)}</b><small>{e.date} · 第{e.row}行 · {e.party||'未提供客商'}</small><span>{e.summary||'原表未提供摘要'}</span></div>:null})}</div></section><div className="amount-trace-bridge"><span>匹配关系</span><b>金额守恒</b><small>{g.reason}</small></div><section><h4>票面记录 <small>{g.invoice_ids.length}张</small></h4><div className="amount-trace-node-list">{g.invoice_ids.map(id=>{const e=byId.get(id);return e?<div className="amount-trace-node" key={id}><strong>{e.voucher||'无发票号'}</strong><b>{money(amount(e,dim))}</b><small>{e.date} · 第{e.row}行 · {e.party||'未提供客商'}</small><span>{e.summary||'原表未提供摘要'}</span></div>:null})}</div></section></div></article>
  return <div className={`joint-review amount-review ${large?'joint-review-large':''}`}>
    <header className="amount-heading"><div><h1>发票金额核对</h1><p>同凭证先组合 · 金额相等自动通过 · 同额时客商、项目优先</p></div><button onClick={()=>{setLarge(!large);localStorage.setItem('invoice-joint-large-font',String(!large))}}>{large?'标准字号':'大字号'}</button></header>
    {aiRunning&&review&&<div role="status"><button onClick={()=>void invoke('joint_cancel_ai',{id:review.id}).then(()=>setAiStatus('正在停止；已完成批次保留，可稍后继续')).catch(e=>setError(String(e)))}>停止 AI复核并保留检查点</button><span> {aiStatus}</span></div>}
    <details className="amount-import" open={!review}><summary>{review?'更换文件 / 新建核对':'导入本月文件'}</summary><div className="amount-file-grid">{['invoice','income','tax'].map(side=><div key={side}><button disabled={!!busy} onClick={()=>choose(side)}>选择{inputLabels[side]}{side==='invoice'?'':'（可多选）'}</button><small>{paths[side].length?paths[side].map(p=>p.split(/[\\/]/).pop()).join('；'):'未选择'}</small><small>{side==='invoice'?'税务局或开票系统原始导出':'用友原始导出或直接复制；不选差异比对表'}</small></div>)}</div><div className="amount-import-options"><label><input type="checkbox" checked={autoCloud} onChange={e=>setAutoCloud(e.target.checked)}/> 本地完成后运行 AI辅助增强</label><button disabled={!!busy} onClick={()=>setAiSettings(true)}>AI 设置</button><small>默认只在本地核对；勾选后向云端发送必要字段，原表证据按需读取。</small></div><div className="amount-actions"><button className="amount-primary" disabled={!!busy||!paths.invoice.length||(!paths.income.length&&!paths.tax.length)} onClick={startReview}>开始核对</button><button disabled={!!busy} onClick={()=>run('恢复任务…',()=>invoke<Review|null>('joint_review_load',{id:null}))}>恢复上次任务</button></div></details>
    {busy&&<div role="status" className="joint-progress"><span className="joint-spinner"/>{busy}</div>}{formatReady&&<div role="status" className="amount-note">{formatReady}</div>}{error&&<div role="alert" className="amount-error">{error}{/未识别到.*有效明细|缺少列/.test(error)&&<div style={{display:'flex',gap:8,flexWrap:'wrap',marginTop:8}}>{(['invoice','income','tax'] as const).flatMap(side=>paths[side].map(file=><button key={side+file} onClick={()=>setFormatHelp({file,side})}>AI 识别{inputLabels[side]}：{file.split(/[\\/]/).pop()}</button>))}</div>}</div>}
    {review&&<>
      {aiStatus&&!busy&&<p role="status" style={{fontSize:13,color:error?'#b91c1c':'#475569'}}>{error?'AI 未完成，请查看错误信息；本地结果已保留':aiStatus}</p>}<div className="amount-toolbar"><div className="amount-tabs">{['income','tax'].map(d=><button key={d} aria-pressed={dim===d} disabled={!review.files.some(f=>f.side===d)} onClick={()=>{setDim(d);setSelected([]);setSearch('')}}>{d==='income'?'收入核对':'销项税核对'}</button>)}</div><div className="amount-actions"><button disabled={!!busy} onClick={()=>run('重新组合剩余与本地自动记录…',()=>invoke<Review>('joint_rerun_local',{id:review.id}))}>重新本地核对</button><button className="amount-primary" disabled={!!busy} onClick={runAI} title="提交必要字段；原表证据按需读取，容量不足时最多拆成三批">AI辅助增强</button><button disabled={!!busy} onClick={exportResult}>导出</button></div></div>
      <div className="amount-stats"><div><span>账套剩余 · {buckets.size}张凭证 / {ledger.length}笔</span><strong>{money(ledgerTotal)}</strong></div><div><span>发票剩余 · {invoices.length}张</span><strong>{money(invoiceTotal)}</strong></div><div className={ledgerTotal!==invoiceTotal?'amount-warning':''}><span>未匹配净差 · 发票 − 账套</span><strong>{money(invoiceTotal-ledgerTotal)}</strong></div></div>
      <p className="amount-scope">本次范围：账套 {scopeLedger.length} 行 / {money(scopeLedger.reduce((n,e)=>n+e.cents,0))} 元 · 发票 {scopeInvoices.length} 张 / {money(scopeInvoices.reduce((n,e)=>n+amount(e,dim),0))} 元</p>
      {(aiOpen||review.ai_audit.some(x=>(x as {event?:string}).event==='batch_summary'))&&<section className="amount-ai-panel"><div className="amount-section-heading"><h2>{aiBatchSummary?.complete===false?'AI辅助增强 · 本轮未完成':'AI辅助增强结果'}</h2><strong>已有待确认 {aiSuggestions.length} 组 · 已复核账侧待核 {aiMissingLedger.length} 笔 · 已复核票侧待核 {aiMissingInvoices.length} 张</strong></div>
        {aiBatchSummary?.complete===false&&<details className="amount-fold"><summary>云端复核未完成{aiBatchSummary.capacity_exceeded?'：模型容量不足':''} · {aiUnreviewed.length} 条尚未完成本轮分析</summary>{aiUnreviewed.slice(0,80).map(e=><p key={e.id}>{e.side==='invoice'?'发票':'账套'} {e.voucher||'原表无号码'} · {e.sheet} 第{e.row}行 · {money(e.side==='invoice'?amount(e,dim):e.cents)} 元 · {e.summary||'原表未提供摘要'}</p>)}{aiUnreviewed.length>80&&<p>其余 {aiUnreviewed.length-80} 条可在原始明细中查看。</p>}</details>}
        {!aiBatchSummary&&<p className="amount-note">本轮云端尚未返回审阅范围；下方本地剩余明细仍可查看。</p>}
        <div className="amount-clusters" aria-label="差异归因筛选">{clusters.map(key=><button key={key} aria-pressed={clusterFilter===key} onClick={()=>setClusterFilter(key)}>{key} {key==='全部'?aiReviewedRemaining.length:aiReviewedRemaining.filter(e=>category(e)===key).length}</button>)}</div>
        {aiSuggestions.length>0&&<div className="amount-ai-suggestions">{aiSuggestions.map(groupView)}</div>}
        <div className="amount-pending-grid"><section><h3>账有票未对应 <small>{aiMissingLedger.length}笔</small></h3><div className="amount-scroll"><table><tbody>{aiMissingLedger.filter(cloudVisible).map(row)}</tbody></table>{!aiMissingLedger.length&&<p className="amount-empty">{aiBatchSummary?.complete===false?'本轮尚无已复核账侧差异':'账侧没有待核差异'}</p>}</div></section><section><h3>票有账未对应 <small>{aiMissingInvoices.length}张</small></h3><div className="amount-scroll"><table><tbody>{aiMissingInvoices.filter(cloudVisible).map(row)}</tbody></table>{!aiMissingInvoices.length&&<p className="amount-empty">{aiBatchSummary?.complete===false?'本轮尚无已复核票侧差异':'票侧没有待核差异'}</p>}</div></section></div>
        <details className="amount-fold"><summary>AI 逐条说明与运行提示</summary>{aiReviewedRemaining.filter(e=>finding(e)).map(e=><p key={e.id}><b>{e.voucher||`${e.sheet} 第${e.row}行`}</b>：{finding(e)}</p>)}{review.notices.filter(n=>n.startsWith('AI')).map((n,i)=><p key={i}>{n}</p>)}</details>
      </section>}
      <details className="amount-fold amount-trace-fold" open={!!traceQuery}>
        <summary>全量匹配追溯{traceQuery?` · 命中${traceRows.length}笔，已通过${traceMatched}笔，未匹配${traceUnmatched.length}笔`:''}</summary>
        <div className="amount-trace-toolbar"><label htmlFor="joint-trace-search">搜索全部原始记录</label><input id="joint-trace-search" placeholder="金额、凭证号、发票号、客商或摘要" value={traceQuery} onChange={e=>setSearch(e.target.value)}/><button disabled={!!busy} onClick={()=>run('重新校验匹配结果…',()=>invoke<Review>('joint_rerun_local',{id:review.id}))}>重新本地核对</button></div>
        <p className="amount-note">这里同时包含已通过和未匹配记录。未匹配记录会用“未匹配”标记，先撤销错误匹配，再到下方人工组合中更正。</p>
        {!traceQuery?<p className="amount-empty">输入金额或关键词开始追溯。</p>:!traceRows.length?<p className="amount-empty">没有找到匹配的原始记录。</p>:<>
          <div className="amount-trace-summary" aria-live="polite"><span className="amount-trace-summary-mode">{traceAmountQuery(traceQuery)!==null?'金额精确模式':'关键词模式'}</span><span>命中 {traceRows.length} 笔</span><span>账面 {traceLedger.length} 笔</span><span>票面 {traceInvoices.length} 张</span><span className="amount-trace-summary-matched">已通过 {traceMatched} 笔</span><span className="amount-trace-summary-unmatched">未匹配 {traceUnmatched.length} 笔</span><span>匹配组 {traceGroups.length} 组</span></div>
          <div className="amount-scroll amount-trace-scroll"><table><thead><tr><th>状态</th><th>方向</th><th>凭证/发票号</th><th>金额</th><th>客商与摘要</th><th>匹配组</th><th>原行</th></tr></thead><tbody>{traceRows.map(traceRow)}</tbody></table></div>
          {traceGroups.length>0&&<div className="amount-trace-groups"><h3>匹配关系图</h3>{traceGroups.map(traceGraph)}</div>}
        </>}
      </details>
      <div className="amount-section-heading"><h2>{pending.length?'需要核查的剩余记录':'本维度金额已全部核对'}</h2><input aria-label="搜索全部记录" placeholder="搜索全部记录：金额、凭证号、发票号或摘要" value={query} onChange={e=>setSearch(e.target.value)}/></div>
      {!!pending.length&&ledgerTotal===invoiceTotal&&<p className="amount-note">净差为零，仍有以下记录未成组。先核查这些凭证与发票，无需翻找已通过记录。</p>}
      <div className="amount-pending-grid"><section><h3>账有票未对应 <small>{ledger.length}笔 · 按金额降序</small></h3><div className="amount-scroll">{sortedBuckets.filter(([,xs])=>xs.some(visible)).map(([k,xs])=><div className="amount-voucher" key={k}><div className="amount-voucher-title"><strong>{xs[0].voucher||'无凭证号'} <small>{xs.length}笔 · {xs[0].date.slice(0,7)}</small></strong><b>{money(xs.reduce((n,e)=>n+e.cents,0))}</b></div><table><tbody>{xs.map(row)}</tbody></table></div>)}{!ledger.length&&<p className="amount-empty">账套本维度已全部通过</p>}</div></section><section><h3>票有账未对应 <small>{invoices.length}张 · 按金额降序</small></h3><div className="amount-scroll"><table><tbody>{invoices.filter(visible).map(row)}</tbody></table>{!invoices.length&&<p className="amount-empty">发票本维度已全部通过</p>}</div></section></div>
      <details className="amount-fold"><summary>人工组合 / 调整 {selected.length?`· 已选${selected.length}条`:''}</summary><p>在上面的剩余记录中勾选两侧，金额相等即可成组。发票 {money(selectedInvoice.reduce((n,e)=>n+amount(e,dim),0))}，账套 {money(selectedLedger.reduce((n,e)=>n+e.cents,0))}，差额 {money(selectedDiff)}</p><button disabled={!!busy||!selectedInvoice.length||!selectedLedger.length||selectedDiff!==0} onClick={()=>run('保存金额组合…',()=>invoke<Review>('joint_review_manual',{id:review.id,dimension:dim,invoiceIds:selectedInvoice.map(e=>e.id),ledgerIds:selectedLedger.map(e=>e.id),reason:'人工选择金额组合，双方精确到分相等'}))}>金额相等，确认通过</button><button onClick={()=>setSelected([])}>清空选择</button></details>
      <details className="amount-fold"><summary>已通过 {confirmed.length}组 · 展开查看或撤销</summary>{confirmed.map(groupView)}</details>
      <details className="amount-fold"><summary>文件范围、规则说明与原始诊断</summary><p>先对应负数凭证与红字发票；同凭证优先组合，同客商或项目的完整组合优先于跨项目凑数。剩余唯一正负票金额、税额同时为零时按金额抵销，保留原红冲号码。客商和日期不是后续金额匹配门槛；同额时全名、简称相近优先，其余按来源顺序分配。原始金额与正负号保留，已通过表示金额核对通过。</p><p>重新本地核对会重建本地自动组合，保留人工和AI已确认组；已撤销的本地组会重新参与组合。</p><table><thead><tr><th>文件</th><th>有效行</th><th>排除行</th><th>净额</th></tr></thead><tbody>{review.files.map((f,i)=><tr key={i}><td>{f.name}</td><td>{f.count}</td><td>{f.excluded}</td><td>{money(f.cents)}</td></tr>)}</tbody></table>{review.notices.map((n,i)=><p key={i}>{n}</p>)}<details><summary>AI调用记录</summary><pre>{JSON.stringify(review.ai_audit,null,2)}</pre></details></details>
    </>}
    <AISettingsPanel open={aiSettings} onClose={()=>setAiSettings(false)}/>
    {formatHelp&&<AiFormatAssistant file={formatHelp.file} side={formatHelp.side} onClose={()=>setFormatHelp(null)} onApplied={()=>{setError('');setFormatReady('新格式已通过整表校验，可重新点击“开始核对”。')}}/>}
  </div>
}
