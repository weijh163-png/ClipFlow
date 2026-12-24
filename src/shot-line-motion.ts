// One short-lived animation clock for the visible cards. A card's top centre
// is the hinge. The exact same transform goes to the WebView and Win32 region.
type Geometry={
  width:number; rope:boolean; avoid:boolean
  x:number; y:number; scale:number; monitorWidth:number; monitorHeight:number
}
type Pose={
  el:HTMLElement; lastTransform?:string; x:number; y:number; w:number; h:number; rest:number
  angle:number; speed:number; size:number; zoom:boolean
  dx:number; dy:number; pulling:boolean; entry:number; hover:boolean
}

const clamp=(n:number,min:number,max:number)=>Math.min(max,Math.max(min,n))
const reduced=()=>matchMedia('(prefers-reduced-motion: reduce)').matches

export function lineMotion(send:(layout:string)=>Promise<void>,error:(e:unknown)=>void){
  const poses=new Map<HTMLElement,Pose>()
  let frame=0,previous=0,areas:number[][]=[],base:Geometry|undefined
  let sent='',pending='',inFlight=false,heldHeight=0
  // Keep only the latest shape if a native frame takes longer than a paint.
  async function submit(text:string){
    if(text===sent)return
    sent=pending=text
    if(inFlight)return
    inFlight=true
    try{
      while(pending){
        const layout=pending
        pending=''
        try{await send(layout)}
        catch(e){if(sent===layout)sent='';error(e)}
      }
    }finally{inFlight=false}
  }
  function schedule(){
    if(frame)return
    if(!previous)previous=performance.now()
    frame=requestAnimationFrame(()=>{frame=0;paint(performance.now())})
  }
  function paint(now:number){
    if(!base)return
    const quiet=reduced()
    const dt=previous?clamp((now-previous)/1000,0,.034):0
    const cards:number[][]=[]
    let moving=false,height=Math.max(...areas.map(r=>r[3]))
    for(const p of poses.values()){
      const target=p.pulling?-p.dx*.52:p.zoom?0:p.hover?p.rest*.28:p.rest
      const size=p.zoom?1.56:p.hover?1.035:1
      if(quiet){
        p.angle=p.rest;p.speed=0;p.entry=0;p.size=size
      }else{
        // Substeps keep the damped pendulum stable on a busy desktop.
        for(let time=dt;time>0;time-=.008){
          const step=Math.min(time,.008)
          p.speed+=((target-p.angle)*820-p.speed*32)*step
          p.angle=clamp(p.angle+p.speed*step,-9,9)
        }
        p.size+=(size-p.size)*(1-Math.exp(-dt*31))
        p.entry=Math.max(0,p.entry-dt*8)
        if(Math.abs(p.angle-target)<.055&&Math.abs(p.speed)<1.8){p.angle=target;p.speed=0}
        if(Math.abs(p.size-size)<.003)p.size=size
        moving ||= p.angle!==target||p.speed!==0||p.size!==size||p.entry>0
      }
      const scale=p.size*(1-.09*p.entry*p.entry)
      const radians=p.angle*Math.PI/180,a=Math.cos(radians)*scale,b=Math.sin(radians)*scale
      const half=a*p.w/2
      const x=clamp(p.x+p.dx,half+Math.max(0,b*p.h)+1,base.width-half+Math.min(0,b*p.h)-1)
      const y=p.y+p.dy-p.entry*p.entry*5
      const transform='matrix('+[a,b,-b,a,x-p.x,y-p.y].join(',')+')'
      if(p.lastTransform!==transform){p.el.style.transform=transform;p.lastTransform=transform}
      cards.push([+x.toFixed(2),+y.toFixed(2),p.w,p.h,+a.toFixed(4),+b.toFixed(4)])
      height=Math.max(height,y+a*p.h+Math.abs(b)*p.w/2)
    }
    // Reserve vertical room once for a gesture. Only the card outlines can
    // receive input in that space. Avoid resizing the WebView on every tick.
    if(moving && poses.size){
      heldHeight=Math.max(heldHeight,...Array.from(poses.values(),p=>
        p.y+p.h*(p.zoom||p.size>1.04?1.56:1.04)+15))
      height=Math.max(height,heldHeight)
    }else heldHeight=height
    void submit(JSON.stringify({...base,height:Math.ceil(height),areas,cards}))
    previous=moving?now:0
    if(moving)schedule()
  }
  return {
    layout(root:HTMLElement,geometry:Geometry){
      base=geometry
      areas=Array.from(root.querySelectorAll<HTMLElement>('[data-hit]'),el=>{
        const r=el.getBoundingClientRect()
        return [r.left,r.top,r.right,r.bottom,Number(el.dataset.hit)]
      })
      const visible=new Set(root.querySelectorAll<HTMLElement>('.pivot'))
      for(const el of poses.keys())if(!visible.has(el))poses.delete(el)
      for(const el of visible){
        const wrap=el.parentElement!
        const rest=Number(wrap.dataset.tilt)
        const w=el.offsetWidth,h=el.offsetHeight
        const x=wrap.offsetLeft+w/2,y=wrap.offsetTop,zoom=wrap.classList.contains('zoom')
        const old=poses.get(el)
        if(old)Object.assign(old,{x,y,w,h,rest,zoom})
        else poses.set(el,{el,x,y,w,h,rest,zoom,angle:rest*1.75,speed:0,size:1,
          dx:0,dy:0,pulling:false,entry:1,hover:false})
      }
      paint(performance.now())
    },
    hover(el:HTMLElement,inside:boolean,direction:number){
      const p=poses.get(el)
      if(!p||p.hover===inside)return
      p.hover=inside
      if(!p.pulling)p.speed=direction*(inside?-155:-95)
      schedule()
    },
    pull(el:HTMLElement,dx:number,dy:number,pressed:boolean){
      const p=poses.get(el)
      if(!p)return
      if(!pressed)p.speed+=p.dx*14
      p.dx=clamp(dx,-7,7);p.dy=clamp(dy,-4,7);p.pulling=pressed
      schedule()
    },
    dispose(){cancelAnimationFrame(frame);frame=0;poses.clear();pending='';base=undefined}
  }
}
