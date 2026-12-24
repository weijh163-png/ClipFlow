import { useEffect, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { api, type Role } from './api'

type Suitability = Record<"analysis" | "audit" | "synthesis", { ok?: boolean }>
type Result = { model: string; name: string; ok: boolean; fixed?: boolean; detail: string; suitability?: Suitability; latency_ms: number; context_length: number; output_limit?: number; expiration_date?: string }
type Plan = { provider?: string; strategy: string; roles: Record<string,string>; role_options?: Record<string,{ category: string; candidates: string[]; reason: string }>; verified: string[]; applied_at: number }
type ScanState = { running: boolean; provider?: string; active_model?: string; stale_report?: boolean; report?: { id: string; provider?: string; source?: string; catalog_at?: number; total: number; fixed_total?: number; dynamic_total?: number; results: Result[]; complete: boolean; cancelled?: boolean }; selected?: Plan }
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
  const testedUsable=[...(state.report?.results||[])].filter(r=>r.ok&&r.fixed!==false).sort((a,b)=>a.latency_ms-b.latency_ms||a.model.localeCompare(b.model))
  const provider=state.provider||state.report?.provider||'openrouter'
  const paid=provider==='deepseek'
  const usable=(paid?testedUsable.filter(r=>r.model===state.active_model):testedUsable)
  const label=(r:Result)=>r.name||r.model
  const category=(roleId:string)=>["leader","reporter","orchestrator"].includes(roleId)?"synthesis":["auditor","devil","evidence_reviewer","historical_decision_researcher"].includes(roleId)?"audit":"analysis"
  const proposed=(role:Role,index:number,strategy:string)=>{
    const ranked=[...usable].sort((a,b)=>Number(!a.suitability?.[category(role.id) as keyof Suitability]?.ok)-Number(!b.suitability?.[category(role.id) as keyof Suitability]?.ok)||a.latency_ms-b.latency_ms||a.model.localeCompare(b.model))
    return ranked[strategy==='speed'?0:index%Math.max(1,ranked.length)]?.model||'测试完成后生成'
  }
  return <section className="rounded-lg border border-border p-3 space-y-2 text-[11px]">
    <strong>{paid?'测试 DeepSeek 官方模型并生成角色方案':'批量测试全部公开免费模型并生成角色方案'}</strong>
    <p className="text-muted-foreground">{paid
      ? `读取并完整列出 DeepSeek 官方模型目录。只有你点击下方按钮后才会对每个候选发送一条合成短题，可能产生官方 API 费用；不会发送议题或财务资料。应用方案时只使用当前明确选择的 ${state.active_model || 'Flash'}，不会自动改用 Pro。`
      : <>读取 OpenRouter 公开目录的全部零价文本模型，包含没有 <code>:free</code> 后缀的限时体验模型。动态路由仅展示，不会被固定给专家；每个固定候选都接受同一条合成测试。</>}</p>
    <div className="flex gap-2"><button className="cv-btn" disabled={state.running||applying} onClick={()=>void scan()}>{paid?'测试全部官方模型（可能计费）':'刷新并测试全部免费模型'}</button>{state.running&&<button className="cv-btn" onClick={()=>void invoke('dc_cancel_model_scan')}>停止测试，保留结果</button>}</div>
    {state.stale_report&&<p role="status" className="text-amber-700">旧扫描结果不再代表完整目录，请重新测试。</p>}
    {state.report&&<p role="status">{state.running?'测试中':state.report.complete?'本轮测试完成':'本轮测试未完成'}：发现 {state.report.total} 个 · 可固定 {state.report.fixed_total??state.report.total} 个 · 动态 {state.report.dynamic_total??0} 个 · 已测 {state.report.results.length} 个 · 通过 {testedUsable.length} 个{paid?` · 当前模型可入方案 ${usable.length} 个`:''}{state.report.catalog_at?` · 目录读取于 ${new Date(state.report.catalog_at*1000).toLocaleString('zh-CN')}`:''}</p>}
    {error&&<p role="alert" className="text-red-600">{error}</p>}
    <div style={{maxHeight:260,overflow:'auto'}}>{state.report?.results.map(r=><div key={r.model} className="border-b border-border py-1.5"><b>{r.ok?'可用':'未通过'}{r.fixed===false?'（动态路由，仅展示）':''} · {label(r)}</b><p>{r.model} · {(r.latency_ms/1000).toFixed(1)}秒 · 上下文 {r.context_length||'未知'}{r.expiration_date?` · 体验到期 ${r.expiration_date}`:''}</p>{r.ok&&<small>适配：{r.suitability?.analysis?.ok?'分析':'分析待观察'} · {r.suitability?.audit?.ok?'审查':'审查待观察'} · {r.suitability?.synthesis?.ok?'综合':'综合待观察'}</small>}<small className="block text-muted-foreground">{r.detail}</small></div>)}</div>
    {usable.length>0&&<>
      <p>{paid?`已测试的官方模型全部保留在上方清单；当前方案只使用你在 AI 设置中明确选择的 ${state.active_model || 'Flash'}，不会自动改用其他收费模型。`:'推荐按角色所需的分析、审查或综合样例完成度与本轮耗时排序，不代表复杂业务质量排名。动态路由不会被固定给专家。'}模型运行失败时，同一专家会依次尝试自己的完整候补链。</p>
      {(['balanced','speed'] as const).map(strategy=><details key={strategy} className="border border-border rounded p-2"><summary>{strategy==='balanced'?'推荐：按角色智能分工':'速度优先：各角色先用本次最快模型'}</summary>
        <div style={{maxHeight:160,overflow:'auto'}}>{roles.map((r,i)=><p key={r.id}>{r.name} → {state.selected?.strategy===strategy?state.selected.roles[r.id]:proposed(r,i,strategy)}</p>)}</div>
        {usable.length<2&&<p>目前只有一个模型通过，无法形成模型多样性。</p>}
        <button className="cv-btn mt-2" disabled={state.running||applying} onClick={()=>void apply(strategy)}>应用并固定此方案</button>
      </details>)}
    </>}
    {state.selected&&<details>
      <summary>当前固定方案：{state.selected.strategy==='speed'?'速度优先':'按角色智能分工'}（只有再次应用才替换）</summary>
      {Object.entries(state.selected.roles).map(([role,model])=>{
        const option=state.selected?.role_options?.[role]
        return <div key={role}><p>{roles.find(r=>r.id===role)?.name||role} → {model}</p>
          <small className="text-muted-foreground">{option?.reason}{option?.candidates?.length?`；完整候补 ${option.candidates.slice(1).join(' → ')||'无'}`:''}</small>
        </div>
      })}
    </details>}
    <p className="text-muted-foreground">已运行会话保留原来的模型快照；方案用于后续新会话。刷新测试本身不会替换方案。{paid?'DeepSeek 调用按你的官方账户计费；未在 AI 设置中明确选中 Pro 时，Pro 不会进入任何专家的候补链。':'动态路由不进入固定方案。'}</p>
  </section>
}
