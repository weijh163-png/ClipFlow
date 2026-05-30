# Copy Creator 快捷剪切板功能分析与 ClipFlow 移植方案

## 📊 一、Copy Creator 核心实现分析

### 1. 快捷剪切板功能的架构

Copy Creator 的"Ctrl+Alt+右键"快捷剪切板是一个**三层协作系统**：

```
Windows低级鼠标Hook (WH_MOUSE_LL)
    ↓ 捕获 Ctrl+Alt+右键组合
    ↓
Radial Menu 浮动窗口 (Tauri Window)
    ↓ 实时鼠标追踪 & 选项高亮
    ↓
Paste 执行 (模拟 Ctrl+V)
```

### 2. 关键代码模块分析

#### **2.1 全局鼠标 Hook（shortcut.rs）**

```rust
// 关键实现：安装系统级低级鼠标钩子
pub fn install_mouse_hook(app: &AppHandle) {
    let hook = unsafe {
        SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_callback), None, 0)
        // WH_MOUSE_LL = 14：低级鼠标钩子，优先级最高
    };
}

// 钩子回调函数处理三种事件
unsafe extern "system" fn mouse_hook_callback(...) {
    match msg {
        WM_RBUTTONDOWN => {  // 右键按下
            if ctrl && alt {
                // 1. 保存前景窗口
                crate::paste::save_foreground_window();
                
                // 2. 获取鼠标坐标 (sx, sy)
                let hook_struct = &*(l_param.0 as *const MSLLHOOKSTRUCT);
                
                // 3. 显示 Radial Menu 窗口
                window.set_position(sx - half_w, sy - top_off);
                window.show();
                
                // 4. 发送 "radial-menu-down" 事件到前端
                app.emit("radial-menu-down", RadialMenuDownPayload { ... });
                
                return LRESULT(1);  // 消费此事件
            }
        }
        
        WM_MOUSEMOVE => {  // 鼠标移动（油门控制 16ms）
            if RADIAL_RIGHT_DOWN {
                // 实时发送鼠标位置给前端
                app.emit("radial-menu-move", MousePos { x, y });
            }
        }
        
        WM_RBUTTONUP => {  // 右键释放
            if RADIAL_RIGHT_DOWN {
                app.emit("radial-menu-up", ());
                return LRESULT(1);
            }
        }
    }
}
```

**为什么用 WH_MOUSE_LL？**
- ✅ 低级钩子，在所有其他鼠标事件处理之前捕获
- ✅ 即使 Tauri 窗口不在前景也能工作
- ✅ 能正确处理 Ctrl+Alt+右键 组合
- ✅ 返回 `LRESULT(1)` 可以"消费"事件，阻止默认行为

#### **2.2 Radial Menu 前端交互**

```tsx
// 前端监听三个关键事件
listen('radial-menu-down', (event) => {
    // 1. 显示菜单
    // 2. 基于 event.payload.x/y 定位窗口
    // 3. 显示剪切板历史列表
})

listen('radial-menu-move', (event) => {
    // 实时追踪鼠标，高亮当前悬停项
    const hoveredIndex = calculateIndexFromXY(event.payload.x, event.payload.y);
    setSelected(hoveredIndex);
})

listen('radial-menu-up', () => {
    // 右键释放时：
    // 1. 调用 paste_text/paste_image (Rust IPC)
    // 2. 隐藏菜单
    // 3. 返回前景窗口焦点
})
```

#### **2.3 粘贴执行（paste.rs）**

```rust
#[tauri::command]
pub fn paste_text(app: AppHandle, text: String) -> Result<(), String> {
    // 1. 设置 PASTING 标志，防止剪切板监控重复记录
    if PASTING.swap(true, Ordering::SeqCst) {
        return Ok(());  // 已在粘贴中，跳过
    }
    
    // 2. 写入系统剪切板
    app.clipboard().write_text(text)?;
    
    // 3. 同步监控器缓存（重要！）
    crate::clipboard::sync_monitor_cache(&app);
    
    // 4. 异步执行粘贴模拟
    std::thread::spawn(move || {
        let _guard = PasteGuard;  // RAII 确保 PASTING 重置
        
        // 4.1 等待 Ctrl+Alt 释放（关键！）
        loop {
            let ctrl_up = unsafe { GetAsyncKeyState(VK_CONTROL) } & 0x8000 == 0;
            let alt_up = unsafe { GetAsyncKeyState(VK_MENU) } & 0x8000 == 0;
            if ctrl_up && alt_up {
                break;
            }
            if timeout {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        
        // 4.2 模拟 Ctrl+V 粘贴
        let mut enigo = Enigo::new(&Settings::default())?;
        enigo.key(Key::Control, Direction::Press)?;
        thread::sleep(Duration::from_millis(30));
        enigo.key(Key::V, Direction::Click)?;
        thread::sleep(Duration::from_millis(10));
        enigo.key(Key::Control, Direction::Release)?;
    });
    
    Ok(())
}
```

