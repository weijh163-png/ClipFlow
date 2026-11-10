import { useEffect, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { api, type Role } from './api'

type Result = { model: string; name: string; ok: boolean; detail: string; latency_ms: number; context_length: number; expiration_date?: string }
type Plan = { strategy: string; roles: Record<string,string>; verified: string[]; applied_at: number }
type ScanState = { running: boolean; report?: { id: string; total: number; results: Result[]; complete: boolean; cancelled?: boolean }; selected?: Plan }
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
  const usable=[...(state.report?.results||[])].filter(r=>r.ok).sort((a,b)=>a.latency_ms-b.latency_ms||a.model.localeCompare(b.model))
  return <section className="rounded-lg border border-border p-3 space-y-2 text-[11px]">
    <strong>批量测试免费模型与固定角色方案</strong>
    <p className="text-muted-foreground">读取当前账户可见的全部零价文本模型，包含目录中限时免费的模型。每个模型发送一次小型合成测试（消耗免费调用额度，不发送议题资料），并发 2 路。检验连接、中文、固定计算、JSON 和完整返回。</p>
    <div className="flex gap-2"><button className="cv-btn" disabled={state.running||applying} onClick={()=>void scan()}>刷新并测试全部免费模型</button>{state.running&&<button className="cv-btn" onClick={()=>void invoke('dc_cancel_model_scan')}>停止测试，保留结果</button>}</div>
    {state.report&&<p role="status">{state.running?'测试中':state.report.complete?'本轮测试完成':'本轮测试未完成'}：{state.report.results.length}/{state.report.total} 个 · 通过 {usable.length} 个</p>}
    {error&&<p role="alert" className="text-red-600">{error}</p>}
    <div style={{maxHeight:180,overflow:'auto'}}>{state.report?.results.map(r=><div key={r.model} className="border-b border-border py-1"><b>{r.ok?'可用':'未通过'} · {r.name||r.model}</b><p>{r.model} · {(r.latency_ms/1000).toFixed(1)}秒 · 上下文 {r.context_length||'未知'}{r.expiration_date?` · 体验到期 ${r.expiration_date}`:''}</p><small>{r.detail}</small></div>)}</div>
    {usable.length>0&&<>
      <p>推荐以本次小样本耗时和格式正确性为依据，不代表复杂业务质量排名。模型体验到期或运行失败时，会依次尝试已选方案中的其他可用模型。</p>
      {(['balanced','speed'] as const).map(strategy=><details key={strategy} className="border border-border rounded p-2"><summary>{strategy==='balanced'?'推荐：多模型分工（尽量分散独立视角）':'速度优先：各角色先用本次最快模型'}</summary>
        <div style={{maxHeight:160,overflow:'auto'}}>{roles.map((r,i)=><p key={r.id}>{r.name} → {usable[strategy==='speed'?0:i%usable.length].model}</p>)}</div>
        {usable.length<2&&<p>目前只有一个模型通过，无法形成模型多样性。</p>}
        <button className="cv-btn mt-2" disabled={state.running||applying} onClick={()=>void apply(strategy)}>应用并固定此方案</button>
      </details>)}
    </>}
    {state.selected&&<details><summary>当前固定方案：{state.selected.strategy==='speed'?'速度优先':'多模型分工'}（只有再次应用才替换）</summary>{Object.entries(state.selected.roles).map(([role,model])=><p key={role}>{roles.find(r=>r.id===role)?.name||role} → {model}</p>)}</details>}
    <p className="text-muted-foreground">已运行会话保留原来的模型快照；方案用于后续新会话。临时故障候补会记录实际模型，不改写固定首选。刷新测试本身不会替换方案。</p>
  </section>
}
