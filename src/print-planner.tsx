import { useEffect, useMemo, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { open } from '@tauri-apps/plugin-dialog'
import { X, FolderSearch, Copy, Sparkles, BookOpen, ArrowDownWideNarrow } from 'lucide-react'
import { LOCAL, SHARED, empty, checkFiles, ordered, scoped, type Named, type FileCheck, type Library, type Match, type Link } from './lib/business'
import { attach, printMatcher, planAssignments, projectSlots, memorySuggestion } from './lib/print-matching'
import type { QueueFile } from './batch-print-app'

export type Plan={projectText?:string;infer:boolean;scope:string;projects:string[];priority:string;expected:string;matches:Record<string,Match>;alerts:Record<string,string[]>}
export const newPlan:Plan={infer:true,scope:LOCAL,projects:[],priority:'申请表、结算单、发票、回单',expected:'',matches:{},alerts:{}}
type Found=Named&{match:Match}
export default function PrintPlanner({files,initial,onClose,apply,add}:{
  files:QueueFile[];initial:Plan;onClose:()=>void;apply:(p:Plan,files:QueueFile[])=>void;add:(paths:string[])=>Promise<void>
}){
  const [db,setDb]=useState<Library>(empty)
  const [scope,setScope]=useState(initial.scope)
  const [infer,setInfer]=useState(initial.infer)
  const [text,setText]=useState(initial.projectText??initial.projects.join('\n'))
  const [priority,setPriority]=useState(initial.priority)
  const [expected,setExpected]=useState(initial.expected)
  const [meta,setMeta]=useState<FileCheck[]>([])
  const [choices,choose]=useState<Record<string,Match>>(()=>Object.fromEntries(Object.entries(initial.matches).filter(([,m])=>m.reason==='手动指定')))
  const [activePath,activate]=useState('')
  const [toggled,toggle]=useState<Set<string>>(new Set())
  const included=(f:QueueFile)=>!f.error && f.selected!==toggled.has(f.path)
  const [mode,filter]=useState('全部')
  const [working,work]=useState('')
  const [notice,tell]=useState('')
  const [checked,setChecked]=useState(false)
  const [loaded,ready]=useState(false)
  const [found,setFound]=useState<Found[]|null>(null)
  const [remember,setRemember]=useState<Link|null>(null)
  const slots=useMemo(()=>projectSlots(text),[text])
  const projects=useMemo(()=>slots.map(s=>s.name),[slots])
  const match=useMemo(()=>printMatcher(slots,scoped(db.rows,scope),infer),[slots,db,scope,infer])
  const [bodies,setBodies]=useState<Record<string,string>>({})
  const valid=useMemo(()=>files.filter(f=>!f.error),[files])
  const paths=JSON.stringify(valid.map(f=>f.path))
  useEffect(()=>{
    let live=true
    let version=0
    const refresh=()=>{
      const n=++version
      ready(false)
      void invoke<Library>('business_index').then(d=>{if(live&&version===n)setDb(d)}).catch(e=>{if(live)tell('知识库暂时不可用，仍可手工排序。'+String(e))}).finally(()=>{if(live&&version===n)ready(true)})
    }
    const off=listen('business-changed',refresh)
    void off.then(()=>{if(live)refresh()})
    return()=>{live=false;void off.then(fn=>fn())}
  },[])
  useEffect(()=>{
    let live=true
    setMeta([]);setBodies({});setChecked(false)
    void invoke<FileCheck[]>('print_checks',{paths:JSON.parse(paths)}).then(d=>{if(live)setMeta(d)}).catch(e=>{if(live)tell("未完成文件检查，应用前请手工核对。"+String(e))}).finally(()=>{if(live)setChecked(true)})
    return()=>{live=false}
  },[paths])
  const preliminary=useMemo(()=>files.map(f=>match(f)),[files,match])
  const needed=useMemo(()=>preliminary.filter(q=>q.read && !choices[q.file.path] && !(q.file.path in bodies))
    .map(q=>q.file.path),[preliminary,choices,bodies])
  useEffect(()=>{
    if(!loaded||!checked||!needed.length)return
    let live=true
    const batch=needed.slice(0,12)
    const timer=setTimeout(()=>{
      void invoke<(string|null)[]>('print_pdf_hints',{paths:batch}).catch(()=>[] as string[]).then(values=>{
        if(live)setBodies(prev=>({...prev,...Object.fromEntries(batch.map((p,i)=>[p,values[i]||'']))}))
      })
    },150)
    return()=>{live=false;clearTimeout(timer)}
  },[needed,loaded,checked])
  const matches=useMemo(()=>{
    const digests=new Map(meta.map(m=>[m.path,m.digest]))
    return planAssignments(preliminary.map((q,i)=>{
      const f=files[i],body=bodies[f.path]
      const proposal=q.read && body ? match({...f,body}) : q
      return {...proposal,file:{...f,selected:included(f),digest:digests.get(f.path)}}
    }),slots,choices)
  },[files,meta,preliminary,bodies,match,slots,choices,toggled])
  const {alerts,target}=useMemo(()=>{
    const checked=checkFiles(valid,meta,expected)
    for(const f of valid){
      const notes=checked.alerts.get(f.path)
      if(notes?.some(n=>n.startsWith('内容相同'))){
        const m=matches[f.path]
        if(m.instance && slots[m.position!]?.total===1)notes.push('重复附件，请核对是否合并')
      }
    }
    return checked
  },[valid,meta,expected,matches,slots])
  const used=new Set(valid.filter(included).map(f=>matches[f.path].instance))
  const missingSlots=slots.filter(s=>!used.has(s.id))
  const missing=missingSlots.map(s=>s.label)
  const sorted=useMemo(()=>ordered(files,projects,matches,priority.split(/[、,，;；\n]/).map(t=>t.trim()).filter(Boolean)),[files,projects,matches,priority])
  const qNeedsReview=(path:string)=>bodies[path]==='' && infer && !choices[path]
  const uncertain=(m:Match)=>!m.project||/推测|AI/.test(m.reason)
  const pending=valid.filter(f=>uncertain(matches[f.path]))
  const show=sorted.filter(f=>mode==='全部'||(mode==='待核对'?uncertain(matches[f.path]):alerts.has(f.path)))
  const run=async(label:string,fn:()=>Promise<void>)=>{work(label);tell('');try{await fn()}catch(e){tell(String(e))}finally{work('')}}
  const manual=(path:string,id:string)=>{
    const slot=slots.find(s=>(s.total===1?s.name:s.id)===id)
    const m={project:'',reason:'手动指定',clue:matches[path].clue}
    choose(prev=>({...prev,[path]:slot?attach(slot,m):m}))
  }
  const checkAI=()=>run('AI 正在核对文件名…',async()=>{
    const pool=pending.filter(f=>!choices[f.path]&&!matches[f.path].candidates?.length)
    if(!pool.length){tell('没有需要 AI 辅助的文件。多个项目共用同一名称时请手动指定。');return}
    if(!window.confirm('仅将 '+pool.length+' 个待核对文件名及粘贴的项目名称提交给已配置的 AI 服务。不会发送文件正文、目录或对账资料。继续？'))return
    let n=0
    for(let i=0;i<pool.length;i+=40){
      const batch=pool.slice(i,i+40)
      const pairs=await invoke<number[][]>('print_ai_match',{names:batch.map(f=>f.name),projects})
      const suggestions:Record<string,Match>={}
      for(const [fi,pi] of pairs)if(batch[fi]&&slots[pi]&&slots[pi].total===1){suggestions[batch[fi].path]=attach(slots[pi],{project:projects[pi],reason:'AI 建议 · 请核对'});n++}
      choose(prev=>({...prev,...suggestions}))
    }
    tell('AI 提供了 '+n+' 条建议，请核对后应用。未自动写入知识库。')
  })
  const find=()=>run('正在查找缺失项目…',async()=>{
    const folder=await open({directory:true})
    if(typeof folder!=='string')return
    const all=await invoke<string[]>('batch_print_list_folder',{path:folder})
    const existing=new Set(files.map(f=>f.path.toLowerCase()))
    const result=all.filter(p=>!existing.has(p.toLowerCase())).map(path=>{
      const name=path.split(/[\\/]/).pop()||path
      const q=match({path,name})
      const candidates=q.edges.filter(e=>!used.has(e.slot.id))
      return {name,path,match:candidates.length===1?attach(candidates[0].slot,candidates[0].match):q.base}
    }).filter(f=>!f.name.startsWith('~$')&&!!f.match.instance)
    if(!result.length)tell('所选目录及子目录中没有找到可匹配的缺失文件。')
    else setFound(result)
  })
  const saveMemory=()=>run('正在保存关系…',async()=>{
    if(!remember)return
    await invoke('business_change',{items:[remember]})
    tell('已记住这条关系，可在语义知识库撤销。');setRemember(null)
  })
  const reset=()=>{choose({});filter('全部');tell('')}
  return <div className="print-modal"><section role="dialog" aria-label="按项目智能排序" className="plan">
    <header><ArrowDownWideNarrow/><h2>按项目智能排序</h2>
      <button className="push" onClick={()=>void invoke('open_knowledge_graph')}><BookOpen/>语义知识库</button>
      <button aria-label="关闭" disabled={!!working} onClick={onClose}><X/></button></header>
    <div className="plan-columns">
      <aside>
        <label>项目顺序 · {projects.length} 个<textarea disabled={!!working} value={text} onChange={e=>{setText(e.target.value);reset()}} placeholder={'直接粘贴 Excel 项目列，每行一个\n\n安徽工业大学\n合肥工业大学\n中国科学技术大学'}/></label>
        <label className="plan-infer"><input type="checkbox" checked={infer} disabled={!!working}
          onChange={e=>{setInfer(e.target.checked);tell('');filter('全部')}}/>自动推测简称</label>
        <small className="plan-example">{infer?'同校按校区、食堂和楼层区分。重名保留每一行，可粘贴带表头的凭证号和期间。疑难 PDF 在本机核对前两页文字。':'仅自动匹配项目名称和已确认关系。'}</small>
        <label>使用知识范围<select value={scope} disabled={!!working} onChange={e=>{setScope(e.target.value);reset()}}>{[...new Set([LOCAL,SHARED,...db.rows.map(r=>r.scope)])].map(s=><option key={s}>{s}</option>)}</select></label>
        <label>组内顺序 · 关键词用顿号隔开<input value={priority} onChange={e=>setPriority(e.target.value)}/></label>
        <label>核对月份 {target&&!expected?' · 推断为 '+target:''}<input type="month" value={expected} onChange={e=>setExpected(e.target.value)}/></label>
        <small>按文件名检查年月和版本。相同内容按原文件核验，修改时间仅供参考。</small>
      </aside>
      <div className="plan-main">
        <nav>{['全部','待核对','异常'].map((t,i)=><button key={t} aria-pressed={mode===t} onClick={()=>filter(t)}>{t} {[files.length,pending.length,alerts.size][i]}</button>)}
        <button className="push" onClick={checkAI} disabled={!projects.length||!pending.length||!!working||!loaded}><Sparkles/>AI 辅助</button></nav>
        {!!missing.length&&<div className="plan-missing"><div><b>缺少 {missing.length} 个项目</b>
          <button onClick={()=>void navigator.clipboard.writeText(missing.join('\r\n')).then(()=>tell('缺失清单已复制')).catch(e=>tell(String(e)))}><Copy/>复制清单</button>
          <button disabled={!!working||!loaded} onClick={find}><FolderSearch/>到文件夹查找</button></div>
          <p>{missing.join('、')}</p></div>}
        <div className="plan-list">{show.map(f=>{
          const m=matches[f.path],notes=alerts.get(f.path)
          return <article key={f.path} data-alert={!!notes||uncertain(m)}>
            <input type="checkbox" title="本次参与打印" disabled={!!f.error} checked={included(f)} onChange={()=>toggle(old=>{const next=new Set(old);if(next.has(f.path))next.delete(f.path);else next.add(f.path);return next})}/>
            <div><strong title={f.path}>{f.name}</strong><small>{m.reason}{qNeedsReview(f.path)?' · PDF 未取得可用文字':''}{notes?' · '+notes.join(' · '):''}</small></div>
            <select onFocus={()=>activate(f.path)} onPointerDown={()=>activate(f.path)} onBlur={()=>activate('')} disabled={!!f.error||!!working} aria-label={'指定项目 '+f.name} value={m.position==null?'':slots[m.position].total===1?m.project:m.instance} onChange={e=>manual(f.path,e.target.value)}>
              <option value="">{m.candidates?.length?"请选择项目 · 排最后":"未匹配 · 排最后"}</option>
              {(activePath===f.path?slots.slice().sort((a,b)=>Number(!!m.candidates?.includes(b.name))-Number(!!m.candidates?.includes(a.name))):
                m.position!=null?[slots[m.position]]:[]).map(s=><option key={s.id} value={s.total===1?s.name:s.id}>{m.candidates?.includes(s.name)&&!m.project?'建议 · ':''}{s.label}</option>)}
            </select>
            <button disabled={!m.project||!!working} onClick={()=>setRemember(memorySuggestion(scope,f.name,m))}>记住</button>
          </article>
        })}{!show.length&&<p>这个分类下没有文件。</p>}</div>
      </div>
    </div>
    <footer><small role="status">{working||notice||db.warnings.join(' · ')||(!loaded?'加载知识库…':!checked?'正在核对内容…':needed.length?'本机核对 PDF 文字，剩余 '+needed.length+' 份…':'预览不会改动原文件。未匹配文件默认排在末尾。')}</small>
      <button disabled={!!working} onClick={onClose}>取消</button>
      <button className="solid" disabled={!!working||!loaded||!checked||!!needed.length||!projects.length} onClick={()=>apply({infer,scope,projects,projectText:text,priority,expected,matches,alerts:Object.fromEntries(alerts)},sorted.map(f=>toggled.has(f.path)?{...f,selected:included(f)}:f))}>应用排序</button>
    </footer>
    {found&&<div className="print-modal"><div className="plan-confirm"><h2>找到 {found.length} 个候选文件</h2>
      <p>移除不需要的文件后再加入队列。</p>{found.map(f=><article key={f.path}><div><b>{f.match.project} · {f.match.reason}</b><p>{f.path}</p></div><button onClick={()=>setFound(found.filter(x=>x!==f))}>移除</button></article>)}
      <footer><button onClick={()=>setFound(null)}>取消</button><button disabled={!found.length||!!working} className="solid" onClick={()=>run('正在加入…',async()=>{await add(found.map(f=>f.path));setFound(null);filter('全部')})}>加入队列</button></footer>
    </div></div>}
    {remember&&<div className="print-modal"><div className="plan-confirm"><h2>确认后在知识库记住</h2>
      <p>{scope}　{remember.name}</p>
      <label>关系<select value={remember.kind} onChange={e=>setRemember({...remember,kind:e.target.value})}>{['项目简称','打印模板','关联客商','付款单位','开票客商','供应商'].map(x=><option key={x}>{x}</option>)}</select></label>
      {remember.kind==='打印模板'&&<p>自动忽略年月。优先看本次档口与 PDF 文字，模板只用于辅助排序。</p>}
      <label>{remember.kind==='打印模板'?'文件名模板':'简称或客商名称'}<input value={remember.other} onChange={e=>setRemember({...remember,other:e.target.value})}/></label>
      <small>{notice}</small><footer><button onClick={()=>setRemember(null)}>返回</button><button className="solid" disabled={!!working} onClick={saveMemory}>确认记住</button></footer>
    </div></div>}
  </section></div>
}
