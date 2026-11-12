import { useEffect, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { api, type Role } from './api'

type Suitability = Record<"analysis" | "audit" | "synthesis", { ok?: boolean }>
type Result = { model: string; name: string; ok: boolean; fixed?: boolean; detail: string; suitability?: Suitability; latency_ms: number; context_length: number; expiration_date?: string }
type Plan = { strategy: string; roles: Record<string,string>; role_options?: Record<string,{ category: string; candidates: string[]; reason: string }>; verified: string[]; applied_at: number }
type ScanState = { running: boolean; report?: { id: string; source?: string; total: number; results: Result[]; complete: boolean; cancelled?: boolean }; selected?: Plan }
export default function ModelScanPanel() {
  const [state,setState]=useState<ScanState>({running:false})
  const [roles,setRoles]=useState<Role[]>([])
  const [error,setError]=useState('')
  const [applying,setApplying]=useState(false)
  const load=()=>invoke<ScanState>('dc_model_scan_status').then(setState).catch(e=>setError(String(e)))
  useEffect(()=>{void load();void api.listRoles().then(setRoles);let disposed=false;let stop:(()=>void)|undefined;
    void listen('dc-model-scan',()=>void load()).then(f=>{if(disposed)f();else stop=f});
    const timer=window.setInterval(()=>void load(),2000)
    return()=>{disposed=true;stop?.();window.clearInterval(timer)}
  },[])
  const scan=async()=>{setError('');setState(s=>({...s,running:true}));try{setState(await invoke<ScanState>('dc_scan_free_models'))}catch(e){setError(String(e));await load()}}
  const apply=async(strategy:string)=>{if(!state.report)return;setApplying(true);setError('');try{await invoke('dc_apply_model_plan',{scanId:state.report.id,strategy});await load()}catch(e){setError(String(e))}finally{setApplying(false)}}
  const usable=[...(state.report?.results||[])].filter(r=>r.ok&&r.fixed!==false).sort((a,b)=>a.latency_ms-b.latency_ms||a.model.localeCompare(b.model))
  const label=(r:Result)=>r.name||r.model
  const category=(roleId:string)=>["leader","reporter","orchestrator"].includes(roleId)?"synthesis":["auditor","devil","evidence_reviewer","historical_decision_researcher"].includes(roleId)?"audit":"analysis"
  const proposed=(role:Role,index:number,strategy:string)=>{
    const ranked=[...usable].sort((a,b)=>Number(!a.suitability?.[category(role.id) as keyof Suitability]?.ok)-Number(!b.suitability?.[category(role.id) as keyof Suitability]?.ok)||a.latency_ms-b.latency_ms||a.model.localeCompare(b.model))
    return ranked[strategy==='speed'?0:index%Math.max(1,ranked.length)]?.model||'测试完成后生成'
  }
  return <section className="rounded-lg border border-border p-3 space-y-2 text-[11px]">
    <strong>批量测试公开免费模型并生成角色方案</strong>
    <p className="text-muted-foreground">读取 OpenRouter 公开目录的全部零价文本模型，包含没有 <code>:free</code> 后缀的限时体验模型。每个模型只接收一条合成测试，不发送议题资料；检验连接、中文、计算、JSON，以及分析、审查、综合三类短任务。并发 2 路并按免费额度安全排队。</p>
    <div className="flex gap-2"><button className="cv-btn" disabled={state.running||applying} onClick={()=>void scan()}>刷新并测试全部免费模型</button>{state.running&&<button className="cv-btn" onClick={()=>void invoke('dc_cancel_model_scan')}>停止测试，保留结果</button>}</div>
    {state.report&&<p role="status">{state.running?'测试中':state.report.complete?'本轮测试完成':'本轮测试未完成'}：{state.report.results.length}/{state.report.total} 个 · 通过 {usable.length} 个</p>}
    {error&&<p role="alert" className="text-red-600">{error}</p>}
    <div style={{maxHeight:260,overflow:'auto'}}>{state.report?.results.map(r=><div key={r.model} className="border-b border-border py-1.5"><b>{r.ok?'可用':'未通过'}{r.fixed===false?'（动态路由，仅展示）':''} · {label(r)}</b><p>{r.model} · {(r.latency_ms/1000).toFixed(1)}秒 · 上下文 {r.context_length||'未知'}{r.expiration_date?` · 体验到期 ${r.expiration_date}`:''}</p>{r.ok&&<small>适配：{r.suitability?.analysis?.ok?'分析':'分析待观察'} · {r.suitability?.audit?.ok?'审查':'审查待观察'} · {r.suitability?.synthesis?.ok?'综合':'综合待观察'}</small>}<small className="block text-muted-foreground">{r.detail}</small></div>)}</div>
    {usable.length>0&&<>
      <p>推荐按角色所需的分析、审查或综合样例完成度与本轮耗时排序，不代表复杂业务质量排名。动态路由不会被固定给专家；模型体验到期或运行失败时，同一专家会依次尝试自己的候补。</p>
      {(['balanced','speed'] as const).map(strategy=><details key={strategy} className="border border-border rounded p-2"><summary>{strategy==='balanced'?'推荐：多模型分工（尽量分散独立视角）':'速度优先：各角色先用本次最快模型'}</summary>
        <div style={{maxHeight:160,overflow:'auto'}}>{roles.map((r,i)=><p key={r.id}>{r.name} → {state.selected?.strategy===strategy?state.selected.roles[r.id]:proposed(r,i,strategy)}</p>)}</div>
        {usable.length<2&&<p>目前只有一个模型通过，无法形成模型多样性。</p>}
        <button className="cv-btn mt-2" disabled={state.running||applying} onClick={()=>void apply(strategy)}>应用并固定此方案</button>
      </details>)}
    </>}
    {state.selected&&<details><summary>当前固定方案：{state.selected.strategy==='speed'?'速度优先':'多模型分工'}（只有再次应用才替换）</summary>{Object.entries(state.selected.roles).map(([role,model])=><div key={role}><p>{roles.find(r=>r.id===role)?.name||role} → {model}</p><small className="text-muted-foreground">{state.selected.role_options?.[role]?.reason}{state.selected.role_options?.[role]?.candidates?.length?`；候补 ${state.selected.role_options[role].candidates.slice(1,4).join(' → ')}`:''}</small></div>)}</details>}
    <p className="text-muted-foreground">已运行会话保留原来的模型快照；方案用于后续新会话。临时故障候补会记录实际模型，不改写固定首选。刷新测试本身不会替换方案。</p>
  </section>
}
