#![cfg(all(windows, feature = "custom-protocol"))]
use serde_json::{json, Value};

#[test]
#[ignore = "opens a WebView2 window with simulated historical and streaming quotes only"]
fn chart_readout() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static PASSED: AtomicBool = AtomicBool::new(false);
    #[tauri::command]
    fn probe(app: tauri::AppHandle, result: String) {
        println!("Stock chart UI: {result}");
        PASSED.store(result == "passed", Ordering::SeqCst);
        app.exit(if result == "passed" { 0 } else { 3 })
    }
    #[tauri::command]
    fn stock_status() -> Value {
        json!({"installed":true, "models":[], "configured":false})
    }
    #[tauri::command]
    fn stock_history(report_id: Option<String>) -> Value {
        if report_id.is_none() {
            return json!([{"code":"000000","name":"图表测试","date":"2026-12-17","id":"mock"}]);
        }
        let bar = |time: String, price: f64| {
            json!({"time":time,"open":price,"close":price,
            "high":price+0.1,"low":price-0.1,"volume":100})
        };
        let daily: Vec<_> = (1..=17)
            .map(|day| {
                bar(
                    format!("2026-12-{day:02}"),
                    match day {
                        16 => 11.,
                        17 => 9.9,
                        _ => 10.,
                    },
                )
            })
            .collect();
        let minutes: Vec<_> = [16, 17]
            .into_iter()
            .flat_map(|day| {
                (31..=39).map(move |minute| {
                    bar(
                        format!("2026-12-{day} 09:{minute}"),
                        9.9 + (39 - minute) as f64 * 0.02,
                    )
                })
            })
            .collect();
        let series = |bars: Vec<Value>| json!({"bars":bars,"source":"测试","adjust":"不复权","volume_unit":"手"});
        json!([{"kind":"snapshot","data":{"code":"000000","exchange":"SZ","name":"图表测试",
            "observed":"2026-12-17T09:39:10+08:00","quote":{"provider_time":"2026-12-17 09:39:10","last_close":11.},
            "series":{"rawDay":series(daily),"m1":series(minutes)},"missing":[],"live":false}}])
    }
    #[tauri::command]
    fn stock_run() -> Value {
        let data = stock_history(Some("mock".into()))[0]["data"].clone();
        json!({"kind":"report","data":data,"cards":{},"sections":{},"markdown":"","conclusion":"","degraded":false})
    }
    #[tauri::command]
    fn stock_intraday_refresh(minutes: bool) -> Value {
        let mut data = stock_history(Some("mock".into()))[0]["data"].clone();
        if !minutes {
            return json!({"code":"000000","quote":data["quote"]});
        }
        data["observed"] = json!("2026-12-17T09:40:10+08:00");
        data["series"]["m1"]["bars"]
            .as_array_mut()
            .unwrap()
            .push(json!({
              "time":"2026-12-17 09:40","open":9.9,"close":10.89,"high":10.89,"low":9.9,"volume":20
            }));
        json!({"data":data})
    }
    let mut ctx = tauri::generate_context!();
    ctx.config_mut().app.windows.clear();
    ctx.config_mut().identifier = "com.xiaomishu.stock-chart-test".into();
    let app = tauri::Builder::default().any_thread()
        .invoke_handler(tauri::generate_handler![probe,stock_status,stock_history,stock_run,stock_intraday_refresh])
        .setup(|app| {
            let app = app.handle().clone();
            let watch = app.clone();
            std::thread::spawn(move||{std::thread::sleep(std::time::Duration::from_secs(20));watch.exit(4)});
            std::thread::spawn(move||{
                let window = tauri::WebviewWindowBuilder::new(&app,"stock-research",
                    tauri::WebviewUrl::App("stock-research.html".into()))
                    .inner_size(1060.,760.).build().unwrap();
                std::thread::sleep(std::time::Duration::from_millis(1800));
                window.eval(r#"(async()=>{
                    const probe=result=>window.__TAURI_INTERNALS__.invoke("probe",{result})
                    const wait=ms=>new Promise(resolve=>setTimeout(resolve,ms))
                    const $=q=>document.querySelector(q)
                    const check=(ok,reason)=>{if(!ok)throw Error(reason)}
                    const click=async name=>{
                      const button=[...document.querySelectorAll('button')].find(b=>b.innerText.trim()===name)
                      check(button,name)
                      button.click()
                      await wait(420)
                    }
                    try{
                      await click('分析记录')
                      $('.sr-history button').click()
                      await wait(650)
                      await click('不复权日 K')
                      await click('近 12 根')
                      const labels=()=>[...document.querySelectorAll('.sr-change-strip text')]
                      check(labels().length===12,'labels '+labels().length)
                      check(labels()[10].textContent==='+10.00%' && labels()[11].textContent==='-10.00%','returns')
                      check($('#stock-intraday .recharts-line-curve')?.getTotalLength()>1,'minute path')
                      check($('#stock-intraday').innerText.includes('-10.00%'),'previous close')
                      const box=$('#stock-kline .sr-chart .recharts-wrapper')
                      box.scrollIntoView()
                      await wait(350)
                      const rect=labels()[10].getBoundingClientRect()
                      const line=[...box.querySelectorAll('.recharts-bar-rectangle line')].at(-2)?.getBoundingClientRect()
                      const delta=line?.left-rect.left-rect.width/2
                      const send=type=>box.dispatchEvent(new MouseEvent(type,{clientX:rect.left+rect.width/2,clientY:rect.top+105,bubbles:true}))
                      send('mousemove')
                      await wait(400)
                      check($('#stock-kline .sr-tooltip')?.innerText.includes('+10.00%'),'tooltip')
                      send('click')
                      await wait(400)
                      check($('.sr-intraday select').value==='2026-12-16','day click')
                      await click('分时线')
                      check($('.sr-intraday select').value==='2026-12-17','latest')
                      await click('看 K 线')
                      check(labels().length===12,'zoom lost')
                      await click('1 分钟 K')
                      check($('.sr-change-summary').innerText.includes('09:39'),'minute candles')
                      check(Math.abs(delta)<2,'axis alignment delta='+delta)
                      // Only this isolated WebView's polling clock is in the trading session.
                      Date.now=()=>Date.parse("2026-12-17T09:40:10+08:00")
                      const input=$('.sr-form input')
                      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(input,'000000')
                      input.dispatchEvent(new Event('input',{bubbles:true}))
                      await wait(120)
                      await click('刷新行情')
                      await wait(850)
                      check($('#stock-intraday').innerText.includes('09:40'),'live session not refreshed')
                      check($('.sr-change-summary').innerText.includes('09:40') && $('.sr-change-summary').innerText.includes('+10.00%'),'live candles not refreshed')
                      check($('#stock-intraday').innerText.includes('-1.00%'),'session vs minute baseline')
                      await click('不复权日 K')
                      check(labels().length===12,'refresh changed daily zoom')
                      await probe('passed')
                    }catch(e){await probe(String(e)+' '+document.body.innerText.slice(-650))}
                })()"#).unwrap();
            });
            Ok(())
        }).build(ctx).unwrap();
    assert_eq!(app.run_return(|_, _| {}), 0);
    assert!(PASSED.load(Ordering::SeqCst));
}
