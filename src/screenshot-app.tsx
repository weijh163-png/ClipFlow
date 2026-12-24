import { invoke } from '@tauri-apps/api/core'
import { save } from '@tauri-apps/plugin-dialog'
import { writeFile } from '@tauri-apps/plugin-fs'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { Pin, Paperclip, Copy, Download, X } from 'lucide-react'
import { drawInk, InkLayer, InkTools, useInk } from './components/shot-ink'
import './screenshot.css'

type Point={x:number;y:number}
const point=(e:React.PointerEvent)=>({x:Math.min(innerWidth,Math.max(0,e.clientX)),y:Math.min(innerHeight,Math.max(0,e.clientY))})
const box=(a:Point,b:Point)=>({x:Math.min(a.x,b.x),y:Math.min(a.y,b.y),w:Math.abs(a.x-b.x),h:Math.abs(a.y-b.y)})
type Action='copy'|'save'|'hang'|'pin'

export default function ScreenshotApp({id,width,height}:{id:number;width:number;height:number}){
  const image=useRef<HTMLCanvasElement>(null)
  const start=useRef<Point|null>(null)
  const boxEl=useRef<HTMLDivElement>(null)
  const shadeEl=useRef<HTMLDivElement>(null)
  const latest=useRef<Point|null>(null)
  const frame=useRef(0)
  const adjustment=useRef<{edge:string;origin:Point;initial:ReturnType<typeof box>;next:ReturnType<typeof box>}|null>(null)
  function paintBox(a:Point,b:Point){
    const el=boxEl.current;if(!el)return
    const r=box(a,b)
    el.style.display='block';el.style.left=r.x+'px';el.style.top=r.y+'px'
    el.style.width=r.w+'px';el.style.height=r.h+'px'
  }
  const [selection,select]=useState<ReturnType<typeof box>|null>(null)
  const [ready,setReady]=useState(false)
  const [error,fail]=useState('')
  const [busy,setBusy]=useState(false)
  const ink=useInk(selection?.w||1,selection?.h||1)
  const valid=selection&&selection.w>=5&&selection.h>=5
  const cancel=()=>{if(!busy)void invoke('screenshot_cancel')}
  useEffect(()=>()=>cancelAnimationFrame(frame.current),[])

  useLayoutEffect(()=>{
    let active=true
    const canvas=image.current!
    // Selection can begin over the live desktop while the frozen frame is transferred.
    void invoke('screenshot_show',{id}).catch(e=>fail(String(e)))
    void invoke<ArrayBuffer>('screenshot_get_capture',{id}).then(buffer=>{
      if(!active)return
      const pixels=new Uint8ClampedArray(buffer)
      if(pixels.length!==width*height*4)throw Error('屏幕图像尺寸无效')
      canvas.getContext('2d',{alpha:false})!.putImageData(new ImageData(pixels,width,height),0,0)
      setReady(true)
    }).catch(e=>{if(active)fail(String(e))})
    return ()=>{active=false;canvas.width=canvas.height=0}
  },[id,width,height])

  async function finish(action:Action){
    if(!valid||busy||!ready||ink.input||!image.current)return
    setBusy(true);fail('')
    try{
      const {x,y,w,h}=selection
      const x0=Math.round(x*width/innerWidth),y0=Math.round(y*height/innerHeight)
      const out=document.createElement('canvas')
      out.width=Math.round((x+w)*width/innerWidth)-x0
      out.height=Math.round((y+h)*height/innerHeight)-y0
      const ctx=out.getContext('2d')!
      ctx.drawImage(image.current,x0,y0,out.width,out.height,0,0,out.width,out.height)
      drawInk(ctx,ink)
      if(action==='save'){
        const path=await save({defaultPath:'截图-'+Date.now()+'.png',filters:[{name:'PNG 图片',extensions:['png']}]})
        if(!path){setBusy(false);return}
        const blob=await new Promise<Blob>((resolve,reject)=>out.toBlob(b=>b?resolve(b):reject(Error('无法生成截图')),'image/png'))
        await writeFile(path,new Uint8Array(await blob.arrayBuffer()))
        await invoke('screenshot_cancel')
      }else{
        const pngBase64=out.toDataURL('image/png').split(',')[1]
        if(action==='copy')await invoke('screenshot_copy',{pngBase64,hang:localStorage.getItem('shot-auto')!=='off'})
        else await invoke('shot_hang',{pngBase64,detached:action==='pin'})
      }
    }catch(e){fail(String(e));setBusy(false)}
  }

  useEffect(()=>{
    const key=(e:KeyboardEvent)=>{
      if(ink.input||busy||e.isComposing)return
      if(e.key==='Escape'){e.preventDefault();cancel();return}
      if(!valid||e.repeat||start.current||ink.drawing.current||e.altKey||e.metaKey)return
      if(e.ctrlKey&&e.code==='KeyZ'){e.preventDefault();ink.undo();return}
      const action=e.ctrlKey?(e.code==='KeyC'?'copy':e.code==='KeyS'?'save':null):
        e.code==='KeyP'?'pin':e.code==='KeyH'?'hang':e.key==='Enter'?'copy':null
      if(action){e.preventDefault();void finish(action)}
    }
    window.addEventListener('keydown',key)
    return ()=>window.removeEventListener('keydown',key)
  })
  const bottom=selection?selection.y+selection.h:0
  const top=bottom+64<innerHeight?bottom+10:selection&&selection.y>=64?selection.y-60:innerHeight-58
  return <div className="shot" onContextMenu={e=>{e.preventDefault();cancel()}}
    onPointerDown={e=>{
      if(e.button!==0||busy||ink.input)return
      e.currentTarget.setPointerCapture(e.pointerId)
      start.current=point(e);latest.current=start.current
      if(frame.current){cancelAnimationFrame(frame.current);frame.current=0}
      if(boxEl.current)boxEl.current.style.display='none'
      if(shadeEl.current)shadeEl.current.style.display='none'
      ink.clear();select(null)
    }}
    onPointerMove={e=>{
      if(adjustment.current){
        const a=adjustment.current,p=point(e),dx=p.x-a.origin.x,dy=p.y-a.origin.y
        let left=a.initial.x,right=a.initial.x+a.initial.w,top=a.initial.y,bottom=a.initial.y+a.initial.h
        if(a.edge.includes('w'))left=Math.max(0,Math.min(right-5,left+dx))
        if(a.edge.includes('e'))right=Math.min(innerWidth,Math.max(left+5,right+dx))
        if(a.edge.includes('n'))top=Math.max(0,Math.min(bottom-5,top+dy))
        if(a.edge.includes('s'))bottom=Math.min(innerHeight,Math.max(top+5,bottom+dy))
        a.next={x:left,y:top,w:right-left,h:bottom-top}
        if(!frame.current)frame.current=requestAnimationFrame(()=>{frame.current=0;if(adjustment.current){const r=adjustment.current.next;paintBox({x:r.x,y:r.y},{x:r.x+r.w,y:r.y+r.h})}})
        return
      }
      if(!start.current)return
      latest.current=point(e)
      if(!frame.current)frame.current=requestAnimationFrame(()=>{
        frame.current=0
        if(start.current&&latest.current)paintBox(start.current,latest.current)
      })
    }}
    onPointerUp={e=>{
      if(adjustment.current){
        const a=adjustment.current,p=point(e),dx=p.x-a.origin.x,dy=p.y-a.origin.y
        let left=a.initial.x,right=a.initial.x+a.initial.w,top=a.initial.y,bottom=a.initial.y+a.initial.h
        if(a.edge.includes('w'))left=Math.max(0,Math.min(right-5,left+dx))
        if(a.edge.includes('e'))right=Math.min(innerWidth,Math.max(left+5,right+dx))
        if(a.edge.includes('n'))top=Math.max(0,Math.min(bottom-5,top+dy))
        if(a.edge.includes('s'))bottom=Math.min(innerHeight,Math.max(top+5,bottom+dy))
        const r={x:left,y:top,w:right-left,h:bottom-top};adjustment.current=null
        if(frame.current){cancelAnimationFrame(frame.current);frame.current=0}
        paintBox({x:r.x,y:r.y},{x:r.x+r.w,y:r.y+r.h});select(r);return
      }
      if(!start.current)return
      const b=box(start.current,point(e))
      if(frame.current){cancelAnimationFrame(frame.current);frame.current=0}
      paintBox(start.current,point(e))
      select(b.w>=5&&b.h>=5?b:null)
      if(b.w<5||b.h<5){if(boxEl.current)boxEl.current.style.display='none';if(shadeEl.current)shadeEl.current.style.display='block'}
      start.current=null;latest.current=null
    }}
    onPointerCancel={e=>{if(e.target===e.currentTarget){start.current=null;latest.current=null;if(frame.current){cancelAnimationFrame(frame.current);frame.current=0}if(boxEl.current)boxEl.current.style.display='none';if(shadeEl.current)shadeEl.current.style.display='block'}}}
    onLostPointerCapture={e=>{if(e.target===e.currentTarget){start.current=null;latest.current=null;if(frame.current){cancelAnimationFrame(frame.current);frame.current=0}if(!selection){if(boxEl.current)boxEl.current.style.display='none';if(shadeEl.current)shadeEl.current.style.display='block'}}}}>
    <canvas className="shot-image" ref={image} width={width} height={height} style={{visibility:ready?'visible':'hidden'}}/>
    {!selection&&<div ref={shadeEl} className="shade"/>}
    <div ref={boxEl} className="cutout" style={selection?{left:selection.x,top:selection.y,width:selection.w,height:selection.h}:{display:'none'}}>
      {selection&&<><InkLayer ink={ink}/>{(['nw','n','ne','e','se','s','sw','w'] as const).map(edge=><button key={edge} type="button" className={'resize-handle '+edge} aria-label={'调整选区'+edge} title="拖动调整截图范围" onPointerDown={e=>{e.stopPropagation();e.preventDefault();e.currentTarget.setPointerCapture(e.pointerId);adjustment.current={edge,origin:point(e),initial:{...selection},next:{...selection}}}} onLostPointerCapture={()=>{adjustment.current=null}}/> )}</>}
    </div>
    {valid&&!start.current&&<div className="toolbar" style={{left:Math.max(8,Math.min(innerWidth-536,selection.x+selection.w-528)),top}}
      onPointerDown={e=>e.stopPropagation()}>
      <InkTools ink={ink}/><i/>
      <button title="挂到晾衣架 (H)" disabled={!ready||busy} onClick={()=>void finish('hang')}><Paperclip/>挂图</button>
      <button title="贴到桌面 (P)" disabled={!ready||busy} onClick={()=>void finish('pin')}><Pin/>贴图</button>
      <i/><button aria-label="保存截图" title="保存 (Ctrl+S)" disabled={!ready||busy} onClick={()=>void finish('save')}><Download/></button>
      <button title="取消 (Esc)" disabled={busy} onClick={cancel}><X/></button>
      <button className="done" title="复制截图 (Enter)" disabled={!ready||busy} onClick={()=>void finish('copy')}><Copy/>复制</button>
    </div>}
    {!selection&&<div className="hint">拖动框选　·　H 挂图　·　P 贴图　·　Esc 退出
      <button onPointerDown={e=>e.stopPropagation()} onClick={()=>void invoke('shot_line',{action:'open'}).catch(e=>fail(String(e)))}><Paperclip size={16}/>晾衣架</button></div>}
    {error&&<div className="error" onPointerDown={e=>e.stopPropagation()}>{error}<button onClick={cancel}>关闭</button></div>}
  </div>
}
