import { useEffect, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import ScreenshotApp from './screenshot-app'

type Session = [number,number,number]
function EditorHost(){
  const [session,setSession]=useState<Session|null>(null)
  useEffect(()=>{
    let version=0,disposed=false
    const refresh=async()=>{
      const request=++version
      const next=await invoke<Session|null>('screenshot_ready')
      if(!disposed&&request===version)setSession(next)
    }
    const off=listen('screenshot-refresh',refresh)
    void off.then(refresh)
    return ()=>{disposed=true;void off.then(fn=>fn())}
  },[])
  return session?<ScreenshotApp key={session[0]} id={session[0]} width={session[1]} height={session[2]}/>:null
}
createRoot(document.getElementById('root')!).render(<EditorHost/>)
