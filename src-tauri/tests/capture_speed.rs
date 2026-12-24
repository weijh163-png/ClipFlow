#![cfg(all(windows, feature = "custom-protocol"))]
use app_lib::{light_screenshot, shot_line};
use std::sync::atomic::{AtomicU32, Ordering};
use tauri::Manager;
#[test]
#[ignore = "isolated desktop test over a synthetic fullscreen pattern"]
fn capture_speed() {
    static STEP: AtomicU32 = AtomicU32::new(0);
    #[tauri::command]
    fn probe(app: tauri::AppHandle, step: u32, msg: String) {
        if !msg.is_empty() {
            println!("capture error {msg}");
            app.exit(2);
            return;
        }
        STEP.store(step, Ordering::SeqCst)
    }
    let mut ctx = tauri::generate_context!();
    ctx.config_mut().app.windows.clear();
    ctx.config_mut().identifier = "com.xiaomishu.capture-speed-test".into();
    let app=tauri::Builder::default().any_thread()
 .invoke_handler(tauri::generate_handler![probe,light_screenshot::screenshot_get_capture, light_screenshot::screenshot_ready, light_screenshot::screenshot_cancel,light_screenshot::screenshot_show,shot_line::shot_hang,shot_line::shot_line])
 .setup(|app|{
 let app=app.handle().clone();
 let watch=app.clone();
 std::thread::spawn(move||{std::thread::sleep(std::time::Duration::from_secs(32));watch.exit(3)});
 std::thread::spawn(move||{
 let wait=|ms|std::thread::sleep(std::time::Duration::from_millis(ms));
 let owner=tauri::WebviewWindowBuilder::new(&app,"fixture",tauri::WebviewUrl::App("about:blank".into())).decorations(false).always_on_top(true).fullscreen(true).build().unwrap();
 wait(1000);
 owner.eval("document.body.innerHTML='<div style=\"height:100vh;background:repeating-linear-gradient(45deg,#242c40,#55bdad 120px,#242c40 240px)\"></div>'").unwrap();
 wait(600);
 println!("monitor {:?}",owner.inner_size().unwrap());
 for n in 0..4 {
 let p=owner.inner_position().unwrap();
 let s=owner.inner_size().unwrap();
 let c=app.cursor_position().unwrap();
 assert!(c.x>=p.x as f64&&c.y>=p.y as f64&&c.x<(p.x+s.width as i32) as f64&&c.y<(p.y+s.height as i32) as f64);
 let start=std::time::Instant::now();
 light_screenshot::open(&app).unwrap();
 let prep=start.elapsed();
 let w=app.get_webview_window("screenshot").unwrap();
 while !w.is_visible().unwrap(){wait(2);assert!(start.elapsed().as_secs()<8)}
 let visible=start.elapsed();
 w.eval(r#"(()=>{
    const invoke=window.__TAURI_INTERNALS__.invoke
    function check(){
        const canvas=document.querySelector('.shot-image')
        if(document.querySelector('.error'))return invoke('probe',{step:0,msg:document.querySelector('.error').innerText})
        if(!canvas||canvas.style.visibility!=='visible')return setTimeout(check,5)
        if(document.querySelector('.cutout'))return invoke('probe',{step:0,msg:'stale selection'})
        invoke('probe',{step:1,msg:''})
    }
    check()
 })()"#).unwrap();
 while STEP.load(Ordering::SeqCst)!=1{wait(2);assert!(start.elapsed().as_secs()<8)}
 println!("run {n}: backend {:?}, visible {:?}, pixels ready {:?}",prep,visible,start.elapsed());
 STEP.store(0,Ordering::SeqCst);
 if n<3{
    light_screenshot::screenshot_cancel(app.clone());
    wait(300);
    assert!(!w.is_visible().unwrap());
    continue
 }
 w.eval(r#"(async()=>{
  const invoke=window.__TAURI_INTERNALS__.invoke
  const $=s=>document.querySelector(s),sleep=ms=>new Promise(r=>setTimeout(r,ms))
  const drag=async(el,x,y)=>{
    el.setPointerCapture=()=>{}
    for(const [type,dx,dy] of [['pointerdown',0,0],['pointermove',x,y],['pointerup',x,y]]){
        el.dispatchEvent(new PointerEvent(type,{pointerId:5,bubbles:true,clientX:120+dx,clientY:120+dy}))
        await sleep(50)
    }
  }
  try{
    await drag($('.shot'),460,270)
    $('[aria-label="矩形"]').click()
    await sleep(80)
    await drag($('.cutout canvas'),100,50)
    if($('[aria-label="撤销"]').disabled)throw Error('mark missing')
    $('button[title="贴到桌面 (P)"]').click()
  }catch(e){invoke('probe',{step:0,msg:String(e)})}
 })()"#).unwrap();
 wait(2600);
 if w.is_visible().unwrap(){w.eval("window.__TAURI_INTERNALS__.invoke('probe',{step:0,msg:'pin failed '+document.body.innerText})").unwrap();return}
 let pin=app.webview_windows().into_iter().find(|(k,_)|k.starts_with("shot-pin-")).unwrap().1;
 pin.eval(r#"(async()=>{
  const invoke=window.__TAURI_INTERNALS__.invoke
  const $=s=>document.querySelector(s),sleep=ms=>new Promise(r=>setTimeout(r,ms))
  const id=new URLSearchParams(location.search).get("id")
  const get=()=>invoke('shot_line',{action:'get',id})
  try{
    const first=await get()
    if(first.card.width!==Math.round(580*devicePixelRatio)-Math.round(120*devicePixelRatio))throw Error('crop')
    $('button[title="编辑与便签"]').click()
    await sleep(100)
    $('[aria-label="箭头"]').click()
    await sleep(80)
    const el=$('.picture canvas'),r=el.getBoundingClientRect()
    el.setPointerCapture=()=>{}
    for(const [type,f] of [['pointerdown',.2],['pointermove',.6],['pointerup',.7]]){
      el.dispatchEvent(new PointerEvent(type,{pointerId:7,bubbles:true,clientX:r.x+r.width*f,clientY:r.y+r.height*f}))
    }
    await sleep(80)
    $('button[title="保存到当前挂图"]').click()
    await sleep(1100)
    const second=await get()
    if(!second.canRestore||second.png===first.png||second.card.id!==first.card.id)throw Error('update')
    await invoke('shot_line',{action:'restore',id})
    if((await get()).png!==first.png)throw Error('restore')
    await invoke('probe',{step:2,msg:''})
  }catch(e){invoke('probe',{step:0,msg:String(e)+' '+document.body.innerText})}
 })()"#).unwrap();
 while STEP.load(Ordering::SeqCst)!=2{wait(30);assert!(start.elapsed().as_secs()<15)}
 println!("checked selection, rectangle, pin, arrow, in-place save, original restoration");
 }
 app.exit(0)
 });
 Ok(())}).build(ctx).unwrap();
    assert_eq!(app.run_return(|_, _| {}), 0);
    assert_eq!(STEP.load(Ordering::SeqCst), 2);
}
