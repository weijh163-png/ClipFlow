//! All HWND changes run on the owning Tauri thread. The WebView has a real
//! region, not a rectangular transparent input surface. No global mouse hook.
use super::*;
use std::{
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::*,
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const INPUT: *const u16 = windows_sys::w!("FinanceLineInput");
const ROPE: *const u16 = windows_sys::w!("FinanceLineRope");
const READY: *const u16 = windows_sys::w!("FinanceLineReady");
const VISIBLE_ROPE: *const u16 = windows_sys::w!("FinanceLineString");
static APP: OnceLock<AppHandle> = OnceLock::new();
static QUEUED: AtomicBool = AtomicBool::new(false);
static AVOID: AtomicBool = AtomicBool::new(true);

// Coalesce movement/resize bursts. Never call back into Tauri from a WinEvent hook.
fn schedule() {
    let Some(app) = APP.get() else { return };
    if QUEUED.swap(true, Ordering::AcqRel) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(65)).await;
        QUEUED.store(false, Ordering::Release);
        refresh(app);
    });
}
unsafe extern "system" fn scene_event(
    _: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    event: u32,
    hwnd: windows::Win32::Foundation::HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if event == EVENT_SYSTEM_FOREGROUND
        || (object == OBJID_WINDOW && child == 0 && hwnd.0 == GetForegroundWindow())
    {
        schedule()
    }
}
unsafe fn styles(hwnd: HWND, style: u32) -> u32 {
    let style = (style | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
    if GetPropW(hwnd, INPUT).is_null() {
        style | WS_EX_NOACTIVATE
    } else {
        style & !WS_EX_NOACTIVATE
    }
}
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE if GetPropW(hwnd, INPUT).is_null() => return MA_NOACTIVATE as isize,
        WM_STYLECHANGING if wp as i32 == GWL_EXSTYLE && lp != 0 => {
            let flags = &mut *(lp as *mut STYLESTRUCT);
            flags.styleNew = styles(hwnd, flags.styleNew);
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE | WM_EXITSIZEMOVE => schedule(),
        WM_NCDESTROY => {
            RemoveWindowSubclass(hwnd, Some(window_proc), id);
            for key in [INPUT, READY, ROPE, VISIBLE_ROPE] {
                RemovePropW(hwnd, key);
            }
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe fn install(hwnd: HWND) {
    if SetWindowSubclass(hwnd, Some(window_proc), 1, 0) == 0 {
        return;
    }
    let old = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let next = styles(hwnd, old);
    if next != old {
        SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
    }
}

pub(super) fn init(window: &WebviewWindow) {
    let w = window.clone();
    let _ = window.run_on_main_thread(move || unsafe {
        use windows::Win32::UI::Accessibility::SetWinEventHook;
        if APP.set(w.app_handle().clone()).is_ok() {
            for ev in [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_LOCATIONCHANGE] {
                SetWinEventHook(ev, ev, None, Some(scene_event), 0, 0, WINEVENT_OUTOFCONTEXT);
            }
        }
        if let Ok(h) = w.hwnd() {
            install(h.0);
            if w.label() != LINE {
                SetPropW(h.0, READY, h.0);
                update(&w);
            }
        }
    });
}

// Restore only while this exact window still owns the foreground. In
// particular, don't interrupt a switch to Excel while an input loses focus.
pub(super) fn input(w: &WebviewWindow, on: bool) -> Result<(), String> {
    let hwnd = w.hwnd().map_err(err)?.0;
    unsafe {
        if on {
            if suppressed(w.label()) || IsWindowVisible(hwnd) == 0 {
                return Err("窗口已隐藏".into());
            }
            if GetPropW(hwnd, INPUT).is_null() {
                let old = GetForegroundWindow();
                if SetPropW(hwnd, INPUT, if old.is_null() { hwnd } else { old }) == 0 {
                    return Err("无法启用输入".into());
                }
                w.set_focusable(true).map_err(err)?;
            }
            // One ordinary foreground request, only for a direct text action.
            if GetForegroundWindow() != hwnd && SetForegroundWindow(hwnd) == 0 {
                RemovePropW(hwnd, INPUT);
                let _ = w.set_focusable(false);
                return Err("系统暂未允许输入，请再次点击输入框".into());
            }
            let webview: &tauri::Webview = w.as_ref();
            webview.set_focus().map_err(err)?;
        } else {
            let old = RemovePropW(hwnd, INPUT);
            if !old.is_null() {
                w.set_focusable(false).map_err(err)?;
                if GetForegroundWindow() == hwnd
                    && old != hwnd
                    && IsWindowVisible(old) != 0
                    && IsIconic(old) == 0
                {
                    SetForegroundWindow(old);
                }
            }
        }
    }
    Ok(())
}
unsafe fn display(hwnd: HWND) -> Option<MONITORINFO> {
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    (GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) != 0)
        .then_some(info)
}
unsafe fn scene(hwnd: HWND, info: &MONITORINFO) -> (bool, bool) {
    let fg = GetForegroundWindow();
    if fg.is_null()
        || fg == hwnd
        || IsIconic(fg) != 0
        || MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST)
            != MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
    {
        return (false, false);
    }
    let mut name = [0u16; 64];
    let n = GetClassNameW(fg, name.as_mut_ptr(), 64);
    if matches!(
        String::from_utf16_lossy(&name[..n.max(0) as usize]).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    ) {
        return (false, false);
    }
    let mut r: RECT = zeroed();
    let m = &info.rcMonitor;
    let zoomed = IsZoomed(fg) != 0;
    let framed = GetWindowLongW(fg, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION;
    let full = GetWindowRect(fg, &mut r) != 0
        && r.left <= m.left
        && r.top <= m.top
        && r.right >= m.right
        && r.bottom >= m.bottom
        && !(zoomed && framed);
    (zoomed, full)
}

unsafe fn visible(hwnd: HWND, show: bool) {
    if !hwnd.is_null() && (IsWindowVisible(hwnd) != 0) != show {
        ShowWindow(hwnd, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}
pub(super) fn hide(w: &WebviewWindow) {
    if let Ok(h) = w.hwnd() {
        unsafe {
            visible(GetPropW(h.0, ROPE), false);
            // Keep Tao's visibility bit in sync. Capture may be running on a
            // worker: hide the HWND synchronously as well before DwmFlush.
            let _ = w.hide();
            visible(h.0, false);
        }
    }
}
unsafe fn update(w: &WebviewWindow) {
    let Ok(h) = w.hwnd() else { return };
    let hwnd = h.0;
    let Some(info) = display(hwnd) else { return };
    let (maximized, full) = scene(hwnd, &info);
    let blocked = suppressed(w.label()) || (full && AVOID.load(Ordering::Relaxed));
    let show = !blocked && !GetPropW(hwnd, READY).is_null();
    if blocked {
        let _ = input(w, false);
    }
    // Both builders use focused(false). Tao keeps MARKER_DONT_FOCUS and
    // shows these windows with SW_SHOWNOACTIVATE, even on subsequent reveals.
    if show != (IsWindowVisible(hwnd) != 0) {
        if show {
            let _ = w.show();
        } else {
            let _ = w.hide();
        }
    }
    if w.label() == LINE {
        visible(
            GetPropW(hwnd, ROPE),
            show && !GetPropW(hwnd, VISIBLE_ROPE).is_null(),
        );
        let a = info.rcWork;
        let scale = w.scale_factor().unwrap_or(1.).max(0.5);
        let _ = w.emit(
            "shot-scene",
            json!({"maximized":maximized,"blocked":blocked,
            "x":a.left,"y":a.top,"scale":scale,"width":((a.right-a.left) as f64/scale).floor(),
            "height":((a.bottom-a.top) as f64/scale).floor()}),
        );
    } else {
        // Only rescue completely off-screen pins after a monitor disappears.
        let mut r: RECT = zeroed();
        if GetWindowRect(hwnd, &mut r) != 0
            && MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL).is_null()
        {
            SetWindowPos(
                hwnd,
                null_mut(),
                info.rcWork.left,
                info.rcWork.top,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
            );
        }
    }
}
pub(super) fn refresh(app: &AppHandle) {
    let a = app.clone();
    let _ = app.run_on_main_thread(move || unsafe {
        for (name, w) in a.webview_windows() {
            if is_surface(&name) {
                update(&w);
            }
        }
    });
}

// SetWindowRgn clips paint as well as hit testing. Draw the decorative string
// in one tiny owned, layered STATIC window, click-through even across processes.
// The owner destroys it. No additional browser, polling or always-on overlay.
unsafe fn string(hwnd: HWND, left: i32, top: i32, width: i32, scale: f64, enabled: bool) {
    let mut rope = GetPropW(hwnd, ROPE);
    if !enabled {
        RemovePropW(hwnd, VISIBLE_ROPE);
        visible(rope, false);
        return;
    }
    if rope.is_null() {
        const SS_GRAYRECT: u32 = 5;
        rope = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            windows_sys::w!("STATIC"),
            null(),
            WS_POPUP | SS_GRAYRECT,
            0,
            0,
            1,
            1,
            hwnd,
            null_mut(),
            null_mut(),
            null(),
        );
        if rope.is_null() {
            return;
        }
        if SetPropW(hwnd, ROPE, rope) == 0 {
            DestroyWindow(rope);
            return;
        }
        SetLayeredWindowAttributes(rope, 0, 170, LWA_ALPHA);
    }
    let px = |n: f64| (n * scale).round() as i32;
    let width = width - 2 * px(9.);
    let mut points = Vec::with_capacity(66);
    for i in 0..66 {
        let t = (if i < 33 { i } else { 65 - i }) as f64 / 32.;
        points.push(POINT {
            x: (t * width as f64).round() as i32,
            y: px(68. * t * (1. - t)) + if i < 33 { 0 } else { px(1.5).max(1) },
        });
    }
    let r = CreatePolygonRgn(points.as_ptr(), points.len() as i32, WINDING);
    if r.is_null() {
        return;
    }
    if SetWindowRgn(rope, r, 1) == 0 {
        DeleteObject(r);
        return;
    }
    SetWindowPos(
        rope,
        null_mut(),
        left + px(9.),
        top + px(39.),
        width,
        px(21.),
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
    SetPropW(hwnd, VISIBLE_ROPE, hwnd);
}

// The native clip also controls hit testing. Use the same rounded silhouette as
// the painted card instead of an axis-aligned box around the swinging corners.
unsafe fn card_region([x, y, w, h, a, b]: [f64; 6], scale: f64) -> HRGN {
    let half = w / 2.;
    let mut points = [POINT { x: 0, y: 0 }; 16];
    const R: f64 = 6.;
    const ARC: [(f64, f64); 4] = [(0., -1.), (0.5, -0.8660254), (0.8660254, -0.5), (1., 0.)];
    for (i, (u, v)) in ARC.into_iter().enumerate() {
        let edges = [
            (half - R + R * u, R + R * v),
            (half - R - R * v, h - R + R * u),
            (-half + R - R * u, h - R - R * v),
            (-half + R + R * v, R - R * u),
        ];
        for (j, (dx, dy)) in edges.into_iter().enumerate() {
            points[j * 4 + i] = POINT {
                x: ((x + dx * a - dy * b) * scale).round() as i32,
                y: ((y + dx * b + dy * a) * scale).round() as i32,
            };
        }
    }
    CreatePolygonRgn(points.as_ptr(), points.len() as i32, WINDING)
}

pub(super) fn layout(w: &WebviewWindow, l: Layout) -> Result<(), String> {
    let hwnd = w.hwnd().map_err(err)?.0;
    let scale = w.scale_factor().map_err(err)?;
    let px = |n: f64| (n * scale).round() as i32;
    unsafe {
        let info = display(hwnd).ok_or("未找到显示器")?;
        let a = info.rcWork;
        let width = px(l.width).min(a.right - a.left);
        let height = px(l.height).min(a.bottom - a.top);
        let x = a.left + (a.right - a.left - width) / 2;
        let y = a.top;
        let region = CreateRectRgn(0, 0, 0, 0);
        if region.is_null() {
            return Err("无法创建晾衣架区域".into());
        }
        let controls = l
            .areas
            .into_iter()
            .map(|[left, top, right, bottom, radius]| {
                let d = px(radius * 2.);
                CreateRoundRectRgn(px(left), px(top), px(right) + 1, px(bottom) + 1, d, d)
            });
        let cards = l.cards.into_iter().map(|card| card_region(card, scale));
        for part in controls.chain(cards) {
            if part.is_null() || CombineRgn(region, region, part, RGN_OR) == 0 {
                if !part.is_null() {
                    DeleteObject(part);
                }
                DeleteObject(region);
                return Err("无法合并晾衣架区域".into());
            }
            DeleteObject(part);
        }
        // During a swing only the region changes. Avoid repeatedly resizing
        // WebView2, repainting the string, or generating foreground events.
        let mut old: RECT = zeroed();
        let moved = GetWindowRect(hwnd, &mut old) == 0
            || old.left != x
            || old.top != y
            || old.right - old.left != width;
        let resize = moved || old.bottom - old.top != height;
        if (resize
            && SetWindowPos(
                hwnd,
                null_mut(),
                x,
                y,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            ) == 0)
            || SetWindowRgn(hwnd, region, 1) == 0
        {
            DeleteObject(region);
            RemovePropW(hwnd, READY);
            hide(w);
            return Err("无法设置晾衣架区域".into());
        }
        let needs_string = moved || l.rope != (!GetPropW(hwnd, VISIBLE_ROPE).is_null());
        let changed = AVOID.swap(l.avoid, Ordering::Relaxed) != l.avoid;
        let first = GetPropW(hwnd, READY).is_null();
        if needs_string {
            string(hwnd, x, y, width, scale, l.rope);
        }
        if first {
            SetPropW(hwnd, READY, hwnd);
        }
        if first || needs_string || changed {
            update(w);
        }
        if changed {
            schedule();
        }
    }
    Ok(())
}

// Called on the existing OLE drag thread. Failure to attach a visual must
// never cancel an otherwise valid file drop.
pub(super) unsafe fn attach_drag_image(
    data: &windows::Win32::System::Com::IDataObject,
    mut pixels: image::RgbaImage,
) {
    use windows::Win32::{
        Foundation::{COLORREF, POINT as Offset, SIZE},
        Graphics::Gdi::HBITMAP as Bitmap,
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
        UI::Shell::{CLSID_DragDropHelper, IDragSourceHelper, SHDRAGIMAGE},
    };
    let Ok(helper) =
        CoCreateInstance::<_, IDragSourceHelper>(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER)
    else {
        return;
    };
    let cx = pixels.width() as i32;
    let cy = pixels.height() as i32;
    if cx == 0 || cy == 0 {
        return;
    }
    let mut info: BITMAPINFO = zeroed();
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = cx;
    info.bmiHeader.biHeight = -cy;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    let mut bits = null_mut();
    let bitmap = CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bitmap.is_null() {
        return;
    }
    if bits.is_null() {
        DeleteObject(bitmap);
        return;
    }
    // The helper expects straight-alpha BGRA and takes ownership of the bitmap.
    for p in pixels.pixels_mut() {
        p.0.swap(0, 2);
    }
    let bytes = pixels.as_raw();
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), bits.cast::<u8>(), bytes.len());
    let visual = SHDRAGIMAGE {
        sizeDragImage: SIZE { cx, cy },
        ptOffset: Offset {
            x: cx / 2,
            y: cy / 2,
        },
        hbmpDragImage: Bitmap(bitmap),
        crColorKey: COLORREF(u32::MAX),
    };
    let _ = helper.InitializeFromBitmap(&visual, data);
}
