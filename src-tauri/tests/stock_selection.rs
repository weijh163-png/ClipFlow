#![cfg(all(windows, feature = "custom-protocol"))]
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[test]
#[ignore = "isolated WebView2 test using an offline snapshot from selection_benchmark"]
fn selection_window() {
    static PASSED: AtomicBool = AtomicBool::new(false);
    #[tauri::command]
    fn probe(app: tauri::AppHandle, result: String) {
        println!("Selection UI {result}");
        PASSED.store(result.starts_with("passed"), Ordering::SeqCst);
        app.exit(0)
    }
    #[tauri::command]
    fn stock_status() -> Value {
        json!({"installed":true, "models":[], "configured":false})
    }
    #[tauri::command]
    fn stock_odds_reference() -> Value {
        json!({"rows":{}})
    }
    #[tauri::command]
    fn stock_quick_selection(prices_only: Option<bool>, known_generation: Option<String>) -> Value {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/selection-perf-1217");
        let file = if known_generation.is_some() {
            "after-poll.json"
        } else {
            "after-market.json"
        };
        let mut snap: Value =
            serde_json::from_slice(&std::fs::read(dir.join(file)).unwrap()).unwrap();
        if prices_only == Some(true) {
            snap["ready"] = json!(false);
            for row in snap["rows"].as_array_mut().unwrap() {
                row.as_object_mut().unwrap().remove("buy");
                row.as_object_mut().unwrap().remove("sell");
            }
        }
        snap
    }
    #[tauri::command]
    async fn stock_market_screen(mode: String) -> Value {
        if mode == "evidence" {
            std::thread::sleep(Duration::from_millis(1600));
            return json!({"data":{"failed":0,"downloaded":1}});
        }
        json!({"data":{"session":"2026-12-17","total":5581,"createdAt":"test","rows":[]}})
    }
    let mut ctx = tauri::generate_context!();
    ctx.config_mut().app.windows.clear();
    ctx.config_mut().identifier = "com.xiaomishu.stock-selection-test".into();
    let app=tauri::Builder::default().any_thread().invoke_handler(tauri::generate_handler![
        probe,stock_status,stock_odds_reference,stock_quick_selection,stock_market_screen
    ]).setup(|app|{
        let watch=app.handle().clone();
        let app=watch.clone();
        std::thread::spawn(move||{std::thread::sleep(Duration::from_secs(30));watch.exit(4)});
        std::thread::spawn(move||{
            let w=tauri::WebviewWindowBuilder::new(&app,"stock-research",tauri::WebviewUrl::App("stock-research.html".into()))
                .inner_size(1080.,740.)
                .initialization_script("localStorage.removeItem('stock-quick-selection-v1')")
                .build().unwrap();
            std::thread::sleep(Duration::from_millis(1700));
            w.eval(r#"(async()=>{
             const $=q=>document.querySelector(q)
             const wait=ms=>new Promise(r=>setTimeout(r,ms))
             const probe=result=>window.__TAURI_INTERNALS__.invoke('probe',{result})
             const until=async(fn,label)=>{for(let i=0;i<80;i++){if(fn())return;await wait(35)}throw Error(label)}
             const rows=()=>document.querySelectorAll('.sq tbody tr').length
             const tab=i=>document.querySelectorAll('.sq-tabs button')[i]
             const frame=()=>new Promise(r=>requestAnimationFrame(r))
             try{
               await until(()=>rows()===5,'odds')
               const times=[[],[],[]]
               for(let round=0;round<12;round++)for(const i of [1,2,0]){
                 await frame()
                 const start=performance.now()
                 tab(i).click()
                 await frame()
                 if(rows()!==[5,16,24][i])throw Error('count '+i+' got '+rows())
                 times[i].push(performance.now()-start)
               }
               const field=$('[aria-label="最低净值博率"]')
               Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(field,'1.2')
               field.dispatchEvent(new Event('input',{bubbles:true}))
               await until(()=>rows()===30,'threshold')
               ;[...document.querySelectorAll('.sq button')].find(b=>b.innerText==='更新行情').click()
               await until(()=>$('.sq').innerText.includes('收盘价已更新') && rows()===30,'early prices')
               tab(1).click()
               await wait(80)
               if(rows())throw Error('premature signal')
               await until(()=>rows()===16,'final signal')
               await probe('passed click to next frame median ms '+JSON.stringify(times.map(a=>a.sort((x,y)=>x-y)[6])))
             }catch(e){await probe(String(e)+' '+document.body.innerText.slice(0,550))}
            })()"#).unwrap();
        });
        Ok(())
    }).build(ctx).unwrap();
    app.run_return(|_, _| {});
    assert!(PASSED.load(Ordering::SeqCst));
}
