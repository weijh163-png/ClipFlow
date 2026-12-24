#![cfg(all(windows, feature = "custom-protocol"))]
use app_lib::{clipboard_image, notes};
use tauri::{AppHandle, Manager};

// Only sample the purpose-built solid test background and the synthetic image.
fn sample(x: i32, y: i32) -> [u8; 3] {
    use windows_sys::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        let color = GetPixel(dc, x, y);
        ReleaseDC(std::ptr::null_mut(), dc);
        [color as u8, (color >> 8) as u8, (color >> 16) as u8]
    }
}

#[test]
#[ignore = "opens synthetic desktop windows using a separate app identifier"]
fn note_and_viewer() {
    static VERIFIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    #[tauri::command]
    fn probe(app: AppHandle, result: String) {
        println!("UI check {result}");
        VERIFIED.store(result == "ok", std::sync::atomic::Ordering::SeqCst);
        if result != "ok" {
            app.exit(2)
        }
    }
    let mut ctx = tauri::generate_context!();
    ctx.config_mut().app.windows.clear();
    ctx.config_mut().identifier = "com.xiaomishu.note-clipboard-ui-test".into();
    let app=tauri::Builder::default().any_thread()
        .manage(notes::HoverState::default()).manage(notes::PrivacyState::default())
        .invoke_handler(tauri::generate_handler![probe,notes::notes_get,notes::notes_update,notes::notes_close_window,
        notes::notes_apply_opacity,notes::notes_task_links,notes::notes_privacy_status,notes::notes_save_geometry,
        clipboard_image::image_viewer_open,clipboard_image::image_viewer_take])
        .setup(|app|{
            let app=app.handle().clone();
            let watchdog=app.clone();
            std::thread::spawn(move||{std::thread::sleep(std::time::Duration::from_secs(30));watchdog.exit(4)});
            std::thread::spawn(move||{
                let wait=|ms|std::thread::sleep(std::time::Duration::from_millis(ms));
                let db=notes::open_db(&app).unwrap();
                assert!(app.path().app_data_dir().unwrap().ends_with("com.xiaomishu.note-clipboard-ui-test"));
                db.execute("INSERT OR REPLACE INTO sticky_notes(id,title,content,created_at,updated_at) VALUES('fixture','测试','甲中间乙',1,1)",[]).unwrap();
                let img=arboard::ImageData{width:2400,height:1350,bytes:std::borrow::Cow::Owned([0,98,211,255].repeat(2400*1350))};
                assert!(clipboard_image::record(&app,&img));
                let id:String=db.query_row("SELECT id FROM clipboard_items ORDER BY timestamp DESC LIMIT 1",[],|row|row.get(0)).unwrap();
                let owner=tauri::WebviewWindowBuilder::new(&app,"test-owner",tauri::WebviewUrl::App("image-viewer.html".into())).decorations(false).visible(false).build().unwrap();
                let note=tauri::WebviewWindowBuilder::new(&app,"note-fixture",tauri::WebviewUrl::App("note.html?id=fixture".into()))
                    .decorations(false).inner_size(300.,210.).build().unwrap();
                wait(1700);
                note.eval(r#"(async()=>{
                  const invoke=window.__TAURI_INTERNALS__.invoke
                  const wait=ms=>new Promise(r=>setTimeout(r,ms))
                  const $=q=>document.querySelector(q)
                  try {
                    let copied=""
                    Object.defineProperty(navigator,"clipboard",{value:{
                      writeText:async t=>{copied=t},
                      read:async()=>[{types:["text/plain"],getType:async()=>new Blob(["一\r\n二"])}]
                    }})
                    $(".note-block").click()
                    await wait(60)
                    const t=$("textarea")
                    t.setSelectionRange(1,3)
                    const menu=async()=>{
                      t.dispatchEvent(new MouseEvent("contextmenu",{bubbles:true,clientX:innerWidth-1,clientY:innerHeight-1}))
                      await wait(80)
                      const m=$(".note-menu")
                      const b=m.getBoundingClientRect()
                      if(b.left<0||b.top<0||b.right>innerWidth||b.bottom>innerHeight||m.scrollWidth>m.clientWidth)throw Error("menu clipped "+JSON.stringify(b))
                    }
                    await menu()
                    $(".note-menu-tools button").click()
                    await wait(80)
                    if(copied!=="中间")throw Error("copy "+copied)
                    await menu()
                    $(".note-menu-tools button:nth-child(3)").click()
                    await wait(350)
                    const n=await invoke("notes_get",{id:"fixture"})
                    if(n.content!=="甲一\n二乙")throw Error("paste "+n.content)
                    const ed=$("textarea")
                    if(ed.selectionStart!==1)throw Error("caret")
                    ed.setSelectionRange(1,1)
                    const dt=new DataTransfer()
                    dt.setData("text/plain","三\n四")
                    ed.dispatchEvent(new ClipboardEvent("paste",{clipboardData:dt,bubbles:true,cancelable:true}))
                    await wait(120)
                    const last=$("textarea")
                    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,"value").set.call(last,"四五乙")
                    last.dispatchEvent(new Event("input",{bubbles:true}))
                    await wait(10)
                    const canvas=document.createElement("canvas")
                    canvas.width=1501;canvas.height=73
                    const data=new DataTransfer()
                    data.items.add(new File([await new Promise(r=>canvas.toBlob(r))],"test.png",{type:"image/png"}))
                    last.setSelectionRange(3,3)
                    last.dispatchEvent(new ClipboardEvent("paste",{clipboardData:data,bubbles:true,cancelable:true}))
                    $('button[aria-label="收起便签"]').click()
                  } catch(e){await invoke("probe",{result:String(e)+" "+document.body.innerText})}
                })()"#).unwrap();
                wait(2300);
                let saved:String=db.query_row("SELECT content FROM sticky_notes WHERE id='fixture'",[],|r|r.get(0)).unwrap();
                use base64::Engine;
                let encoded = saved.split_once("base64,").unwrap().1.split(')').next().unwrap();
                let data = base64::engine::general_purpose::STANDARD.decode(encoded).unwrap();
                let original = image::load_from_memory(&data).unwrap();
                assert_eq!((original.width(), original.height()), (1501, 73));
                if !saved.starts_with("甲一\n二三\n四五乙\n![粘贴的图片](data:image/png;base64,")||app.get_webview_window("note-fixture").is_some(){
                    println!("close failed {saved}");app.exit(3);return;
                }
                println!("UI check small menu, copy, paste, caret, close persisted");
                owner.set_fullscreen(true).unwrap();
                
                owner.show().unwrap();
                owner.set_focus().unwrap();
                wait(390);
                owner.eval("document.body.replaceChildren();document.body.style.background='#258e68';document.documentElement.style.background='#258e68'").unwrap();
                wait(650);
                let point=owner.inner_position().unwrap();
                let size=owner.inner_size().unwrap();
                let x=point.x+size.width as i32/2;
                let y=point.y+size.height as i32/2;
                let edge=point.y+9;
                let margin=point.x+size.width as i32/4;
                let backing=sample(margin,edge);
                let near=|a:[u8;3],b:[u8;3]|a.into_iter().zip(b).all(|(v,w)|v.abs_diff(w)<=6);
                if !near(backing,[37,142,104]) {println!("test background unavailable {backing:?} {point:?} {size:?} side {:?}, center {:?}",sample(point.x+8,y),sample(x,y));app.exit(8);return}
                tauri::async_runtime::block_on(clipboard_image::image_viewer_open(app.clone(),owner.clone(),Some(id.clone()),None)).unwrap();
                wait(1800);
                let viewer=app.webview_windows().into_iter().find(|(k,_)|k.starts_with("image-viewer-")).unwrap().1;
                if !viewer.is_fullscreen().unwrap(){app.exit(6);return}
                viewer.eval("document.querySelector('.modes button').click()").unwrap();
                wait(380);
                if !near(sample(margin,edge),backing)||!near(sample(x,y),[0,98,211]){
                    println!("transparent margin or original image failed {:?} {:?}",sample(margin,edge),sample(x,y));app.exit(9);return
                }
                owner.eval("document.body.style.background='#bd701a';document.documentElement.style.background='#bd701a'").unwrap();
                wait(400);
                if !near(sample(margin,edge),[189,112,26])||!near(sample(x,y),[0,98,211]){
                    println!("live background change failed {:?} {:?}",sample(margin,edge),sample(x,y));app.exit(10);return
                }
                println!("UI check transparent window, two live background colors and opaque original");
                viewer.eval(r#"(async()=>{
                  const invoke=window.__TAURI_INTERNALS__.invoke
                  const $=q=>document.querySelector(q)
                  try{
                    const img=$("img")
                    if(!img||img.naturalWidth!==2400||img.naturalHeight!==1350)throw Error("original")
                    const key=async key=>{
                      window.dispatchEvent(new KeyboardEvent("keydown",{key}))
                      await new Promise(r=>setTimeout(r,50))
                    }
                    for(const mode of ["1","2","0"]){
                      await key("b")
                      if($("main").dataset.mode!==mode||localStorage.getItem("image-viewer.background")!==mode)throw Error("mode "+mode)
                    }
                    await key("h")
                    if($("nav")||!$(".restore"))throw Error("hide")
                    await key("h")
                    if(!$("nav")||$(".restore"))throw Error("show")
                    window.dispatchEvent(new KeyboardEvent("keydown",{key:"1"}))
                    await new Promise(r=>setTimeout(r,120))
                    if(Math.abs(img.width*devicePixelRatio-2400)>2)throw Error("1:1")
                    $(".stage").dispatchEvent(new WheelEvent("wheel",{deltaY:-1,bubbles:true}))
                    await new Promise(r=>setTimeout(r,100))
                    if(img.width*devicePixelRatio<=2400)throw Error("zoom")
                    let result
                    Object.defineProperty(navigator,"clipboard",{value:{write:async items=>{
                      result=await createImageBitmap(await items[0].getType("image/png"))
                    }}})
                    $('button[title="Ctrl+C"]').click()
                    for(let i=0;!result&&i<30;i++)await new Promise(r=>setTimeout(r,30))
                    if(!result||result.width!==2400||result.height!==1350)throw Error("copy after zoom")
                    result.close()
                    await invoke("probe",{result:"ok"})
                    window.dispatchEvent(new KeyboardEvent("keydown",{key:"Escape"}))
                  }catch(e){await invoke("probe",{result:String(e)+" "+document.body.innerText})}
                })()"#).unwrap();
                wait(2600);
                db.execute("DELETE FROM clipboard_items WHERE id=?1",[id]).unwrap();
                app.exit(if app.get_webview_window(viewer.label()).is_none(){0}else{7});
            });
            Ok(())
        }).build(ctx).unwrap();
    assert_eq!(app.run_return(|_, _| {}), 0);
    assert!(VERIFIED.load(std::sync::atomic::Ordering::SeqCst))
}
