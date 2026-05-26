// Windows 原生剪贴板操作：CF_HDROP 文件检测、粘贴模拟、截图触发

use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::Win32::Foundation::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const WM_CLIPBOARDUPDATE: u32 = 0x031D;

// ─── 共享类型（跨平台编译） ──────────────────────

#[derive(Debug, Clone, serde::Serialize)]
pub struct FileInfo {
    pub path: String,
    pub name: String,
    pub extension: String,
    pub size: u64,
    pub is_dir: bool,
}

// ─── DROPFILES 结构（Win32 标准，不依赖 shell 头） ───

#[cfg(windows)]
#[repr(C)]
struct DropFiles {
    p_files: u32,
    pt_x: i32,
    pt_y: i32,
    f_nc: i32,
    f_wide: i32,
}

// ─── CF_HDROP 文件提取（仅 Windows） ──────────────

#[cfg(windows)]
pub fn get_clipboard_files() -> Option<Vec<FileInfo>> {
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }

        // CF_HDROP = 15
        let handle = GetClipboardData(15u32);
        if handle.is_null() {
            CloseClipboard();
            return None;
        }

        let gmem = GlobalLock(handle) as *const u8;
        if gmem.is_null() {
            CloseClipboard();
            return None;
        }

        let dropfiles = &*(gmem as *const DropFiles);
        let offset = dropfiles.p_files as usize;
        let f_wide = dropfiles.f_wide != 0;

        let file_list_ptr = gmem.add(offset);
        let mut files = Vec::new();
        let mut pos = 0usize;

        loop {
            if f_wide {
                let ptr = file_list_ptr.add(pos * 2) as *const u16;
                // 空终止符 → 结束
                if *ptr == 0 {
                    pos += 1;
                    if *file_list_ptr.add(pos * 2) as *const u16 == std::ptr::null()
                        || *((file_list_ptr.add(pos * 2)) as *const u16) == 0
                    {
                        break;
                    }
                    continue;
                }
                let start = pos;
                while *((file_list_ptr.add(pos * 2)) as *const u16) != 0 {
                    pos += 1;
                }
                let len = pos - start;
                let slice = std::slice::from_raw_parts(file_list_ptr.add(start * 2) as *const u16, len);
                if let Ok(path) = String::from_utf16(slice) {
                    if !path.is_empty() {
                        files.push(build_file_info(&path));
                    }
                }
                // skip the null we stopped at
                pos += 1;
            } else {
                let ptr = file_list_ptr.add(pos) as *const u8;
                if *ptr == 0 {
                    pos += 1;
                    if *file_list_ptr.add(pos) == 0 {
                        break;
                    }
                    continue;
                }
                let start = pos;
                while *file_list_ptr.add(pos) != 0 {
                    pos += 1;
                }
                let len = pos - start;
                let slice = std::slice::from_raw_parts(file_list_ptr.add(start), len);
                if let Ok(path) = String::from_utf8(slice.to_vec()) {
                    if !path.is_empty() {
                        files.push(build_file_info(&path));
                    }
                }
                pos += 1;
            }

            if pos > 65536 {
                break; // safety guard
            }
        }

        GlobalUnlock(handle);
        CloseClipboard();

        if files.is_empty() {
            None
        } else {
            Some(files)
        }
    }
}

fn build_file_info(path: &str) -> FileInfo {
    let (name, ext) = if let Some(pos) = path.rfind('\\') {
        let fname = &path[pos + 1..];
        let ext = if let Some(dot) = fname.rfind('.') {
            fname[dot..].to_string()
        } else {
            String::new()
        };
        (fname.to_string(), ext)
    } else {
        (path.to_string(), String::new())
    };

    let (size, is_dir) = match std::fs::metadata(path) {
        Ok(m) => {
            // 文件夹用 0 表示大小（由前端根据 is_dir 展示）
            (if m.is_dir() { 0 } else { m.len() }, m.is_dir())
        }
        Err(_) => (0, false),
    };

    FileInfo {
        path: path.to_string(),
        name,
        extension: ext,
        size,
        is_dir,
    }
}

// ─── Ctrl+V 粘贴模拟（仅 Windows） ───────────────

#[cfg(windows)]
pub fn simulate_paste() {
    unsafe {
        std::thread::sleep(std::time::Duration::from_millis(50));

        const VK_CTRL: u8 = 0x11;
        const VK_V: u8 = 0x56;

        keybd_event(VK_CTRL, 0, 0, 0);
        keybd_event(VK_V, 0, 0, 0);
        keybd_event(VK_V, 0, KEYEVENTF_KEYUP, 0);
        keybd_event(VK_CTRL, 0, KEYEVENTF_KEYUP, 0);
    }
}

// ─── Win+Shift+S 截图触发（仅 Windows） ──────────

#[cfg(windows)]
pub fn trigger_native_screenshot() {
    unsafe {
        const VK_LWIN: u8 = 0x5B;
        const VK_SHIFT: u8 = 0x10;
        const VK_S: u8 = 0x53;

        keybd_event(VK_LWIN, 0, 0, 0);
        keybd_event(VK_SHIFT, 0, 0, 0);
        keybd_event(VK_S, 0, 0, 0);
        keybd_event(VK_S, 0, KEYEVENTF_KEYUP, 0);
        keybd_event(VK_SHIFT, 0, KEYEVENTF_KEYUP, 0);
        keybd_event(VK_LWIN, 0, KEYEVENTF_KEYUP, 0);
    }
}

// ─── 事件驱动剪贴板监听 ──────────────────────────

pub fn start_clipboard_listener(flag: Arc<AtomicBool>) {
    std::thread::spawn(move || unsafe {
        let class_name = b"ClipListener\0".as_ptr() as *const u8;
        let wc = WNDCLASSA {
            style: 0,
            lpfnWndProc: Some(clipboard_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: std::mem::zeroed(),
            hIcon: std::mem::zeroed(),
            hCursor: std::mem::zeroed(),
            hbrBackground: std::mem::zeroed(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name,
        };
        RegisterClassA(&wc);
        let hwnd = CreateWindowExA(
            0, class_name, b"ClipListener\0".as_ptr() as *const u8, 0,
            0, 0, 0, 0, HWND_MESSAGE, std::mem::zeroed(), std::mem::zeroed(), std::ptr::null(),
        );
        if hwnd.is_null() { return; }
        AddClipboardFormatListener(hwnd);
        let mut msg = std::mem::zeroed();
        loop {
            let ret = GetMessageW(&mut msg, std::mem::zeroed(), 0, 0);
            if ret <= 0 { break; }
            if msg.message == WM_CLIPBOARDUPDATE {
                flag.store(true, Ordering::SeqCst);
            }
        }
        RemoveClipboardFormatListener(hwnd);
        DestroyWindow(hwnd);
    });
}

unsafe extern "system" fn clipboard_wndproc(
    hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM,
) -> LRESULT {
    DefWindowProcA(hwnd, msg, wp, lp)
}