**为什么需要"等待 Ctrl+Alt 释放"？**
- 物理 Ctrl 键还在按下状态
- 如果立即发送 Ctrl+V，模拟的 Ctrl 释放可能与物理 Ctrl 释放竞速
- 目标应用可能只收到一个裸 'V' 而非 Ctrl+V

---

## 🔍 二、ClipFlow 当前实现的问题

你之前的实现（`clipboard_picker.rs`）存在以下关键缺陷：

### **问题 1：缺少系统级鼠标钩子** ❌

```rust
// 你的实现：在后台线程轮询按键
thread::spawn(move || {
    loop {
        thread::sleep(Duration::from_millis(50));
        
        // ❌ 问题：GetAsyncKeyState 只返回"按键状态"，不是"按键事件"
        let ctrl_pressed = unsafe { GetAsyncKeyState(VK_CONTROL as i32) & 0x8000 != 0 };
        let alt_pressed = unsafe { GetAsyncKeyState(VK_MENU as i32) & 0x8000 != 0 };
        let right_btn_pressed = unsafe { GetAsyncKeyState(VK_RBUTTON as i32) & 0x8000 != 0 };
        
        if ctrl_pressed && alt_pressed && right_btn_pressed {
            // 触发菜单
        }
    }
});
```

**为什么这样不行？**
- GetAsyncKeyState 返回的是**按键状态**，不是**按键事件**
- 50ms 的轮询周期太长，可能错过快速释放
- 无法正确处理右键的"按下"vs"释放"事件
- 可能在用户右键点击其他内容时误触发

### **问题 2：模拟粘贴时序错误** ❌

```rust
// 你的实现
pub fn simulate_paste() -> Result<(), String> {
    #[cfg(windows)]
    {
        let script = r#"
Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.SendKeys]::SendWait('^v')
"#;
        Command::new("powershell")
            .arg("-Command")
            .arg(script)
            .spawn()?;
        Ok(())
    }
}
```

**问题：**
- ❌ PowerShell 子进程启动延迟不确定（可能 100-500ms）
- ❌ `SendKeys::SendWait` 在高负载下不可靠
- ❌ 未等待物理 Ctrl+Alt 释放就发送 Ctrl+V
- ❌ 未保存/恢复前景窗口焦点
- ❌ 无法处理焦点窗口是 Tauri 窗口自己的情况

### **问题 3：缺少前景窗口管理** ❌

Copy Creator 在粘贴前显式保存前景窗口：

```rust
// Copy Creator 的做法 ✅
crate::paste::save_foreground_window();  // 保存前景窗口

// 粘贴时恢复焦点
unsafe {
    let last_hwnd = LAST_FOREGROUND_HWND.load(Ordering::SeqCst);
    SetForegroundWindow(HWND(last_hwnd));
}
```

你的实现没有这一步，粘贴可能粘到错误的窗口或 Tauri 自己的窗口。

### **问题 4：Tauri 事件系统版本问题** ❌

```rust
// 你的实现（试图改进）
clipboard_picker::init_clipboard_picker_hotkey(app)?;

// 但 clipboard_picker.rs 中的事件发送格式有问题：
let _ = app_handle.emit("show-clipboard-picker", MousePosition { x, y });
```

**问题：**
- ❌ 手动线程启动的事件发送可能在 Tauri 初始化前失败
- ❌ 未使用 Tauri 2.x 推荐的 `GlobalShortcut` 插件
- ❌ 没有正确处理线程生命周期和资源释放

---

## ✅ 三、完整修复方案

### **方案一：使用 Copy Creator 的成熟 Hook 方式（推荐）**

#### 步骤 1：更新 Cargo.toml

```toml
# 添加 Copy Creator 使用的依赖
[dependencies]
windows = { version = "0.58", features = [
    "Win32_UI_WindowsAndMessaging",
    "Win32_UI_Input_KeyboardAndMouse",
    "Win32_UI_Accessibility",
    "Win32_Foundation",
    "Win32_System_DataExchange",
] }
enigo = "0.1"  # 精确的键盘模拟
uuid = { version = "1.0", features = ["v4", "serde"] }
```

#### 步骤 2：完全替换 clipboard_picker.rs

