#![cfg(all(windows, feature = "custom-protocol"))]
use app_lib::shot_line::{add_png, privacy};
use std::io::Cursor;
use tauri::{AppHandle, Manager};
#[test]
#[ignore = "opens an isolated WebView2 line and synthetic pin on a Windows desktop"]
fn desktop_line_smoke() {
    #[tauri::command]
    fn probe(app: AppHandle, result: String) {
        println!("desktop-check {result}");
        app.exit(if result == "ok" { 0 } else { 2 });
    }
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    context.config_mut().identifier = "com.xiaomishu.shot-line-test".into();
    let app=tauri::Builder::default().any_thread()
            .invoke_handler(tauri::generate_handler![app_lib::shot_line::shot_line,app_lib::shot_line::shot_hang,probe])
            .setup(|app|{
                let app=app.handle().clone();
                let timeout=app.clone();
                std::thread::spawn(move||{std::thread::sleep(std::time::Duration::from_secs(25)); timeout.exit(4);});
                std::thread::spawn(move||{
                    let mut png=Cursor::new(Vec::new());
                    image::RgbaImage::from_pixel(460,270,image::Rgba([35,136,142,255])).write_to(&mut png,image::ImageFormat::Png).unwrap();
                    add_png(&app,png.into_inner(),false).unwrap();
                    let line=app.get_webview_window("shot-line").unwrap();
                    let wait=|ms|std::thread::sleep(std::time::Duration::from_millis(ms));
                    wait(1900);
                    let mut other=Cursor::new(Vec::new());
                    image::RgbaImage::new(300,200).write_to(&mut other,image::ImageFormat::Png).unwrap();
                    add_png(&app,other.into_inner(),false).unwrap();
                    wait(700);
                    line.eval(r#"(()=>{
                        const photo = document.querySelectorAll('.photo img')[1]
                        if (!photo?.naturalWidth || document.querySelectorAll('.hanger').length!==2)
                            return window.__TAURI_INTERNALS__.invoke('probe',{result:'line '+document.body.innerText})
                        photo.closest('.pivot').querySelector('button[title="贴到桌面"]').click()
                    })()"#).unwrap();
                    wait(2300);
                    let Some(w)=app.webview_windows().into_iter().find(|(name,_)|name.starts_with("shot-pin-")).map(|(_,w)|w) else{
                        println!("no pin");app.exit(3);return;
                    };
                    if line.inner_size().unwrap().height>100 {println!("did not retract");app.exit(5);return}
                    privacy(&app,true);
                    if w.is_visible().unwrap() || line.is_visible().unwrap(){app.exit(6);return}
                    privacy(&app,false);
                    if !w.is_visible().unwrap(){app.exit(7);return}
                    w.eval(r#"(async()=>{
                        const ok=document.querySelector('img')?.naturalWidth===460
                        document.querySelector('button[title="编辑与便签"]')?.click()
                        await new Promise(r=>setTimeout(r,200))
                        const invoke=window.__TAURI_INTERNALS__.invoke
                        if(!ok||!document.querySelector('.editbar'))return invoke('probe',{result:'edit failed'})
                        const c=document.createElement('canvas')
                        c.width=550;c.height=180
                        const ctx=c.getContext('2d')
                        ctx.fillStyle='white';ctx.fillRect(0,0,550,180)
                        ctx.fillStyle='black';ctx.font='44px Arial';ctx.fillText('INVOICE 24680',42,100)
                        await invoke('shot_hang',{pngBase64:c.toDataURL().split(',')[1],detached:false})
                    })()"#).unwrap();
                    wait(1200);
                    line.eval(r#"(async()=>{
                        const invoke=window.__TAURI_INTERNALS__.invoke
                        try{
                            const {cards}=await invoke('shot_line',{action:'list'})
                            if(cards.length!==3)throw Error('missing PNG')
                            const words=await invoke('shot_line',{action:'ocr',id:cards[0].id})
                            const input=document.querySelector('input')
                            Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(input,'24680')
                            input.dispatchEvent(new Event('input',{bubbles:true}))
                            await new Promise(r=>setTimeout(r,1700))
                            await invoke('probe',{result:words.replace(/\s/g,'').includes('24680')&&document.querySelectorAll('.hanger').length===1?'ok':'OCR '+words+' '+document.body.innerText})
                        }catch(e){await invoke('probe',{result:String(e)})}
                    })()"#).unwrap();
                });
                Ok(())
            }).build(context).unwrap();
    assert_eq!(app.run_return(|_, _| {}), 0);
}
