//! Session-only screenshot line. Originals stay in memory; cards receive thumbnails.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    io::Cursor,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex, OnceLock,
    },
};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

const LINE: &str = "shot-line";
const LIMIT: usize = 100;
const CAP: usize = 96 * 1024 * 1024;
static BOARD: OnceLock<Mutex<Board>> = OnceLock::new();
static PRIVATE: AtomicBool = AtomicBool::new(false);
static SELF_COPY: AtomicU32 = AtomicU32::new(0);

#[derive(Default)]
struct Board {
    cards: VecDeque<Card>,
    editing: std::collections::HashSet<String>,
    text: bool,
    images: bool,
}
#[derive(Clone, Serialize)]
struct Card {
    id: String,
    title: String,
    text: String,
    preview: String,
    recognized: Option<String>,
    time: String,
    width: u32,
    height: u32,
    #[serde(skip)]
    png: Arc<Vec<u8>>,
    #[serde(skip)]
    original: Option<Arc<Vec<u8>>>,
}

impl Card {
    fn bytes(&self) -> usize {
        self.png.len() + self.original.as_ref().map_or(0, |v| v.len())
    }
    fn paper(text: String) -> Self {
        let title = text
            .lines()
            .next()
            .unwrap_or("截图")
            .chars()
            .take(50)
            .collect();
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            title,
            text,
            time: chrono::Local::now().format("%H:%M").to_string(),
            preview: String::new(),
            recognized: None,
            png: Arc::default(),
            original: None,
            width: 0,
            height: 0,
        }
    }
    fn image(png: Vec<u8>) -> Result<Self, String> {
        if png.len() > 40 * 1024 * 1024 {
            return Err("单张挂图不能超过 40 MB".into());
        }
        let mut reader =
            image::ImageReader::with_format(Cursor::new(&png), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(160 * 1024 * 1024);
        limits.max_image_width = Some(16000);
        limits.max_image_height = Some(16000);
        reader.limits(limits);
        let image = reader.decode().map_err(err)?;
        let mut thumb = Cursor::new(Vec::new());
        image
            .thumbnail(360, 240)
            .write_to(&mut thumb, image::ImageFormat::Png)
            .map_err(err)?;
        Ok(Self {
            width: image.width(),
            height: image.height(),
            preview: format!(
                "data:image/png;base64,{}",
                STANDARD.encode(thumb.into_inner())
            ),
            png: Arc::new(png),
            ..Self::paper(String::new())
        })
    }
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn board() -> std::sync::MutexGuard<'static, Board> {
    BOARD
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
fn card(id: &str) -> Result<Card, String> {
    board()
        .cards
        .iter()
        .find(|c| c.id == id)
        .cloned()
        .ok_or_else(|| "这张卡片已移除".into())
}
fn label(id: &str) -> String {
    format!("shot-pin-{id}")
}
fn notify(app: &AppHandle, reveal: bool) {
    let _ = app.emit_to(LINE, "shot-change", reveal);
}
fn private() -> bool {
    PRIVATE.load(Ordering::Relaxed)
}
pub fn copied() {
    #[cfg(windows)]
    SELF_COPY.store(
        crate::clipboard_win::clipboard_sequence_number(),
        Ordering::Relaxed,
    );
}

static HIDDEN: AtomicBool = AtomicBool::new(false);
static CAPTURING: AtomicU32 = AtomicU32::new(0);
static MANUAL: AtomicBool = AtomicBool::new(false);
static CREATING: Mutex<()> = Mutex::new(());

fn is_surface(name: &str) -> bool {
    name == LINE || name.starts_with("shot-pin-")
}
fn suppressed(name: &str) -> bool {
    private()
        || CAPTURING.load(Ordering::Acquire) != 0
        || (name == LINE && HIDDEN.load(Ordering::Acquire))
}
#[derive(serde::Deserialize)]
struct Layout {
    width: f64,
    height: f64,
    areas: Vec<[f64; 5]>,
    // Horizontal hinge, vertical hinge, width, height, scaled cosine and sine.
    #[serde(default)]
    cards: Vec<[f64; 6]>,
    rope: bool,
    avoid: bool,
}
#[cfg(windows)]
mod desktop;
#[cfg(not(windows))]
mod desktop {
    use super::*;
    pub(super) fn hide(w: &WebviewWindow) {
        let _ = w.hide();
    }
    pub(super) fn refresh(app: &AppHandle) {
        for (name, w) in app.webview_windows() {
            if !is_surface(&name) {
                continue;
            }
            if suppressed(&name) {
                hide(&w)
            } else {
                let _ = w.show();
            }
        }
    }
    pub(super) fn init(w: &WebviewWindow) {
        refresh(w.app_handle())
    }
    pub(super) fn input(w: &WebviewWindow, on: bool) -> Result<(), String> {
        w.set_focusable(on).map_err(err)?;
        if on {
            w.set_focus().map_err(err)?
        }
        Ok(())
    }
    pub(super) fn layout(w: &WebviewWindow, l: Layout) -> Result<(), String> {
        let m = w.current_monitor().map_err(err)?.ok_or("未找到显示器")?;
        position(w, &m, l.width, l.height)?;
        refresh(w.app_handle());
        Ok(())
    }
}
async fn on_desktop(
    w: &WebviewWindow,
    task: impl FnOnce(&WebviewWindow) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let window = w.clone();
    w.run_on_main_thread(move || {
        let _ = tx.send(task(&window));
    })
    .map_err(err)?;
    rx.await.map_err(err)?
}
fn hide_all(app: &AppHandle) {
    for (name, w) in app.webview_windows() {
        if is_surface(&name) {
            desktop::hide(&w)
        }
    }
}
pub fn privacy(app: &AppHandle, hide: bool) {
    PRIVATE.store(hide, Ordering::Release);
    if hide {
        hide_all(app);
    }
    desktop::refresh(app);
    if !hide {
        notify(app, false);
    }
}
pub(super) fn capture_done(app: &AppHandle, id: u32) {
    if CAPTURING
        .compare_exchange(id, 0, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        desktop::refresh(app)
    }
}
fn monitor(app: &AppHandle) -> Result<tauri::Monitor, String> {
    let pos = app.cursor_position().map_err(err)?;
    app.monitor_from_point(pos.x, pos.y)
        .map_err(err)?
        .or(app.primary_monitor().map_err(err)?)
        .ok_or("未找到显示器".into())
}
fn position(w: &WebviewWindow, m: &tauri::Monitor, width: f64, height: f64) -> Result<(), String> {
    let area = m.work_area();
    let width = ((width * m.scale_factor()).round() as u32).min(area.size.width);
    let height = ((height * m.scale_factor()).round() as u32).min(area.size.height);
    let x = area.position.x + ((area.size.width - width) / 2) as i32;
    w.set_size(PhysicalSize::new(width, height)).map_err(err)?;
    w.set_position(PhysicalPosition::new(x, area.position.y))
        .map_err(err)
}
#[cfg(windows)]
pub(super) fn without_line<T>(
    app: &AppHandle,
    id: u32,
    capture: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    CAPTURING.store(id, Ordering::Release);
    let visible = app
        .webview_windows()
        .into_iter()
        .any(|(k, w)| is_surface(&k) && w.is_visible().unwrap_or(false));
    if visible {
        hide_all(app);
        desktop::refresh(app);
        #[link(name = "dwmapi")]
        extern "system" {
            fn DwmFlush() -> i32;
        }
        unsafe {
            DwmFlush();
        }
    }
    let result = capture();
    if result.is_err() {
        capture_done(app, id);
    }
    // Until the screenshot editor closes, new cards and pins also stay hidden.
    result
}

pub(super) fn warm(app: &AppHandle) {
    if let Err(e) = show_line(app, false) {
        log::debug!("晾衣架初始化暂缓 {e}")
    }
}
fn show_line(app: &AppHandle, manual: bool) -> Result<(), String> {
    let _guard = CREATING.lock().unwrap_or_else(|e| e.into_inner());
    if private() && manual {
        return Err("便签隐私遮挡已开启".into());
    }
    if manual {
        HIDDEN.store(false, Ordering::Release);
        MANUAL.store(true, Ordering::Release);
    }
    if let Some(w) = app.get_webview_window(LINE) {
        if manual {
            let m = monitor(app)?;
            let size = w.outer_size().map_err(err)?;
            let a = m.work_area();
            w.set_position(PhysicalPosition::new(
                a.position.x + (a.size.width.saturating_sub(size.width) / 2) as i32,
                a.position.y,
            ))
            .map_err(err)?;
            desktop::refresh(app);
        }
        if manual {
            MANUAL.store(false, Ordering::Release);
        }
        notify(app, manual);
        return Ok(());
    }
    let m = monitor(app)?;
    let w = tauri::WebviewWindowBuilder::new(
        app,
        LINE,
        tauri::WebviewUrl::App("shot-line.html".into()),
    )
    .title("截图标注与晾衣架")
    .decorations(false)
    .shadow(false)
    .transparent(true)
    .inner_size(54., 16.)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .focusable(false)
    .focused(false)
    .visible(false)
    .build()
    .map_err(err)?;
    position(&w, &m, 54., 16.)?;
    desktop::init(&w);
    desktop::refresh(app);
    Ok(())
}
fn pin(app: &AppHandle, c: &Card, edit: bool) -> Result<(), String> {
    if private() {
        return Err("便签隐私遮挡已开启".into());
    }
    let name = label(&c.id);
    if let Some(w) = app.get_webview_window(&name) {
        desktop::refresh(app);
        if edit {
            w.emit("shot-edit", ()).map_err(err)?;
        }
        return Ok(());
    }
    let m = monitor(app)?;
    let a = m.work_area();
    let scale = m.scale_factor();
    let factor = (a.size.width as f64 * 0.75 / c.width.max(1) as f64)
        .min(a.size.height as f64 * 0.68 / c.height.max(1) as f64)
        .min(1.);
    let width = (factor * c.width as f64 / scale).max(340.);
    let height =
        (factor * c.height as f64 / scale + 48.).max(if c.width > 0 { 230. } else { 290. });
    let url = format!("shot-line.html?id={}&edit={edit}", c.id);
    let w = tauri::WebviewWindowBuilder::new(app, name, tauri::WebviewUrl::App(url.into()))
        .title("桌面贴图")
        .focused(false)
        .focusable(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .inner_size(width, height)
        .min_inner_size(320., 230.)
        .resizable(true)
        .build()
        .map_err(err)?;
    let offset = (app
        .webview_windows()
        .keys()
        .filter(|s| s.starts_with("shot-pin-"))
        .count()
        % 5) as i32
        * 18;
    let size = w.outer_size().map_err(err)?;
    w.set_position(PhysicalPosition::new(
        a.position.x + (a.size.width.saturating_sub(size.width) / 2) as i32 + offset,
        a.position.y + (a.size.height.saturating_sub(size.height) / 2) as i32 + offset,
    ))
    .map_err(err)?;
    desktop::init(&w);
    let a = app.clone();
    let key = c.id.clone();
    w.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            board().editing.remove(&key);
            notify(&a, false);
        }
    });
    notify(app, false);
    Ok(())
}

