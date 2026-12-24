import { useEffect, useLayoutEffect, useReducer, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { invoke } from '@tauri-apps/api/core'
import { getCurrentWindow, LogicalSize } from '@tauri-apps/api/window'
import { listen } from '@tauri-apps/api/event'
import { save } from '@tauri-apps/plugin-dialog'
import { writeFile } from '@tauri-apps/plugin-fs'
import { ArrowDownToLine, Camera, Check, ChevronLeft, ChevronRight, ChevronUp, Copy, EyeOff, GripHorizontal,
  Link2, Minus, Paperclip, Pencil, Pin, PinOff, Plus, Search, Settings2, StickyNote, RotateCcw, X, Blend, ScanText } from 'lucide-react'
import { newNoteDraft, updateNote, openNoteWindow } from './lib/notes'
import { InkLayer, InkTools, drawInk, useInk } from './components/shot-ink'
import { lineMotion } from './shot-line-motion'
import './shot-line.css'

type Card = {id:string; title:string; preview:string; text:string; time:string; width:number; height:number;pinned?:boolean;recognized?:string|null}
type Board = {cards:Card[];text:boolean;images:boolean;total:number;page:number;matches:number;unseen:string[];editing:boolean}
const params = new URLSearchParams(location.search)
const win = getCurrentWindow()
const cmd = <T=void,>(action:string,id?:string,options?:{text?:string;enabled?:boolean}) =>
  invoke<T>('shot_line',{action,id,...options})
const reduce = () => matchMedia('(prefers-reduced-motion: reduce)').matches
const accent = ['#ef815f','#54a995','#e3b348','#789ccd','#c68cae']
const isUrl = (s:string)=>/^https?:\/\/[^\s]+$/i.test(s)
function useToast(){
  const [message,set]=useState('')
  const timer=useRef(0)
  useEffect(()=>()=>clearTimeout(timer.current),[])
  const tell=(s:unknown)=>{clearTimeout(timer.current);set(String(s));timer.current=window.setTimeout(()=>set(''),2400)}
  return {message,tell}
}

function Hanger({c,x,y,index,act,remove,enter,leave,zoom,motion}:{
  zoom:boolean; motion:ReturnType<typeof lineMotion>;enter:()=>void;leave:()=>void
  c:Card;x:number;y:number;index:number;act:(action:string,c:Card)=>void;remove:()=>void
}){
  const pivot=useRef<HTMLDivElement>(null)
  const tilt=[-4.2,3.4,-2.6,4.4][index]
  const height=c.width?Math.round(Math.max(68,Math.min(94,24+96*c.height/c.width))):82
  function hover(e:React.PointerEvent,inside:boolean){
    if(pivot.current)motion.hover(pivot.current,inside,e.clientX<x+52?1:-1)
    if(inside)enter()
    else leave()
  }
  const [fall,setFall]=useState(false)
  const gesture=useRef<{x:number;y:number;timer:number;used:boolean}|null>(null)
  const single=useRef(0)
  const suppressClick=useRef(false)
  useEffect(()=>()=>{clearTimeout(single.current);clearTimeout(gesture.current?.timer)},[])
  function down(e:React.PointerEvent<HTMLButtonElement>){
    if(e.button!==0)return
    suppressClick.current=false
    clearTimeout(single.current)
    e.currentTarget.setPointerCapture(e.pointerId)
    if(pivot.current)motion.pull(pivot.current,0,2,true)
    gesture.current={x:e.clientX,y:e.clientY,used:false,timer:window.setTimeout(()=>{
      if(gesture.current){gesture.current.used=true;suppressClick.current=true;act('edit',c)}
    },520)}
  }
  function move(e:React.PointerEvent<HTMLButtonElement>){
    const g=gesture.current
    if(!g || g.used)return
    const dx=e.clientX-g.x,dy=e.clientY-g.y
    if(pivot.current)motion.pull(pivot.current,dx,dy,true)
    if(Math.hypot(dx,dy)>6){
      clearTimeout(g.timer);g.used=true;suppressClick.current=true
      e.currentTarget.releasePointerCapture(e.pointerId)
      up()
      act('drag',c)
    }
  }
  function up(){
    const g=gesture.current
    if(!g)return
    clearTimeout(g.timer)
    gesture.current=null
    if(pivot.current)motion.pull(pivot.current,0,0,false)
  }
  return <div className={'hanger'+(fall?' fall':'')+(zoom?' zoom':'')}
    data-tilt={tilt} style={{left:x,top:y,height,'--clip':accent[index%accent.length]} as React.CSSProperties}
    onPointerEnter={e=>hover(e,true)} onPointerLeave={e=>hover(e,false)}>
    <div className="pivot" ref={pivot}>
      <button className={'sheet '+(c.preview?'photo':isUrl(c.text)?'link':'paper')} title="单击复制 · 双击贴图 · 长按编辑 · 拖出为文件"
        aria-label={c.title+'，单击复制，双击贴图'} onPointerDown={down} onPointerMove={move} onPointerUp={up}
        onLostPointerCapture={up} onPointerCancel={up}
        onClick={e=>{
          if(e.detail===0){act('copy',c);return}
          if(suppressClick.current)return
          if(e.detail===1)single.current=window.setTimeout(()=>act('copy',c),230)
          if(e.detail===2){clearTimeout(single.current);act('pin',c)}
        }}
        onContextMenu={e=>{e.preventDefault();act('edit',c)}}>
        {c.preview?<img src={c.preview} alt="" draggable={false}/>:<>
          {isUrl(c.text)?<Link2 size={19}/>:<StickyNote size={16}/>}<span>{c.text}</span></>}
        <footer><b>{c.title||'截图'}</b><time>{c.time}</time></footer>
      </button>
      <div className="card-actions">
        <button title={c.pinned?'收回贴图':'贴到桌面'} onClick={()=>act(c.pinned?'unpin':'pin',c)}>{c.pinned?<PinOff/>:<Pin/>}</button>
        <button title="标注与备注" onClick={()=>act('edit',c)}><Pencil/></button>
        <button title="从晾衣架移除并关闭贴图" onClick={()=>{setFall(true);setTimeout(remove,reduce()?0:120)}}><X/></button>
      </div>
    </div>
      <button className="peg" data-hit="3" aria-pressed={!!c.pinned} title={c.pinned?'收回贴图':'贴到桌面'}
        onClick={()=>act(c.pinned?'unpin':'pin',c)}/>
  </div>
}

type Intent='closed'|'hover'|'opened'|'fixed'
type Scene={maximized:boolean;blocked:boolean;width:number;height:number;x:number;y:number;scale:number}
const options={mini:true,hover:true,leave:true,zoom:true,max:true,avoid:true,count:4,width:54,height:16}
function preferences(){
  try{
    const data=JSON.parse(localStorage.getItem('shot-line-options')||'{}')
    return {...options,...data,count:[1,2,3,4].includes(data.count)?data.count:4,
      width:[44,54,72,108,144].includes(data.width)?data.width:options.width,
      height:[14,16,18,24,28].includes(data.height)?data.height:options.height} as typeof options
  }catch{return options}
}

// Serialize entry and exit so a late focus grant cannot undo a blur.
function useInput(id?:string){
  const [typing,setTyping]=useState(false)
  const has=useRef(false)
  const pending=useRef(Promise.resolve())
  function toggle(enabled:boolean){
    if(enabled===has.current)return
    has.current=enabled
    setTyping(enabled)
    pending.current=pending.current.then(async()=>{
      if(enabled&&!has.current)return
      try{await cmd('input',id,{enabled})}
      catch{if(enabled){has.current=false;setTyping(false)}}
    })
  }
  useEffect(()=>{
    const blur=()=>toggle(false)
    window.addEventListener('blur',blur)
    return ()=>window.removeEventListener('blur',blur)
  },[])
  const begin=(e:React.SyntheticEvent)=>{
    if((e.target as HTMLElement).matches('input:not([type=checkbox]),textarea'))toggle(true)
  }
  const end=(e:React.FocusEvent)=>{
    if(!(e.relatedTarget as HTMLElement|null)?.matches?.('input:not([type=checkbox]),textarea'))toggle(false)
  }
  const stayPassive=(e:React.MouseEvent)=>{
    if(e.button!==0||!(e.target as Element).closest('button'))return
    // WebView2 should not move keyboard focus to a toolbar button.
    e.preventDefault()
    if(document.activeElement instanceof HTMLElement)document.activeElement.blur()
    toggle(false)
  }
  return {typing,release:()=>toggle(false),handlers:{onMouseDownCapture:stayPassive,onPointerDownCapture:begin,onFocusCapture:begin,onBlurCapture:end}}
}

function Line(){
  const [state,setState]=useState<Board>({cards:[],total:0,matches:0,page:0,unseen:[],text:false,images:false,editing:false})
  const [prefs,configure]=useState(preferences)
  const [intent,setIntent]=useState<Intent>(prefs.mini?'closed':'opened')
  const [scene,setScene]=useState<Scene>({width:screen.availWidth,height:screen.availHeight,maximized:false,blocked:false,x:0,y:0,scale:devicePixelRatio})
  const [settings,setSettings]=useState(false)
  const [auto,setAuto]=useState(()=>localStorage.getItem('shot-auto')!=='off')
  const [query,setQuery]=useState('')
  const [page,setPage]=useState(0)
  const [revision,reload]=useReducer(n=>n+1,0)
  const [preview,previewOne]=useState('')
  const [over,setOver]=useState(false)
  const [drag,setDrag]=useState(false)
  const [indexing,setIndexing]=useState(false)
  const [ocrIssue,setOcrIssue]=useState('')
  const {message,tell}=useToast()
  const input=useInput()
  const root=useRef<HTMLElement>(null)
  const search=useRef<HTMLInputElement>(null)
  const previewTimer=useRef(0)
  const ignoreEnter=useRef(false)
  const [motion]=useState(()=>lineMotion(text=>cmd('layout',undefined,{text}),tell))
  const previousMax=useRef(false)
  const active=intent!=='closed'
  const fixed=intent==='fixed'
  const hold=fixed||settings||input.typing||drag||state.editing||!!query
  const count=Math.min(prefs.count,Math.max(1,Math.floor((scene.width-12)/114)))
  const firstPage=useRef<Card[]>([])
  const cards=(active&&!page&&!query&&!state.cards.length?firstPage.current:state.cards).slice(0,count)
  const pages=Math.max(1,Math.ceil(state.matches/count))
  const current=Math.min(state.page,pages-1)
  const width=active?Math.min(scene.width,Math.max(pages>1?402:336,cards.length*114+8)):prefs.width

  function clearPreview(){clearTimeout(previewTimer.current);previewOne('')}
  function close(){
    ignoreEnter.current=over
    setOver(false)
    clearPreview();setSettings(false);setQuery('');setPage(0)
    search.current?.blur();input.release()
    setIntent('closed')
  }
  function changePage(n:number){clearPreview();setPage(n)}
  function update(patch:Partial<typeof options>){
    const next={...prefs,...patch}
    configure(next)
    try{localStorage.setItem('shot-line-options',JSON.stringify(next))}catch{/* session only */}
    if(!next.zoom)clearPreview()
  }
  useEffect(()=>{
    const changes=listen<boolean>('shot-change',e=>{
      firstPage.current=[]
      if(e.payload){setIntent('opened');setPage(0);setQuery('')}
      reload()
    })
    const screens=listen<Scene>('shot-scene',e=>{
      const next=e.payload
      setScene(old=>JSON.stringify(old)===JSON.stringify(next)?old:next)
      if(next.blocked){ignoreEnter.current=false;setOver(false);clearPreview();input.release()}
    })
    void Promise.all([changes,screens]).then(()=>{reload();void cmd('scene')})
    return ()=>{void changes.then(f=>f());void screens.then(f=>f());clearTimeout(previewTimer.current)}
  },[])
  useEffect(()=>{
    const keys=(e:KeyboardEvent)=>{
      if(e.isComposing)return
      if(e.key==='Escape'){if(search.current?.value)setQuery('');else close()}
      if(e.ctrlKey && e.key.toLowerCase()==='f'){e.preventDefault();search.current?.focus()}
    }
    window.addEventListener('keydown',keys)
    return ()=>window.removeEventListener('keydown',keys)
  },[])
  useEffect(()=>{
    if(scene.blocked)return
    const newlyMaximized=scene.maximized && !previousMax.current
    previousMax.current=scene.maximized
    // Maximizing can tuck away an open line once. It never disables the next hover.
    if(prefs.max && newlyMaximized && active && !hold){close();return}
    if(!active && over && prefs.hover && !ignoreEnter.current){
      const t=setTimeout(()=>setIntent('hover'),190)
      return ()=>clearTimeout(t)
    }
    if(active && !hold && !over && prefs.leave){
      const t=setTimeout(close,600)
      return ()=>clearTimeout(t)
    }
  },[over,hold,intent,scene.maximized,scene.blocked,prefs])
  useEffect(()=>{
    if(scene.blocked)return
    let live=true
    const text=JSON.stringify({query,page,count:active?count:0})
    void cmd<Board>('page',undefined,{text}).then(data=>{
      if(!live)return
      if(active && data.page!==page)setPage(data.page)
      if(active && !query && data.page===0)firstPage.current=data.cards
      if(!active && data.total===0)firstPage.current=[]
      setState(data)
    }).catch(e=>{if(live)tell(e)})
    return ()=>{live=false}
  },[active,count,page,query,revision,scene.blocked])
  // Query the cached recognition first. New OCR is serial and cancellable
  // between cards, independent of drawing or page navigation.
  const waiting=state.unseen.join(',')
  useEffect(()=>{
    if(!query.trim()||!active||scene.blocked||!waiting){
      setIndexing(false);if(!query.trim())setOcrIssue('');return
    }
    let live=true
    const timer=setTimeout(async()=>{
      setIndexing(true)
      let changed=false
      for(const id of waiting.split(',')){
        if(!live)return
        try{await cmd('ocr',id);changed=true}
        catch{if(live)setOcrIssue('部分图片无法识别，可按标题或时间查找');break}
      }
      if(live){setIndexing(false);if(changed)reload()}
    },340)
    return ()=>{live=false;clearTimeout(timer)}
  },[!!query.trim(),waiting,active,scene.blocked])

  useLayoutEffect(()=>{
    if(!root.current)return
    motion.layout(root.current,{width,rope:active&&!settings&&!!cards.length,avoid:prefs.avoid,
      x:scene.x,y:scene.y,scale:scene.scale,monitorWidth:scene.width,monitorHeight:scene.height})
  })
  useEffect(()=>()=>motion.dispose(),[motion])
  async function act(action:string,c:Card){
    if(action==='drag')setDrag(true)
    try{
      if(action==='unpin')clearPreview()
      await cmd(action,c.id)
      if(action==='copy')tell('已复制')
    }catch(e){tell(e)}finally{if(action==='drag'){setDrag(false);setOver(false)}}
  }
  const status=message||(indexing?'识别中…':ocrIssue)||(!cards.length&&query?'没有匹配项':'')
  const nextPage=()=>changePage((current+1)%pages)
  const toggles=[
    ['mini','启动时收起'],['hover','悬停展开'],['leave','离开收起'],['zoom','悬停放大'],
    ['max','切到最大化时收起'],['avoid','全屏隐藏']
  ] as const
  return <main ref={root} className={'line '+(active?'expanded':'closed')} style={{width}} {...input.handlers}
    onPointerEnter={()=>setOver(true)} onPointerLeave={()=>{ignoreEnter.current=false;setOver(false);clearPreview()}}
    onWheel={e=>{if(active&&!settings&&pages>1&&Math.abs(e.deltaY)>5)changePage(Math.max(0,Math.min(pages-1,current+Math.sign(e.deltaY))))}}>
    {!active?<button data-hit={prefs.height/2} className="handle"
      style={{width,height:prefs.height,borderRadius:prefs.height/2}}
      onPointerEnter={()=>{ignoreEnter.current=false;setOver(true)}}
      onPointerMove={()=>{if(!over&&!ignoreEnter.current)setOver(true)}}
      onClick={()=>setIntent('opened')} aria-label={'展开晾衣架，'+state.total+' 张'}>
      <GripHorizontal aria-hidden="true"/>
    </button>:<div className="rig">
      <div className="linebar" data-hit="15">
        <label title={status||'搜索截图、文字、标题或时间'}><Search/><input ref={search} placeholder={status||'搜标题、文字、时间'} value={query} onChange={e=>{setQuery(e.target.value);changePage(0)}}/>
          {!!query && <small aria-live="polite">{indexing?'…':state.matches}</small>}
          {query&&<button title="清空搜索" onClick={()=>{setQuery('');search.current?.focus()}}><X/></button>}
        </label>
        {pages>1&&<>
          <button title="上一组" onClick={()=>changePage((current+pages-1)%pages)}><ChevronLeft/></button>
          <button className="more" title={'下一组 · '+(current+1)+' / '+pages} onClick={nextPage}>
            {current===0?'+'+(state.matches-cards.length):(current+1)+'/'+pages}<ChevronRight/></button>
        </>}
        <button title="新截图" onClick={()=>void invoke('trigger_screenshot').catch(tell)}><Camera/></button>
        <button title="暂时保持展开" aria-pressed={fixed} onClick={()=>setIntent(fixed?'opened':'fixed')}>{fixed?<PinOff/>:<Pin/>}</button>
        <button title="挂图设置" aria-pressed={settings} onClick={()=>{clearPreview();setSettings(!settings)}}><Settings2/></button>
        <button title="隐藏拉手，从百宝箱重新打开" onClick={()=>{close();void cmd('hide').catch(tell)}}><EyeOff/></button>
        <button title="收起 (Esc)" onClick={close}><ChevronUp/></button>
      </div>
      {!settings&&cards.map((c,i)=>{
        const x=width/2+(i-(cards.length-1)/2)*114
        const p=(x-9)/(width-18)
        const enlarged=preview===c.id && prefs.zoom
        return <Hanger key={c.id} c={c} x={Math.round(x-52)} y={Math.round(46+68*p*(1-p))} index={i} act={act}
          zoom={enlarged} motion={motion}
          enter={()=>{clearTimeout(previewTimer.current);if(prefs.zoom)previewTimer.current=window.setTimeout(()=>previewOne(c.id),65)}}
          leave={clearPreview} remove={()=>void act('remove',c)}/>
      })}
      {settings&&<aside data-hit="12" style={{maxHeight:Math.max(90,Math.min(490,scene.height-40))}}>
        <div className="line-settings">
          {toggles.map(([k,label])=><label key={k}><input type="checkbox" checked={prefs[k]} onChange={e=>update({[k]:e.target.checked})}/>{label}</label>)}
        </div>
        <div className="capacity">胶囊宽度
          {[44,54,72].map(n=><button key={n} aria-pressed={n===prefs.width} onClick={()=>update({width:n})}>{n}</button>)}
        </div>
        <div className="capacity">胶囊高度
          {[14,16,18].map(n=><button key={n} aria-pressed={n===prefs.height} onClick={()=>update({height:n})}>{n}</button>)}
        </div>
        <div className="capacity">每组最多
          {[1,2,3,4].map(n=><button key={n} aria-pressed={n===prefs.count} onClick={()=>{update({count:n});changePage(0)}}>{n}</button>)}
        </div>
        <b>自动挂到绳上</b>
        <label><input type="checkbox" checked={auto} onChange={e=>{setAuto(e.target.checked);localStorage.setItem('shot-auto',e.target.checked?'on':'off')}}/>用本软件复制的截图</label>
        {(['text','images'] as const).map(k=><label key={k}><input type="checkbox" checked={state[k]}
          onChange={e=>void cmd(k,undefined,{enabled:e.target.checked}).then(()=>reload()).catch(tell)}/>{k==='text'?'复制的文字和链接':'剪贴板图片'}（本次运行）</label>)}
        <small>仅本次运行保留。最多 100 张，图片共 96 MB，满时移除最早未贴出的卡片。剪贴板内容可能涉及隐私。</small>
        <button onClick={()=>setSettings(false)}>完成</button>
      </aside>}
    </div>}
  </main>
}

function PinView({id}:{id:string}){
  const input=useInput(id)
  const [data,setData]=useState<{card:Card;png:string;canRestore:boolean}>()
  const [edit,setEdit]=useState(params.get('edit')==='true')
  const [title,setTitle]=useState('')
  const [top,setTop]=useState(true)
  const [dim,setDim]=useState(false)
  const [zoom,setZoom]=useState(1)
  const [note,setNote]=useState('')
  const [saving,setSaving]=useState(false)
  const photo=useRef<HTMLImageElement>(null)

  const {tell,message}=useToast()
  const c=data?.card
  const ink=useInk((c?.width||1)/devicePixelRatio,(c?.height||1)/devicePixelRatio,"pen")
  useEffect(()=>{
    void cmd<{card:Card;png:string;canRestore:boolean}>('get',id).then(d=>{
      setData(d);setTitle(d.card.title);setNote(d.card.text)
      if(d.card.width)setZoom(Math.min(1,innerWidth*devicePixelRatio/d.card.width,(innerHeight-48)*devicePixelRatio/d.card.height))
    }).catch(tell)
    const off=listen('shot-edit',()=>setEdit(true))
    return ()=>{void off.then(f=>f())}
  },[id])
  useEffect(()=>{
    void cmd('editing',id,{enabled:edit}).catch(tell)
    if(!edit)input.release()
  },[edit,id])
  const run=async (task:()=>Promise<unknown>)=>{try{await task()}catch(e){tell(e)}}
  const close=()=>{input.release();void win.close()}
  const render=()=>{
    if(!c || !data?.png || !photo.current)throw Error('图片尚未就绪')
    if(!ink.marks.length)return data.png
    const canvas=document.createElement('canvas')
    canvas.width=c.width;canvas.height=c.height
    const ctx=canvas.getContext('2d')!
    ctx.drawImage(photo.current,0,0)
    drawInk(ctx,ink)
    return canvas.toDataURL().split(',')[1]
  }
  async function finish(action:'replace'|'restore'|'duplicate'){
    if(!data||saving)return
    setSaving(true)
    try {
      if(action==='restore'){
        await cmd('restore',id)
        const restored=await cmd<typeof data>('get',id)
        setData(restored)
        tell('已还原挂图')
      }else{
        await cmd('caption',id,{text:title})
        if(ink.marks.length){
          const png=render()
          if(action==='duplicate'){
            await invoke('shot_hang',{pngBase64:png,detached:false})
            tell('已另挂标注副本')
          }else{
            await cmd('replace',id,{text:png})
            setData({...data,png,canRestore:true})
            tell('已更新晾衣架上的挂图')
          }
        }
      }
      ink.clear();setEdit(false)
    }catch(e){tell(e)}finally{setSaving(false)}
  }
  const copy=()=>run(async()=>{
    if(ink.marks.length) {
      await cmd('ink-copy',id,{text:render()})
    }else await cmd('copy',id)
    tell('已复制')
  })
  function scale(by:number){
    if(!c || !c.width)return
    const next=Math.max(.2,Math.min(4,zoom*by))
    const factor=Math.min(next/devicePixelRatio,screen.availWidth*.94/c.width,(screen.availHeight*.88-48)/c.height)
    void run(()=>win.setSize(new LogicalSize(Math.max(340,c.width*factor),Math.max(160,c.height*factor+48))))
    setZoom(next)
  }
  return <div className="pin-view" {...input.handlers} tabIndex={-1} onKeyDown={e=>{if(saving)return;if(e.key==='Escape'){if(edit)setEdit(false);else close()}else if(edit&&e.ctrlKey&&e.code==='KeyZ'&&!(e.target as HTMLElement).matches('input,textarea')){e.preventDefault();ink.undo()}}}>
    <header onMouseDown={e=>{if(e.button===0&&!(e.target as Element).closest('button'))void win.startDragging()}}>
      <GripHorizontal/><b>{title}</b>
      <button title="置顶" aria-pressed={top} onClick={()=>void run(async()=>{await win.setAlwaysOnTop(!top);setTop(!top)})}>{top?<Pin/>:<PinOff/>}</button>
      <button title="半透明" aria-pressed={dim} onClick={()=>void run(async()=>{await cmd('opacity',id,{enabled:!dim});setDim(!dim)})}><Blend/></button>
      {c?.width ? <><button title="缩小" onClick={()=>scale(.83)}><Minus/></button><button title="放大" onClick={()=>scale(1.2)}><Plus/></button></>:null}
      <button title="编辑与便签" aria-pressed={edit} onClick={()=>setEdit(!edit)}><Pencil/></button>
      <button title="复制" onClick={copy}><Copy/></button>
      <button title="另存为" onClick={()=>void run(async()=>{
        const image=!!data?.png
        const path=await save({defaultPath:(image?'截图':'便签')+'-'+Date.now()+(image?'.png':'.txt')})
        if(path)await writeFile(path,image?Uint8Array.from(atob(render()),ch=>ch.charCodeAt(0)):new TextEncoder().encode(c?.text))
      })}><ArrowDownToLine/></button>
      <button title="收回晾衣架" onClick={close}><X/></button>
    </header>
    {edit&&<section className="editbar">
      <input aria-label="卡片标题" placeholder="卡片标题" maxLength={80} value={title} onChange={e=>setTitle(e.target.value)}/>
      {data?.canRestore&&<button disabled={saving} title="还原到初次挂图" onClick={()=>{if(confirm('还原初次挂图并丢弃后续标注？'))void finish('restore')}}><RotateCcw/></button>}
      <button disabled={saving} title="保存到当前挂图" onClick={()=>void finish('replace')}><Check/>完成</button>
    </section>}
    {edit&&data?.png&&<div className="editbar ink-tools">
      <InkTools ink={ink}/>
      <button disabled={!ink.marks.length||saving} title="保留原卡，另挂一张" onClick={()=>void finish('duplicate')}><Paperclip/>另挂副本</button>
    </div>}
    <div className="surface" onWheel={e=>{if(!edit && c?.width)scale(e.deltaY<0?1.1:1/1.1)}}>
      {data?.png&&c?<div className="picture" style={{aspectRatio:c.width/c.height,width:`min(100%, ${100*c.width/c.height}cqh)`}}>
        <img ref={photo} draggable={false} src={'data:image/png;base64,'+data.png} alt={title}
          onMouseDown={e=>{if(!edit && e.button===0)void win.startDragging()}}/>
        <InkLayer ink={ink} editable={edit&&!saving}/>
      </div>:<pre>{c?.text}</pre>}
    </div>
    {edit&&<section className="editbar">
      <textarea rows={2} placeholder="写备注，或识别图片文字" value={note} onChange={e=>setNote(e.target.value)}/>
      {data?.png&&<button title="本机识别图片文字，追加到备注" onClick={()=>void run(async()=>{
        const words=await cmd<string>('ocr',id)
        if(words.trim())setNote(old=>[old,words].filter(Boolean).join('\n'))
        else tell('没有识别到文字')
      })}><ScanText/></button>}
      <button disabled={!note.trim()} onClick={()=>void run(async()=>{
        const n=await updateNote({...newNoteDraft(),title,content:note})
        await openNoteWindow(n.id)
        tell('已创建文字便签')
      })}><StickyNote/>转便签</button>
    </section>}
    {message&&<div className="toast">{message}</div>}
  </div>
}

const id=params.get('id')
createRoot(document.getElementById('root')!).render(id?<PinView id={id}/>:<Line/>)
