#![cfg(all(windows, feature = "custom-protocol"))]

#[test]
#[ignore = "isolated desktop navigation test without system clipboard, financial DB or startup plugins"]
fn main_navigation() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static OK: AtomicBool = AtomicBool::new(false);
    #[tauri::command]
    fn probe(app: tauri::AppHandle, result: String) {
        println!("UI check {result}");
        OK.store(result == "ok", Ordering::SeqCst);
        app.exit(0)
    }
    let mut ctx = tauri::generate_context!();
    ctx.config_mut().app.windows.clear();
    ctx.config_mut().identifier = "com.xiaomishu.module-switch-test".into();
    let app=tauri::Builder::default().any_thread()
        .invoke_handler(tauri::generate_handler![probe])
        .setup(|app|{
            let app=app.handle().clone();
            let watchdog=app.clone();
            std::thread::spawn(move||{std::thread::sleep(std::time::Duration::from_secs(17));watchdog.exit(5)});
            std::thread::spawn(move||{
                let w=tauri::WebviewWindowBuilder::new(&app,"main",tauri::WebviewUrl::App("index.html".into())).inner_size(380.,650.).decorations(false).build().unwrap();
                std::thread::sleep(std::time::Duration::from_millis(1900));
                w.eval(r#"(async()=>{
                  const wait=ms=>new Promise(r=>setTimeout(r,ms))
                  const send=result=>window.__TAURI_INTERNALS__.invoke("probe",{result})
                  try{
                    for(let i=0;i<85&&!document.querySelector(".module-switch button");i++)await wait(100)
                    const tabs=[...document.querySelectorAll(".module-switch button")]
                    const bar=document.querySelector(".module-indicator")
                    if(tabs.length!==3||!bar)throw Error("no tabs "+document.readyState+" "+performance.getEntriesByType("resource").length)
                    for(const i of [1,0,2,0,1]){
                      tabs[i].click()
                      await wait(330)
                      const r=bar.getBoundingClientRect(),t=tabs[i].getBoundingClientRect()
                      if(tabs[i].getAttribute("aria-pressed")!=="true"||!r.width||Math.abs(r.left-t.left)>1||Math.abs(r.width-t.width)>1)throw Error("wrong active tab "+i+" "+JSON.stringify([r,t]))
                    }
                    for(const i of [2,1,0,1,2]){tabs[i].click();await wait(35)}
                    await wait(350)
                    if(document.querySelector('.module-switch [aria-pressed=true]')!==tabs[2]||!document.body.innerText.includes("新建"))throw Error("rapid switch")
                    await send('ok')
                  }catch(e){await send(String(e)+" "+document.body.innerText.slice(0,180))}
                })()"#).unwrap();
            });
            Ok(())
        }).build(ctx).unwrap();
    app.run_return(|_, _| {});
    assert!(OK.load(Ordering::SeqCst))
}
