// Windows 原生剪贴板操作：CF_HDROP 文件检测、粘贴模拟、截图触发

use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::UI::Shell::DragQueryFileW;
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

pub fn clipboard_sequence_number() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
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

        let mut files = Vec::new();
        // Let Shell parse DROPFILES. Walking its double-NUL list by hand read
        // beyond the last filename and turned unrelated memory into records.
        let count = DragQueryFileW(handle, u32::MAX, std::ptr::null_mut(), 0);
        if count > 1000 {
            CloseClipboard();
            return None;
        }
        for index in 0..count {
            let len = DragQueryFileW(handle, index, std::ptr::null_mut(), 0);
            if len == 0 || len > 32_767 { continue; }
            let mut buffer = vec![0u16; len as usize + 1];
            let written = DragQueryFileW(handle, index, buffer.as_mut_ptr(), buffer.len() as u32);
            if written == 0 { continue; }
            let path = String::from_utf16_lossy(&buffer[..written as usize]);
            if valid_clipboard_file_path(&path) { files.push(build_file_info(&path)); }
        }
        CloseClipboard();

        if files.is_empty() {
            None
        } else {
            Some(files)
        }
    }
}

fn valid_clipboard_file_path(path: &str) -> bool {
    path.len() >= 3 && path.len() <= 32_767 && !path.chars().any(char::is_control)
        && (path.as_bytes().get(1) == Some(&b':') && path.as_bytes().get(2) == Some(&b'\\')
            || path.starts_with("\\\\"))
}

#[cfg(test)]
mod clipboard_file_tests {
    use super::valid_clipboard_file_path;
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows_sys::Win32::UI::Shell::DragQueryFileW;

    #[test]
    fn rejects_memory_fragments_and_keeps_real_windows_paths() {
        assert!(valid_clipboard_file_path("C:\\工作\\报表.xlsx"));
        assert!(valid_clipboard_file_path("\\\\server\\share\\报表.xlsx"));
        for fragment in ["`", "\t", "abc", "C:\\bad\nname"] {
            assert!(!valid_clipboard_file_path(fragment));
        }
    }

    #[test]
    fn shell_stops_at_exact_file_count_in_double_nul_drop_list() {
        let mut utf16: Vec<u16> = "C:\\工作\\一.xlsx\0D:\\报表\\二.xls\0\0".encode_utf16().collect();
        let size = 20 + utf16.len() * 2;
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, size);
            assert!(!memory.is_null());
            let bytes = GlobalLock(memory) as *mut u8;
            assert!(!bytes.is_null());
            std::ptr::write_unaligned(bytes as *mut u32, 20);
            std::ptr::write_unaligned(bytes.add(16) as *mut i32, 1);
            std::ptr::copy_nonoverlapping(utf16.as_mut_ptr() as *const u8, bytes.add(20), utf16.len() * 2);
            GlobalUnlock(memory);
            assert_eq!(DragQueryFileW(memory, u32::MAX, std::ptr::null_mut(), 0), 2);
            assert_eq!(DragQueryFileW(memory, 2, std::ptr::null_mut(), 0), 0);
            GlobalFree(memory);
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

pub fn wait_for_screenshot_keys_released() {
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(3) {
        let down = unsafe {
            [0x11, 0x10, 0x12].iter().any(|&key| GetAsyncKeyState(key) as u16 & 0x8000 != 0)
        };
        if !down { return; }
        std::thread::sleep(std::time::Duration::from_millis(10));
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
