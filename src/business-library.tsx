import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { open, save } from '@tauri-apps/plugin-dialog'
import { writeFile } from '@tauri-apps/plugin-fs'
import { Search, Plus, RotateCcw, Upload, Download, BookOpen, ArrowRight, RefreshCw } from 'lucide-react'
import { empty, LOCAL, SHARED, kinds, scoped, queryLinks, conflicts, type Link, type Library } from './lib/business'
import Graph from './knowledge-app'
import './business.css'

export default function BusinessLibrary(){
  const [db,setDb]=useState<Library>(empty)
  const [tab,setTab]=useState('全部')
  const [query,setQuery]=useState('')
  const [scope,setScope]=useState('')
  const [busy,setBusy]=useState(false)
  const [notice,tell]=useState('')
  const [limit,more]=useState(80)
  const [edit,setEdit]=useState<Link|null>(null)
  const [previous,setPrevious]=useState<Link|null>(null)
  const [imports,setImports]=useState<Link[]>([])
  const search=useRef<HTMLInputElement>(null)
  const version=useRef(0)
  const refresh=useCallback(async()=>{
    const seq=++version.current
    try{const next=await invoke<Library>('business_index');if(seq===version.current)setDb(next)}
    catch(e){tell(String(e))}
  },[])
  useEffect(()=>{
    let disposed=false
    const take=async()=>{
      if(disposed)return
      const q=await invoke<string|null>('take_business_search')
      if(q===null)return
      setTab('全部');setScope('');setQuery(q);setEdit(null);setImports([])
      tell(q?'':'未读到选中文字，可在搜索框粘贴客商或项目名称')
      requestAnimationFrame(()=>search.current?.focus())
    }
    const off=listen('business-search',()=>{void take();void refresh()})
    void off.then(take)
    const changed=listen('business-changed',refresh)
    void refresh()
    return ()=>{disposed=true;void off.then(f=>f());void changed.then(f=>f())}
  },[refresh])
  useEffect(()=>{more(80)},[query,scope,tab])
  const scopes=useMemo(()=>[...new Set([LOCAL,SHARED,...db.rows.map(r=>r.scope)])],[db])
  const rows=useMemo(()=>scoped(db.rows,scope),[db,scope])
  const conflict=useMemo(()=>conflicts(rows),[rows])
  const matches=useMemo(()=>queryLinks(rows,query).filter(r=>tab==='全部'||(tab==='待确认'&&!r.confirmed)||
    (tab==='有多种对应'&&conflict(r))||(tab==='简称'&&r.kind.endsWith('简称'))||(tab==='项目与客商'&&!r.kind.endsWith('简称')))
    .sort((a,b)=>Number(b.confirmed)-Number(a.confirmed)||(b.latest||'').localeCompare(a.latest||'')||a.name.localeCompare(b.name,'zh-CN')),[rows,query,tab,conflict])
  const run=async(fn:()=>Promise<void>)=>{setBusy(true);tell('');try{await fn()}catch(e){tell(String(e))}finally{setBusy(false)}}
  const change=(items:Link[],remove?:Link|null,undo?:number)=>run(async()=>{
    await invoke('business_change',{items,remove,undo})
    setEdit(null);setImports([]);tell(undo?'已撤销上一次变动':items.length?'已保存，可在学习记录中撤销':'已从业务索引移除，原始单据保留')
  })
  const create=(r?:Link)=>{
    setPrevious(r??null)
    setEdit(r?{...r,source:'人工确认',confirmed:true}:{scope:scope||LOCAL,kind:kinds[0],name:'',other:query,source:'人工确认',confirmed:true})
  }
  const importSheet=()=>run(async()=>{
    const path=await open({filters:[{name:'Excel',extensions:['xlsx','xls']}]})
    if(typeof path==='string')setImports(await invoke<Link[]>('business_import',{path,scope:scope||LOCAL}))
  })
  const exportSheet=()=>run(async()=>{
    const path=await save({defaultPath:'项目与客商.xlsx',filters:[{name:'Excel',extensions:['xlsx']}]})
    if(!path)return
    if(!path.toLowerCase().endsWith('.xlsx'))throw new Error('请保存为 .xlsx 文件')
    await writeFile(path,new Uint8Array(await invoke<ArrayBuffer>('business_export',{items:matches})))
    tell(matches.length?'已导出当前查询的关系':'已导出空白导入模板')
  })
  if(tab==='图谱')return <div className="flex h-screen flex-col"><button className="p-2 text-sm text-left" onClick={()=>{setTab('全部');void refresh()}}>← 返回项目与客商</button><div className="min-h-0 flex-1"><Graph/></div></div>
  return <main className="biz">
    <header><h1><BookOpen/>项目与客商</h1>
      <button onClick={()=>setTab('图谱')}>原有图谱</button>
      <button onClick={()=>void refresh()} title="重新读取本机财务数据"><RefreshCw/>刷新</button>
      <button disabled={busy} onClick={importSheet}><Upload/>导入</button>
      <button disabled={busy} onClick={exportSheet}><Download/>导出</button>
      <button className="solid" onClick={()=>create()}><Plus/>新增关系</button>
    </header>
    <section className="biz-search"><Search/><input ref={search} autoFocus placeholder="输入付款人、供应商、项目名或简称，双向查询" value={query} onChange={e=>{setQuery(e.target.value);if(tab==='学习记录')setTab('全部')}}/>
      {query&&<button onClick={()=>setQuery('')}>清空</button>}
      <select aria-label="账套筛选" value={scope} onChange={e=>setScope(e.target.value)}><option value="">全部账套</option>{scopes.map(x=><option key={x}>{x}</option>)}</select>
    </section>
    <nav>{['全部','项目与客商','简称','待确认','有多种对应','学习记录'].map(t=><button key={t} aria-pressed={tab===t} onClick={()=>setTab(t)}>{t}</button>)}
      <small>{tab==='学习记录'?'最近 60 次变动':matches.length+' 条关系'}</small></nav>
    {(notice||db.warnings.length>0)&&<div role="status">{[notice,...db.warnings].filter(Boolean).join(' · ')}</div>}
    <div className="biz-scroll">
      {tab==='学习记录'?db.events.length?db.events.map(([id,time,action],i)=><article key={id}><span>{time}　{action}</span>{!i&&<button disabled={busy} onClick={()=>void change([],null,+id)}><RotateCcw/>撤销</button>}</article>):<p>还没有手动调整过关系。</p>:<>
        {!matches.length&&<div className="biz-empty"><h2>{query?'没有找到对应关系':'当前没有关系记录'}</h2><p>可新增一条关系，或导入 Excel。第一行可用「项目名称、项目简称、客商名称」作表头。</p><button onClick={()=>create()}>新增关系</button></div>}
        {matches.slice(0,limit).map(r=><article key={JSON.stringify([r.scope,r.kind,r.name,r.other])}>
          <div className="biz-info"><div className="biz-pair"><button onClick={()=>{setQuery(r.name);setTab('全部')}}>{r.name}</button><ArrowRight/><span>{r.kind}</span><button onClick={()=>{setQuery(r.other);setTab('全部')}}>{r.other}</button></div>
            <small>{r.scope}　{r.source}　{r.confirmed?'已确认':'待确认'}{conflict(r)&&<b> · 多个对应，请核对</b>}</small>
            {!!r.examples?.length&&<details><summary>{r.count} 条来源记录 {r.latest&&' · 最近 '+r.latest} · 展开依据</summary>{r.examples.map((line,i)=><p key={i}>{line}</p>)}{(r.count??0)>12&&<small>仅展示最近 12 条</small>}</details>}
          </div>
          <div className="biz-ops">{!r.confirmed&&<button disabled={busy} onClick={()=>void change([{...r,confirmed:true,source:'人工确认'}])}>确认</button>}
            <button onClick={()=>create(r)}>编辑</button>
            <button disabled={busy} onClick={()=>{if(confirm('从业务索引移除这条关系？原始财务记录会保留。'))void change([],r)}}>{r.confirmed?'移除':'忽略'}</button></div>
        </article>)}
        {matches.length>limit&&<button onClick={()=>more(limit+80)}>继续显示</button>}
      </>}
    </div>
    {(edit||imports.length>0)&&<div className="biz-modal"><section role="dialog">
      {edit?<><h2>{previous?'编辑关系':'新增关系'}</h2>
        <label>账套或适用范围<input list="biz-scopes" value={edit.scope} onChange={e=>setEdit({...edit,scope:e.target.value})}/></label>
        <datalist id="biz-scopes">{scopes.map(x=><option key={x}>{x}</option>)}</datalist>
        <label>关系类型<select value={edit.kind} onChange={e=>setEdit({...edit,kind:e.target.value})}>{kinds.map(x=><option key={x}>{x}</option>)}</select></label>
        <label>{edit.kind==='客商简称'?'客商全称':'项目名称'}<input value={edit.name} onChange={e=>setEdit({...edit,name:e.target.value})}/></label>
        <label>{edit.kind==='打印模板'?'文件名模板':edit.kind.endsWith('简称')?'简称':'客商名称'}<input value={edit.other} onChange={e=>setEdit({...edit,other:e.target.value})}/></label>
        <p>确认后可用于对应账套的打印匹配与对账查询。选择「全局共享」可跨账套使用。</p>
      </>:<><h2>确认导入 {imports.length} 条关系</h2><p>同一账套中相同的关系会合并。导入后可整批撤销。</p>{imports.map((r,i)=><p key={i}>{r.scope} · {r.name} / {r.kind} / {r.other} · {r.confirmed?'确认':'待确认'}</p>)}</>}
      {notice&&<p role="alert">{notice}</p>}
      <footer><button onClick={()=>{setEdit(null);setImports([])}}>取消</button><button className="solid" disabled={busy} onClick={()=>edit?change([edit],previous):change(imports)}>确认保存</button></footer>
    </section></div>}
  </main>
}
