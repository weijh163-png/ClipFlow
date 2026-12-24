#![cfg(all(windows, feature = "custom-protocol"))]
use app_lib::batch_print;
use tauri::{AppHandle, Emitter};

#[test]
#[ignore = "opens isolated WebView2 windows with synthetic files, no printer or cloud handler"]
fn print_planning_and_lookup() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static PASSED: AtomicUsize = AtomicUsize::new(0);
    #[tauri::command]
    fn probe(app: AppHandle, result: String) {
        println!("UI check {result}");
        match result.as_str() {
            "queue" | "lookup" => {
                if PASSED.fetch_add(1, Ordering::SeqCst) == 1 {
                    app.exit(0)
                }
            }
            _ => app.exit(3),
        }
    }
    #[tauri::command]
    fn business_index() -> serde_json::Value {
        serde_json::json!({"warnings":[],"events":[],"rows":[
            {"scope":"本机项目库","kind":"付款单位","name":"安徽工业大学","other":"示例教育公司","source":"测试","confirmed":true},
            {"scope":"本机项目库","kind":"付款单位","name":"无关项目","other":"无关公司","source":"测试","confirmed":true}
        ]})
    }
    #[tauri::command]
    fn take_business_search() -> String {
        "示例教育公司".into()
    }
    #[tauri::command]
    fn batch_print_take_pending() -> Vec<String> {
        vec![]
    }
    let dir = tempfile::tempdir().unwrap();
    let files = [
        "未分类.docx",
        "合肥工业大学回单.jpg",
        "01-安工大物业服务费（盖章版）.xlsx",
        "示例教育公司发票.docx",
    ];
    let paths = files.map(|f| {
        let p = dir.path().join(f);
        std::fs::write(&p, if f.contains("发票") { "a" } else { "b" }).unwrap();
        p
    });
    let nested = dir.path().join("子目录");
    std::fs::create_dir(&nested).unwrap();
    let missing = nested.join("安徽建筑大学发票.pdf");
    std::fs::write(&missing, b"test").unwrap();
    std::fs::write(nested.join("ignore.txt"), b"test").unwrap();
    let found = tauri::async_runtime::block_on(batch_print::batch_print_list_folder(
        dir.path().to_string_lossy().into_owned(),
    ))
    .unwrap();
    assert_eq!(found.len(), 5);
    assert!(found.contains(&missing.to_string_lossy().into_owned()));
    let mut ctx = tauri::generate_context!();
    ctx.config_mut().app.windows.clear();
    ctx.config_mut().identifier = "com.xiaomishu.planner-ui-test".into();
    let app=tauri::Builder::default().any_thread()
        .invoke_handler(tauri::generate_handler![probe,business_index,take_business_search,batch_print_take_pending,batch_print::batch_print_inspect,batch_print::print_checks])
        .setup(move|app|{
        let app=app.handle().clone();
        let watch=app.clone();
        std::thread::spawn(move||{std::thread::sleep(std::time::Duration::from_secs(24));watch.exit(4)});
        std::thread::spawn(move||{
            let wait=|ms|std::thread::sleep(std::time::Duration::from_millis(ms));
            let w=tauri::WebviewWindowBuilder::new(&app,"batch-print",tauri::WebviewUrl::App("batch-print.html".into())).inner_size(1060.,710.).build().unwrap();
            wait(1700);
            w.emit("tauri://drag-drop",serde_json::json!({"paths":paths,"position":{"x":120,"y":100}})).unwrap();
            wait(700);
            w.eval(r#"(async()=>{
              const probe=result=>window.__TAURI_INTERNALS__.invoke("probe",{result})
              const wait=ms=>new Promise(r=>setTimeout(r,ms))
              const $=q=>document.querySelector(q)
              const rows=()=>[...document.querySelectorAll('[data-queue-row]')]
              const order=()=>rows().map(x=>x.dataset.queueRow.split('\\').pop()).join()
              try{
                if(rows().length!==4)throw Error('drop')
                const orig=order()
                const undo=async()=>{$('.queue-tools button:nth-child(2)').click();await wait(120);if(order()!==orig)throw Error('undo')}
                const grip=$('.queue-grip')
                grip.setPointerCapture=()=>{}
                const end=rows()[2].getBoundingClientRect()
                const fire=(type,y)=>grip.dispatchEvent(new PointerEvent(type,{pointerId:3,clientX:end.left+80,clientY:y,bubbles:true}))
                fire('pointerdown',grip.getBoundingClientRect().top+5)
                fire('pointermove',end.bottom-4);await wait(50);fire('pointerup',end.bottom-4);await wait(100)
                if(!rows()[2].dataset.queueRow.endsWith('未分类.docx'))throw Error('move')
                await undo()
                $('.queue-tools button').click();await wait(300)
                const t=$('.plan textarea')
                Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(t,'安徽工业大学\n合肥工业大学\n安徽建筑大学')
                t.dispatchEvent(new Event('input',{bubbles:true}));await wait(400)
                if($('.plan-missing p')?.innerText!=='安徽建筑大学')throw Error('missing')
                if(!$('.plan-list').innerText.includes('内容相同 ×3'))throw Error('check hash')
                const guess=$('.plan-infer input')
                const preview=()=>$('.plan-list').innerText.includes('安工大 → 安徽工业大学')
                if(!guess?.checked||!preview())throw Error('missing abbreviation inference')
                guess.click();await wait(90)
                if(preview()||$('.plan-list select[aria-label*="安工大"]').value)throw Error('strict matching')
                guess.click();await wait(90)
                if(!preview())throw Error('toggle inference')
                $('.plan-list select[aria-label*="安工大"]').closest('article').querySelector('button').click()
                await wait(90)
                if($('.plan-confirm input').value!=='安工大')throw Error('alias memory')
                $('.plan-confirm footer button').click()
                await wait(90)
                const manual=$('.plan-list select[aria-label*="未分类"]')
                manual.focus();await wait(70)
                if(manual.options.length!==4)throw Error('options')
                const setProject=async value=>{
                  manual.value=value;manual.dispatchEvent(new Event('change',{bubbles:true}));await wait(90)
                }
                await setProject('安徽建筑大学')
                if($('.plan-missing'))throw Error('manual matching')
                const box=manual.closest('article').querySelector('input')
                box.click();await wait(80)
                if(!$('.plan-missing'))throw Error('missing after uncheck')
                box.click();await wait(60)
                await setProject('')
                $('.plan footer button.solid').click();await wait(180)
                if(order()!=='示例教育公司发票.docx,01-安工大物业服务费（盖章版）.xlsx,合肥工业大学回单.jpg,未分类.docx') throw Error('apply '+order())
                await undo()
                await probe('queue')
              }catch(e){await probe(String(e)+' '+document.body.innerText.slice(0,750))}
            })()"#).unwrap();
            wait(3000);
            let k=tauri::WebviewWindowBuilder::new(&app,"knowledge",tauri::WebviewUrl::App("knowledge.html".into())).inner_size(980.,680.).build().unwrap();
            wait(1600);
            k.eval(r#"(()=>{
              const all=document.querySelectorAll('.biz-pair')
              const ok=all.length===1 && all[0].innerText.includes('安徽工业大学') && all[0].innerText.includes('示例教育公司')
              window.__TAURI_INTERNALS__.invoke("probe",{result:ok?'lookup':'lookup failed '+document.body.innerText.slice(0,500)})
            })()"#).unwrap();
        });
        Ok(())
    }).build(ctx).unwrap();
    assert_eq!(app.run_return(|_, _| {}), 0);
    assert_eq!(PASSED.load(Ordering::SeqCst), 2);
}
