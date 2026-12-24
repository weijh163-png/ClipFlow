import { useMemo, useState } from 'react'
import { createPortal } from 'react-dom'
import { invoke } from '@tauri-apps/api/core'
import { LOCAL, SHARED, norm, scoped, type Library } from '@/lib/business'

type BusinessRow = {party?:string;counterparty?:string;project?:string;summary?:string;voucher?:string;voucher_no?:string;date?:string;row?:number;side?:string}
export function BusinessHints({input,account}:{input:BusinessRow[];account?:string}){
  const [db,setDb]=useState<Library>()
  const [scope,setScope]=useState('')
  const [busy,setBusy]=useState(false)
  const [query,setQuery]=useState('')
  const load=async()=>{
    setBusy(true)
    try{
      const data=await invoke<Library>('business_index')
      setScope(data.rows.find(r=>account&&norm(r.scope)===norm(account))?.scope||(account?SHARED:LOCAL))
      setDb(data)
    }catch(e){window.alert(String(e))}finally{setBusy(false)}
  }
  const names=useMemo(()=>{
    if(!db)return []
    const map=new Map<string,Set<string>>()
    const add=(key:string,value:string)=>{
      const k=norm(key)
      if(k.length<2)return
      const targets=map.get(k)??new Set()
      targets.add(value);map.set(k,targets)
    }
    const links=scoped(db.rows,scope).filter(r=>r.confirmed)
    for(const r of links)if(r.kind!=='客商简称'){
      add(r.other,r.name)
      add(r.name,r.name)
    }
    for(const r of links)if(r.kind==='客商简称'){
      for(const p of map.get(norm(r.name))??[])add(r.other,p)
    }
    return [...map]
  },[db,scope])
  const hits=useMemo(()=>!db?[]:input.flatMap(row=>{
    const party=row.party||row.counterparty||''
    const text=norm([party,row.project,row.summary].filter(Boolean).join(' '))
    const found=new Set<string>()
    for(const [name,projects] of names)if(text.includes(name))for(const p of projects)found.add(p)
    const ref=[row.date,row.voucher||row.voucher_no,row.row?'第'+row.row+'行':'',party,row.summary].filter(Boolean).join(' · ')
    const projects=[...found].join(' / ')
    return found.size&&norm(ref+projects).includes(norm(query))?[{ref,projects,party,multi:found.size>1}]:[]
  }),[input,names,db,query])
  if(!input.length)return null
  return <>
    <button type="button" disabled={busy} style={{fontSize:12,color:'#246153',cursor:'pointer',whiteSpace:'nowrap'}} onClick={load}>{busy?'读取中…':'未匹配项查项目'}</button>
    {db&&createPortal(<div style={{position:'fixed',inset:0,zIndex:10000,display:'grid',placeItems:'center',background:'#14272366'}}>
      <section role="dialog" style={{width:'min(840px,94vw)',maxHeight:'85vh',padding:'0 20px 20px',overflow:'auto',background:'white',color:'#203933',borderRadius:14,fontSize:13}}>
        <div style={{position:'sticky',top:0,padding:'18px 0',background:'white'}}>
          <button style={{float:'right',cursor:'pointer'}} onClick={()=>setDb(undefined)}>关闭</button>
          <strong>未匹配项 · 项目线索</strong>
          <p style={{margin:'6px 0 12px'}}>共 {input.length} 条待核对，当前显示 {hits.length} 条线索。仅用已确认关系，不更改核销结果。</p>
          <select aria-label="核对账套" style={{maxWidth:'42%',padding:6,border:'1px solid #ccd9d1'}} value={scope} onChange={e=>setScope(e.target.value)}>{[...new Set([SHARED,LOCAL,...db.rows.map(r=>r.scope)])].map(s=><option key={s}>{s}</option>)}</select>
          <input style={{padding:6,marginLeft:10,border:'1px solid #ccd9d1'}} placeholder="搜索单号、客商或项目" value={query} onChange={e=>setQuery(e.target.value)}/>
          {db.warnings.map(w=><p key={w}>{w}</p>)}
        </div>
        {!hits.length&&<p>当前范围没有找到已确认关系。可切换知识范围或到语义知识库补充。</p>}
        {hits.map((h,i)=><div key={i} style={{borderTop:'1px solid #e0e7e4',padding:'12px 0',userSelect:'text'}}>
          <button style={{fontWeight:600,cursor:'pointer',color:h.multi?'#ac5c23':'#176456'}} onClick={()=>void invoke('lookup_business',{query:h.party||h.projects})}>{h.multi?'多项待核对 · ':''}{h.projects} ↗</button><p>{h.ref}</p>
        </div>)}
      </section>
    </div>,document.body)}
  </>
}