impl Board {
    fn replace_image(&mut self, id: &str, next: Card, restore: bool) -> Result<(), String> {
        let total = self.cards.iter().map(Card::bytes).sum::<usize>();
        let c = self
            .cards
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or("挂图已移除")?;
        if c.png.is_empty() || (next.width, next.height) != (c.width, c.height) {
            return Err("挂图尺寸不一致".into());
        }
        let original = if restore {
            None
        } else {
            Some(c.original.clone().unwrap_or_else(|| c.png.clone()))
        };
        if total - c.bytes() + next.png.len() + original.as_ref().map_or(0, |v| v.len()) > CAP {
            return Err("挂图空间不足，请先移除不需要的卡片".into());
        }
        c.original = original;
        c.png = next.png;
        c.preview = next.preview;
        c.recognized = None;
        Ok(())
    }

    fn push(&mut self, c: Card, pinned: &[String]) -> Result<Card, String> {
        if let Some(i) = self
            .cards
            .iter()
            .position(|old| old.text == c.text && old.png == c.png)
        {
            let old = self.cards.remove(i).unwrap();
            self.cards.push_front(old.clone());
            return Ok(old);
        }
        let mut total: usize = self.cards.iter().map(Card::bytes).sum::<usize>() + c.bytes();
        let mut remove = Vec::new();
        for (i, old) in self.cards.iter().enumerate().rev() {
            if self.cards.len() - remove.len() < LIMIT && total <= CAP {
                break;
            }
            if !pinned.contains(&label(&old.id)) {
                total -= old.bytes();
                remove.push(i);
            }
        }
        if total > CAP || self.cards.len() - remove.len() >= LIMIT {
            return Err("请先收起几张桌面贴图".into());
        }
        for i in remove {
            self.cards.remove(i);
        }
        self.cards.push_front(c.clone());
        Ok(c)
    }
}
fn hang(app: &AppHandle, c: Card, detached: bool) -> Result<(), String> {
    if private() {
        return Err("便签隐私遮挡已开启".into());
    }
    let pinned = app
        .webview_windows()
        .into_keys()
        .filter(|s| s.starts_with("shot-pin-"))
        .collect::<Vec<_>>();
    let c = board().push(c, &pinned)?;
    show_line(app, false)?;
    if detached {
        pin(app, &c, false)?;
    }
    Ok(())
}
pub fn add_png(app: &AppHandle, png: Vec<u8>, detached: bool) -> Result<(), String> {
    hang(app, Card::image(png)?, detached)
}
pub fn clipboard_text(app: &AppHandle, text: &str, seq: u32) {
    if !private() && board().text && seq != SELF_COPY.load(Ordering::Relaxed) && text.len() <= 65536
    {
        let _ = hang(app, Card::paper(text.into()), false);
    }
}
pub fn clipboard_image(app: &AppHandle, data: &arboard::ImageData, seq: u32) {
    if private()
        || !board().images
        || seq == SELF_COPY.load(Ordering::Relaxed)
        || data.bytes.len() > 64 * 1024 * 1024
    {
        return;
    }
    let mut buf = Cursor::new(Vec::new());
    if image::write_buffer_with_format(
        &mut buf,
        &data.bytes,
        data.width as u32,
        data.height as u32,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .is_ok()
    {
        let _ = add_png(app, buf.into_inner(), false);
    }
}

#[tauri::command]
pub async fn shot_hang(
    window: WebviewWindow,
    png_base64: String,
    detached: bool,
) -> Result<(), String> {
    if window.label() != "screenshot" && !window.label().starts_with("shot-pin-") {
        return Err("仅截图和贴图可用".into());
    }
    let app = window.app_handle();
    add_png(app, STANDARD.decode(png_base64).map_err(err)?, detached)?;
    if window.label() == "screenshot" {
        super::light_screenshot::close(app)
    }
    Ok(())
}

#[tauri::command]
pub async fn shot_line(
    window: WebviewWindow,
    action: String,
    id: Option<String>,
    text: Option<String>,
    enabled: Option<bool>,
) -> Result<Value, String> {
    let app = window.app_handle();
    let name = window.label();
    let id = id.unwrap_or_default();
    let text = text.unwrap_or_default();
    let yes = enabled.unwrap_or(false);
    if private()
        && !matches!(
            action.as_str(),
            "layout" | "input" | "hide" | "scene" | "editing"
        )
    {
        return Err("请先解除便签隐私遮挡".into());
    }
    if name == "screenshot" && action == "open" {
        show_line(app, true)?;
        super::light_screenshot::close(app);
        return Ok(Value::Null);
    }
    if name == "main" || name.starts_with("note-") {
        match action.as_str() {
            "open" => show_line(app, true)?,
            "paper" if !text.trim().is_empty() && text.len() <= 65536 => {
                hang(app, Card::paper(text), false)?
            }
            _ => return Err("请选择一段不超过 64 KB 的便签文字".into()),
        }
        return Ok(Value::Null);
    }
    if name != LINE
        && (name != label(&id)
            || !matches!(
                action.as_str(),
                "get"
                    | "input"
                    | "editing"
                    | "replace"
                    | "restore"
                    | "copy"
                    | "drag"
                    | "caption"
                    | "opacity"
                    | "ink-copy"
                    | "ocr"
            ))
    {
        return Err("当前窗口无权读取挂图".into());
    }
    match action.as_str() {
        "list" => {
            let state = board();
            return Ok(json!({"cards":state.cards,"text":state.text,"images":state.images}));
        }
        "scene" => {
            desktop::refresh(app);
            if MANUAL.swap(false, Ordering::AcqRel) {
                notify(app, true);
            }
        }
        "editing" if name == label(&id) => {
            let changed = if yes {
                board().editing.insert(id)
            } else {
                board().editing.remove(&id)
            };
            if changed {
                notify(app, false);
            }
        }
        "unpin" => {
            if let Some(w) = app.get_webview_window(&label(&id)) {
                w.close().map_err(err)?
            }
        }
        "page" => {
            #[derive(serde::Deserialize)]
            struct Request {
                query: String,
                page: usize,
                count: usize,
            }
            let q: Request = serde_json::from_str(&text).map_err(err)?;
            let norm = |s: &str| s.to_lowercase().split_whitespace().collect::<String>();
            let needle = norm(&q.query);
            let windows = (q.count > 0).then(|| app.webview_windows());
            let pinned = |c: &Card| {
                windows
                    .as_ref()
                    .is_some_and(|ws| ws.contains_key(&label(&c.id)))
            };
            let b = board();
            if q.count == 0 {
                return Ok(
                    json!({"cards":[],"text":b.text,"images":b.images,"total":b.cards.len(),
                    "matches":b.cards.len(),"page":0,"unseen":[],"editing":!b.editing.is_empty()}),
                );
            }
            let mut unseen = Vec::new();
            let mut found: Vec<_> = b
                .cards
                .iter()
                .filter(|c| {
                    if needle.is_empty() {
                        return true;
                    }
                    if c.width > 0 && c.recognized.is_none() {
                        unseen.push(&c.id)
                    }
                    [&c.title, &c.text, &c.time]
                        .iter()
                        .any(|s| norm(s).contains(&needle))
                        || c.recognized
                            .as_ref()
                            .is_some_and(|s| norm(s).contains(&needle))
                })
                .collect();
            found.sort_by_cached_key(|c| !pinned(c));
            let count = q.count.clamp(1, 4);
            let page = q.page.min(found.len().saturating_sub(1) / count);
            let cards=found.iter().skip(page*count).take(q.count.min(count)).map(|c|json!({
                "id":c.id,"title":c.title,"text":c.text.chars().take(240).collect::<String>(),
                "time":c.time,"preview":c.preview,"width":c.width,"height":c.height,"pinned":pinned(c)
            })).collect::<Vec<_>>();
            return Ok(
                json!({"cards":cards,"text":b.text,"images":b.images,"total":b.cards.len(),
                "matches":found.len(),"page":page,"unseen":unseen,"editing":!b.editing.is_empty()}),
            );
        }
        "input" => on_desktop(&window, move |w| desktop::input(w, yes)).await?,
        "layout" => {
            let shape: Layout = serde_json::from_str(&text).map_err(err)?;
            if !(20.0..=900.0).contains(&shape.width)
                || !(12.0..=600.0).contains(&shape.height)
                || shape.areas.is_empty()
                || shape.areas.len() > 24
                || shape.cards.len() > 4
                || shape.cards.iter().any(|&[x, y, w, h, a, b]| {
                    !(0.0..=shape.width).contains(&x)
                        || !(0.0..=shape.height).contains(&y)
                        || !(10.0..=200.0).contains(&w)
                        || !(10.0..=180.0).contains(&h)
                        || !(0.1..=2.0).contains(&a)
                        || b.abs() > 1.0
                })
                || shape
                    .areas
                    .iter()
                    .flatten()
                    .any(|n| !(-100.0..=1000.0).contains(n))
            {
                return Err("晾衣架尺寸无效".into());
            }
            on_desktop(&window, move |w| desktop::layout(w, shape)).await?;
        }
        "images" => board().images = yes,
        "text" => board().text = yes,
        "hide" => {
            HIDDEN.store(true, Ordering::Release);
            MANUAL.store(false, Ordering::Release);
            desktop::refresh(app);
        }
        "get" => {
            let c = card(&id)?;
            return Ok(
                json!({"card":c,"png":STANDARD.encode(&*c.png),"canRestore":c.original.is_some()}),
            );
        }
        "pin" | "edit" => pin(app, &card(&id)?, action == "edit")?,
        "ocr" => {
            let c = card(&id)?;
            if let Some(words) = c.recognized {
                return Ok(json!(words));
            }
            if c.png.is_empty() {
                return Ok(json!(c.text));
            }
            let source = c.png.clone();
            let words = tauri::async_runtime::spawn_blocking(move || recognize(&c.png))
                .await
                .map_err(err)??;
            if private() {
                return Err("请先解除便签隐私遮挡".into());
            }
            if let Some(item) = board().cards.iter_mut().find(|item| item.id == id) {
                if Arc::ptr_eq(&source, &item.png) {
                    item.recognized = Some(words.clone());
                }
            }
            return Ok(json!(words));
        }
        "replace" | "restore" if name == label(&id) => {
            let restore = action == "restore";
            let png = if restore {
                card(&id)?
                    .original
                    .ok_or("没有可还原的原图")?
                    .as_ref()
                    .clone()
            } else {
                STANDARD.decode(text).map_err(err)?
            };
            let next = tauri::async_runtime::spawn_blocking(move || Card::image(png))
                .await
                .map_err(err)??;
            if private() {
                return Err("请先解除便签隐私遮挡".into());
            }
            board().replace_image(&id, next, restore)?;
            notify(app, false);
        }
        "ink-copy" => super::light_screenshot::copy_png(&STANDARD.decode(text).map_err(err)?)?,
        "copy" => {
            let c = card(&id)?;
            if c.png.is_empty() {
                arboard::Clipboard::new()
                    .and_then(|mut cb| cb.set_text(c.text))
                    .map_err(err)?;
                copied();
            } else {
                super::light_screenshot::copy_png(&c.png)?;
            }
        }
        "drag" => drag(app, card(&id)?).await?,
        "opacity" => {
            super::notes::apply_window_opacity(window.clone(), if yes { 0.56 } else { 1.0 }).await?
        }
        "caption" => {
            if text.len() > 1024 {
                return Err("标题过长".into());
            }
            if let Some(c) = board().cards.iter_mut().find(|c| c.id == id) {
                c.title = text;
            }
            notify(app, false);
        }
        "remove" => {
            board().cards.retain(|c| c.id != id);
            if let Some(w) = app.get_webview_window(&label(&id)) {
                let _ = w.close();
            }
            notify(app, false);
        }
        _ => return Err("不支持的挂图操作".into()),
    }
    Ok(Value::Null)
}

#[cfg(windows)]
fn recognize(png: &[u8]) -> Result<String, String> {
    use windows::{
        Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
        Media::Ocr::OcrEngine,
        Storage::Streams::DataWriter,
        Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { RoUninitialize() }
        }
    }
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(err)?;
    let _apartment = Apartment;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|_| "Windows 未提供当前语言的文字识别，请检查语言包")?;
    let max = OcrEngine::MaxImageDimension().map_err(err)?.min(3400);
    let mut img = image::load_from_memory_with_format(png, image::ImageFormat::Png).map_err(err)?;
    if img.width().max(img.height()) > max {
        img = img.thumbnail(max, max);
    }
    let writer = DataWriter::new().map_err(err)?;
    writer.WriteBytes(img.to_luma8().as_raw()).map_err(err)?;
    let bytes = writer.DetachBuffer().map_err(err)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &bytes,
        BitmapPixelFormat::Gray8,
        img.width() as i32,
        img.height() as i32,
    )
    .map_err(err)?;
    let result = engine
        .RecognizeAsync(&bitmap)
        .map_err(err)?
        .join()
        .map_err(err)?;
    Ok(result.Text().map_err(err)?.to_string())
}
#[cfg(not(windows))]
fn recognize(_: &[u8]) -> Result<String, String> {
    Err("仅支持 Windows 文字识别".into())
}

