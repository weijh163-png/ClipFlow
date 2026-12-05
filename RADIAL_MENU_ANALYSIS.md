# Copy Creator 径向剪切板分析 → ClipFlow 移植方案

## 一、Copy Creator 核心架构分析

### 1. 径向菜单的完整数据流

```
用户 Ctrl+Alt+右键 → WH_MOUSE_LL 拦截
  → 定位 radial-menu 窗口到鼠标位置
  → emit("radial-menu-down", {x, y, theme})
  → 显示 radial-menu 窗口（300x420 透明悬浮窗）

鼠标移动 (50ms 节流)
  → WM_MOUSEMOVE → emit("radial-menu-move", {x, y})
  → 前端 document.elementFromPoint(cssX, cssY)
  → 高亮选中项

鼠标松开 (WM_RBUTTONUP)
  → emit("radial-menu-up")
  → 前端选中项 → invoke("paste_text/paste_image")
  → paste_with_defocus(): 隐藏radial窗口 → 恢复前台窗口 → enigo模拟Ctrl+V
```

### 2. 关键技术点

**Rust 后端 (`shortcut.rs`):**
- `WH_MOUSE_LL` 全局钩子拦截鼠标事件（非 Tauri 快捷键）
- `RADIAL_RIGHT_DOWN` 原子标志追踪右键按下状态
- `screen_to_css()` 做物理坐标→CSS坐标转换（DPI感知）
- `RADIAL_HWND` 记录浮窗句柄（排除在前台窗口追踪外）

**Rust 后端 (`paste.rs`):**
- `save_foreground_window()` 用 `GetForegroundWindow` 保存原前台窗口
- `AllowSetForegroundWindow(0xFFFFFFFF)` 突破焦点限制
- `GetAsyncKeyState` 等待用户松开 Ctrl/Alt（防按键冲突）
- `enigo` 模拟 Ctrl+V（比 keybd_event 更可靠）

**前端 (`RadialMenu/index.tsx`):**
- `document.elementFromPoint()` 做光标命中检测
- `data-radial-item-id` 属性标记可选中项
- `isRightDownRef` 防抖状态
- 失焦 1s 内忽略（防窗口初始化假焦点丢失）

## 二、ClipFlow 当前状态分析

### ClipFlow 已有的：

- ✅ `tauri-plugin-global-shortcut`（Tauri 快捷键插件）
- ✅ `clipboard_win.rs`（Windows 剪切板原生操作）
- ✅ `paste_snippet` 命令（文本写入剪切板）
- ✅ `enigo` 依赖已存在
- ✅ 透明窗口支持（主窗口）
- ✅ 事件系统（listen/emit）

### ClipFlow 缺失的（移植失败根因）：

1. **无 `WH_MOUSE_LL` 全局鼠标钩子** → 无法拦截 `Ctrl+Alt+右键` 组合
2. **无独立的 `radial-menu` 浮窗** → 需要新建 `WebviewWindow`
3. **无 `save_foreground_window` + `paste_with_defocus`** → 选中后无法自动粘贴到原前台窗口
4. **无 `radial-menu-move` 事件监听** → 前端无法追踪鼠标选择
5. **无 `UseHoverSwitch` 延迟切换机制** → 导航标签无进度条反馈

## 三、移植方案（具体修改清单）

### Step 1: 新建 `src-tauri/src/mouse_hook.rs`

实现 `WH_MOUSE_LL` 钩子：
- 拦截 `WM_RBUTTONDOWN` + `VK_CONTROL` + `VK_MENU` → 触发径向菜单
- 拦截 `WM_MOUSEMOVE` + `RADIAL_RIGHT_DOWN` → 发送 `radial-menu-move`（50ms 节流）
- 拦截 `WM_RBUTTONUP` → 发送 `radial-menu-up`

### Step 2: 新建 `src-tauri/src/focus_guard.rs`

实现 `save_foreground_window()` / `paste_with_defocus()`：
- `GetForegroundWindow` 保存原窗口句柄
- `AllowSetForegroundWindow(0xFFFFFFFF)` 突破焦点限制
- `SetForegroundWindow` 恢复原窗口
- `enigo` 模拟 Ctrl+V

### Step 3: 修改 `lib.rs`

```rust
// setup 中：
mod mouse_hook;
mod focus_guard;

// 创建 radial-menu 浮窗
WebviewWindowBuilder::new(app, "radial-menu", WebviewUrl::App("radial-menu.html".into()))
    .title("径向菜单").inner_size(300.0, 420.0)
    .decorations(false).transparent(true).always_on_top(true)
    .visible(false).skip_taskbar(true).resizable(false)
    .build()?;

// 安装鼠标钩子
mouse_hook::install_mouse_hook(app.handle());
```

### Step 4: 新建 `src/radial-menu.html` + `src/radial-menu.tsx`

前端径向菜单 UI（复用 Copy Creator 设计）

### Step 5: 修改 `vite.config.ts`

添加 `radial-menu` 入口

### Step 6: 修改 `tauri.conf.json`

添加 `radial-menu` 窗口配置

## 四、关键依赖（Cargo.toml 新增）

```toml
enigo = "0.2"          # 模拟键盘输入（已存在）
uuid = { version = "1", features = ["v4"] }  # 临时文件名（已存在）
```

## 五、风险点

1. **WH_MOUSE_LL 性能**：每个鼠标事件都经过钩子，需确保 handler 不阻塞
2. **DPI 缩放**：`screen_to_css` 需正确处理 150%/200% 缩放
3. **enigo 键冲突**：需等待用户松开 Ctrl/Alt 再模拟，否则会触发冲突
4. **窗口 z-order**：radial-menu 必须 `always_on_top(true)` 且独立于主窗口
