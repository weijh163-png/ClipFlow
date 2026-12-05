use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tauri::{Emitter, Manager};
use serde::Serialize;

#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

#[derive(Serialize, Clone, Debug)]
pub struct MousePosition {
    pub x: i32,
    pub y: i32,
}

/// 获取当前全局鼠标位置
fn get_global_cursor_pos() -> Option<(i32, i32)> {
    #[cfg(windows)]
    {
        unsafe {
            let mut pt = std::mem::MaybeUninit::uninit();
            if GetCursorPos(pt.as_mut_ptr()) != 0 {
                let pt = pt.assume_init();
                return Some((pt.x, pt.y));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        // macOS: 使用 cocoa 获取光标位置
        // 这里需要 cocoa crate，暂时返回 (0, 0)
        return Some((0, 0));
    }
    #[cfg(target_os = "linux")]
    {
        // Linux: 需要额外的库支持
        return Some((0, 0));
    }
    None
}

/// 设置系统剪切板文本
#[tauri::command]
pub fn set_clipboard_text(text: String) -> Result<(), String> {
    use arboard::Clipboard;
    let mut clipboard = Clipboard::new()
        .map_err(|e| format!("剪切板访问失败: {}", e))?;
    clipboard
        .set_text(text)
        .map_err(|e| format!("设置剪切板失败: {}", e))
}

/// 模拟粘贴快捷键 (Ctrl+V / Cmd+V)
#[tauri::command]
pub fn simulate_paste() -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::process::Command;
        // Windows: 使用 PowerShell 发送粘贴快捷键
        let script = r#"
Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.SendKeys]::SendWait('^v')
"#;
        Command::new("powershell")
            .arg("-Command")
            .arg(script)
            .spawn()
            .map_err(|e| format!("执行粘贴命令失败: {}", e))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        use std::process::Command;
        // macOS: 使用 osascript 发送 Command+V
        let script = r#"
tell application "System Events"
    keystroke "v" using command down
end tell
"#;
        Command::new("osascript")
            .arg("-e")
            .arg(script)
            .spawn()
            .map_err(|e| format!("执行粘贴命令失败: {}", e))?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        use std::process::Command;
        // Linux: 使用 xdotool
        Command::new("xdotool")
            .arg("key")
            .arg("ctrl+v")
            .spawn()
            .map_err(|e| format!("执行粘贴命令失败: {}", e))?;
        Ok(())
    }
}

/// 初始化全局热键监听 (Ctrl+Alt+右键)
pub fn init_clipboard_picker_hotkey(
    app: &mut tauri::App,
) -> Result<Arc<Mutex<bool>>, Box<dyn std::error::Error>> {
    let app_handle = app.handle().clone();
    let hotkey_enabled = Arc::new(Mutex::new(true));
    let hotkey_enabled_clone = hotkey_enabled.clone();

    // 启动后台线程监听鼠标右键 + Ctrl+Alt
    thread::spawn(move || {
        #[cfg(windows)]
        {
            use std::sync::{Arc, Mutex};
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_RBUTTON,
            };

            let mut last_emit_time = std::time::Instant::now();
            let debounce_duration = Duration::from_millis(500);

            loop {
                thread::sleep(Duration::from_millis(50));

                if !*hotkey_enabled_clone.lock().unwrap() {
                    continue;
                }

                // 检查 Ctrl + Alt + 右键
                let ctrl_pressed =
                    unsafe { GetAsyncKeyState(VK_CONTROL as i32) & 0x8000 != 0 };
                let alt_pressed = unsafe { GetAsyncKeyState(VK_MENU as i32) & 0x8000 != 0 };
                let right_btn_pressed =
                    unsafe { GetAsyncKeyState(VK_RBUTTON as i32) & 0x8000 != 0 };

                if ctrl_pressed && alt_pressed && right_btn_pressed {
                    // 防抖：避免快速重复触发
                    if last_emit_time.elapsed() < debounce_duration {
                        continue;
                    }
                    last_emit_time = std::time::Instant::now();

                    // 获取当前鼠标位置
                    if let Some((x, y)) = get_global_cursor_pos() {
                        let _ = app_handle.emit(
                            "show-clipboard-picker",
                            MousePosition { x, y },
                        );
                    }

                    // 等待按键释放
                    thread::sleep(Duration::from_millis(200));
                }
            }
        }

        #[cfg(target_os = "macos")]
        {
            // macOS: 需要使用 CGEventTap 或其他方式
            // 这里是一个简化的实现，需要额外的权限
            loop {
                thread::sleep(Duration::from_secs(1));
            }
        }

        #[cfg(target_os = "linux")]
        {
            // Linux: 需要使用 X11 或 Wayland 的事件系统
            loop {
                thread::sleep(Duration::from_secs(1));
            }
        }
    });

    Ok(hotkey_enabled)
}

/// 切换快捷键启用状态
#[tauri::command]
pub fn toggle_clipboard_picker_hotkey(
    enabled: bool,
    state: tauri::State<'_, Arc<Mutex<bool>>>,
) -> Result<(), String> {
    *state.lock().unwrap() = enabled;
    Ok(())
}

/// 获取快捷键启用状态
#[tauri::command]
pub fn get_clipboard_picker_hotkey_status(
    state: tauri::State<'_, Arc<Mutex<bool>>>,
) -> Result<bool, String> {
    Ok(*state.lock().unwrap())
}