#[cfg(windows)]
async fn drag(app: &AppHandle, c: Card) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows::core::Interface;
    use windows::Win32::System::Com::IDataObject;
    use windows_sys::Win32::UI::Shell::{
        ILCreateFromPathW, ILFindLastID, ILFree, SHCreateDataObject, SHDoDragDrop,
    };
    let temp = tempfile::Builder::new()
        .prefix("assistant-drop-")
        .tempdir()
        .map_err(err)?;
    let path = temp.path().join(if c.png.is_empty() {
        "便签.txt"
    } else {
        "截图.png"
    });
    std::fs::write(
        &path,
        if c.png.is_empty() {
            c.text.as_bytes()
        } else {
            &c.png[..]
        },
    )
    .map_err(err)?;
    let wide = |p: &std::path::Path| {
        p.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let (folder, file) = (wide(temp.path()), wide(&path));
    // Use only the cached thumbnail for the pointer. The file payload stays original.
    let preview = c
        .preview
        .strip_prefix("data:image/png;base64,")
        .and_then(|s| STANDARD.decode(s).ok())
        .and_then(|png| image::load_from_memory_with_format(&png, image::ImageFormat::Png).ok())
        .map(|img| img.thumbnail(128, 96).to_rgba8());
    let (send, recv) = tokio::sync::oneshot::channel();
    // The WebView thread is an OLE apartment. Hand the shell a file, never a caller-supplied path.
    app.run_on_main_thread(move || unsafe {
        let parent = ILCreateFromPathW(folder.as_ptr());
        let absolute = ILCreateFromPathW(file.as_ptr());
        let mut status = -1;
        if !parent.is_null() && !absolute.is_null() {
            let child = ILFindLastID(absolute) as *const _;
            let mut object = null_mut();
            let iid = windows_sys::core::GUID::from_u128(0x0000010e_0000_0000_c000_000000000046);
            status = SHCreateDataObject(parent, 1, &child, null_mut(), &iid, &mut object);
            if status >= 0 && !object.is_null() {
                let data = IDataObject::from_raw(object);
                if let Some(pixels) = preview {
                    desktop::attach_drag_image(&data, pixels);
                }
                let mut effect = 0;
                status = SHDoDragDrop(null_mut(), data.as_raw(), null_mut(), 1, &mut effect);
            }
        }
        if !parent.is_null() {
            ILFree(parent);
        }
        if !absolute.is_null() {
            ILFree(absolute);
        }
        let _ = send.send(status);
    })
    .map_err(err)?;
    if recv.await.map_err(err)? < 0 {
        return Err("拖出失败，请使用另存为".into());
    }
    // Some drop targets read just after the shell returns.
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        drop(temp);
    });
    Ok(())
}
#[cfg(not(windows))]
async fn drag(_: &AppHandle, _: Card) -> Result<(), String> {
    Err("当前系统不支持拖出".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicate_and_protect_desktop_cards() {
        let mut b = Board::default();
        let first = b.push(Card::paper("keep".into()), &[]).unwrap();
        let pins = [label(&first.id)];
        for i in 0..40 {
            b.push(Card::paper(i.to_string()), &pins).unwrap();
        }
        assert_eq!(b.cards.len(), LIMIT);
        assert_eq!(
            b.push(Card::paper("keep".into()), &pins).unwrap().id,
            first.id
        );
        assert_eq!(b.cards.len(), LIMIT);
        let pins = b.cards.iter().map(|c| label(&c.id)).collect::<Vec<_>>();
        assert!(b.push(Card::paper("overflow".into()), &pins).is_err());
        assert_eq!(b.cards.len(), LIMIT);
    }
    #[test]
    fn originals_stay_out_of_list() {
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::new(800, 400)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let c = Card::image(png.into_inner()).unwrap();
        assert_eq!((c.width, c.height), (800, 400));
        assert!(c.preview.starts_with("data:image/png;base64,"));
        assert!(json!(c).get("png").is_none());
        assert!(Card::image(vec![0; 120]).is_err());
    }
}
