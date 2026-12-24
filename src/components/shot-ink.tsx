import { useLayoutEffect, useRef, useState } from 'react'
import { ArrowUpRight, Pencil, Square, Type, Undo2 } from 'lucide-react'

type Point = {x:number; y:number}
type Tool = 'pen' | 'rect' | 'arrow' | 'text'
type Mark = {tool:Tool; points:Point[]; text?:string}
const tools = [
  ['pen', '画笔', Pencil], ['rect', '矩形', Square], ['arrow', '箭头', ArrowUpRight], ['text', '文字', Type]
] as const
export function useInk(width:number,height:number,initial:Tool|null=null) {
  const [tool,setTool]=useState<Tool|null>(initial)
  const [marks,setMarks]=useState<Mark[]>([])
  const [draft,setDraft]=useState<Mark|null>(null)
  const [input,setInput]=useState<Point|null>(null)
  const drawing=useRef<Mark|null>(null)
  function clear(){
    drawing.current=null
    setTool(initial);setMarks([]);setDraft(null);setInput(null)
  }
  return {width,height,tool,setTool,marks,setMarks,draft,setDraft,drawing,input,setInput,clear,
    undo:()=>setMarks(old=>old.slice(0,-1))}
}
type Ink = ReturnType<typeof useInk>

export function InkTools({ink}:{ink:Ink}){
  return <>{tools.map(([key,title,Icon])=><button key={key} title={title} aria-label={title}
    aria-pressed={key===ink.tool} className={key===ink.tool?'active':''} onClick={()=>ink.setTool(key)}><Icon size={17}/></button>)}
    <button title="撤销 (Ctrl+Z)" aria-label="撤销" disabled={!ink.marks.length} onClick={ink.undo}><Undo2 size={17}/></button></>
}

// Both preview and export use the same image coordinates.
export function drawInk(ctx:CanvasRenderingContext2D,ink:Ink,draft=false) {
  ctx.save()
  ctx.scale(ctx.canvas.width/ink.width,ctx.canvas.height/ink.height)
  ctx.strokeStyle=ctx.fillStyle='#ed4e4e'
  ctx.lineWidth=3;ctx.lineCap='round';ctx.lineJoin='round'
  ctx.font='bold 22px "Microsoft YaHei", sans-serif'
  for(const m of draft&&ink.draft?[...ink.marks,ink.draft]:ink.marks){
    const [a,b]=m.points
    if(m.tool==='text')ctx.fillText(m.text||'',a.x,a.y)
    else if(m.tool==='rect')ctx.strokeRect(a.x,a.y,b.x-a.x,b.y-a.y)
    else{
      ctx.beginPath();ctx.moveTo(a.x,a.y)
      for(const p of m.points)ctx.lineTo(p.x,p.y)
      if(m.tool==='arrow'){
        const angle=Math.atan2(b.y-a.y,b.x-a.x)
        for(const d of [-Math.PI/6,Math.PI/6]){
          ctx.moveTo(b.x,b.y)
          ctx.lineTo(b.x-15*Math.cos(angle+d),b.y-15*Math.sin(angle+d))
        }
      }
      ctx.stroke()
    }
  }
  ctx.restore()
}

export function InkLayer({ink,editable=true}:{ink:Ink;editable?:boolean}){
  const ref=useRef<HTMLCanvasElement>(null)
  const {width,height,tool,marks,draft,input}=ink
  useLayoutEffect(()=>{
    const canvas=ref.current
    if(!canvas)return
    const ctx=canvas.getContext('2d')!
    ctx.clearRect(0,0,canvas.width,canvas.height)
    drawInk(ctx,ink,true)
  },[width,height,marks,draft])
  const point=(e:React.PointerEvent<HTMLCanvasElement>)=>{
    const box=e.currentTarget.getBoundingClientRect()
    return {x:(e.clientX-box.left)*width/box.width,y:(e.clientY-box.top)*height/box.height}
  }
  function finish(){
    ink.drawing.current=null;ink.setDraft(null)
  }
  function advance(e:React.PointerEvent<HTMLCanvasElement>,end:boolean){
    const m=ink.drawing.current
    if(!m)return
    e.stopPropagation()
    const p=point(e)
    const next={...m,points:m.tool==='pen'?[...m.points,p]:[m.points[0],p]}
    if(end){ink.setMarks(old=>[...old,next]);finish()}
    else{ink.drawing.current=next;ink.setDraft(next)}
  }
  if(!marks.length&&!tool)return null
  return <>
    <canvas ref={ref} width={Math.max(1,Math.round(width*devicePixelRatio))} height={Math.max(1,Math.round(height*devicePixelRatio))}
      style={{position:'absolute',inset:0,width:'100%',height:'100%',cursor:'crosshair',touchAction:'none',pointerEvents:editable&&tool?'auto':'none'}}
      onPointerDown={e=>{
        e.stopPropagation()
        if(!tool||e.button!==0||input)return
        const p=point(e)
        if(tool==='text'){ink.setInput(p);return}
        e.currentTarget.setPointerCapture(e.pointerId)
        ink.drawing.current={tool,points:[p,p]}
      }}
      onPointerMove={e=>advance(e,false)} onPointerUp={e=>advance(e,true)} onLostPointerCapture={finish}/>
    {input&&editable&&<input autoFocus placeholder="输入文字" aria-label="标注文字"
      style={{position:'absolute',zIndex:2,left:Math.min(75,input.x/width*100)+'%',top:Math.max(0,(input.y-24)/height*100)+'%',background:'white',color:'#be2831',padding:4,border:'1px solid #ed4e4e',width:'min(175px,100%)',fontSize:16}}
      onPointerDown={e=>e.stopPropagation()}
      onKeyDown={e=>{
        e.stopPropagation()
        if(e.nativeEvent.isComposing)return
        if(e.key==='Escape')e.currentTarget.value=''
        if(e.key==='Escape'||e.key==='Enter')e.currentTarget.blur()
      }}
      onBlur={e=>{
        const text=e.currentTarget.value.trim()
        if(text)ink.setMarks(old=>[...old,{tool:'text',points:[{...input,y:Math.max(20,input.y)}],text}])
        ink.setInput(null)
      }}/>}
  </>
}
