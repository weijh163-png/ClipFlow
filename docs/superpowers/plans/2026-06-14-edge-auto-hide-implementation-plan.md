# 主窗口靠边自动隐藏实施计划

## 目标

在不改变现有窗口创建、快捷键、托盘、剪贴板弹窗、径向菜单和业务界面的前提下，将主窗口靠边自动隐藏修复为 Rust 驱动的单一状态机，满足左、右、顶部停靠、多屏坐标、500ms 延迟隐藏、5px 触发条和拖离解除。

对应设计：

- `docs/superpowers/specs/2026-06-14-edge-auto-hide-design.md`

## 实施原则

- 只新增一个后端窗口管理模块，并对 `lib.rs` 做小范围接入。
- 删除未接入且依赖失效命令的前端 Hook，不新增第二套控制逻辑。
- 先测试纯坐标和状态转换，再接入真实窗口 API。
- 所有自动移动都通过 `internal_move` 防止被窗口移动事件误判。
- 使用完整 `tauri build` 生成生产版本，禁止用裸 `cargo build` 替换最终 EXE。

## 任务 1：建立几何模型和纯函数测试

**文件**

- 新增：`src-tauri/src/edge_auto_hide.rs`

**步骤**

1. 定义常量：

   ```rust
   const DOCK_THRESHOLD: i32 = 10;
   const UNDOCK_THRESHOLD: i32 = 20;
   const VISIBLE_STRIP: i32 = 5;
   const TRIGGER_TOLERANCE: i32 = 10;
   const HIDE_DELAY: Duration = Duration::from_millis(500);
   const POLL_INTERVAL: Duration = Duration::from_millis(50);
   ```

2. 定义不依赖 Tauri 的基础类型：

   ```rust
   enum DockEdge { Left, Right, Top }
   struct PhysicalRect { left: i32, top: i32, right: i32, bottom: i32 }
   struct WindowGeometry { position: PhysicalPosition<i32>, size: PhysicalSize<u32> }
   ```

3. 实现纯函数：

   - `select_monitor(window, monitors) -> Option<PhysicalRect>`
   - `nearest_edge(window, monitor) -> Option<(DockEdge, i32)>`
   - `should_undock(window, monitor) -> bool`
   - `visible_position(edge, window, monitor) -> PhysicalPosition<i32>`
   - `hidden_position(edge, window, monitor) -> PhysicalPosition<i32>`
   - `window_contains_cursor(window, cursor) -> bool`
   - `trigger_zone_contains_cursor(edge, visible_window, monitor, cursor) -> bool`

4. 显示器选择先按窗口中心点；中心点不在显示器内时按矩形重叠面积选最大者。

5. 添加单元测试：

   - 左、右、顶部最近边缘。
   - 10px 进入、11px 不进入。
   - 20px 滞回、21px 退出。
   - 主屏和负坐标副屏。
   - 5px 隐藏条坐标。
   - 左右触发区限制纵向范围，顶部限制横向范围。
   - 窗口超出显示器时完整显示位置会被夹紧。

6. 运行：

   ```powershell
   cargo test edge_auto_hide
   ```

**完成条件**

- 所有几何测试通过。
- 纯函数不访问全局状态、窗口或鼠标 API。

## 任务 2：实现 Rust 状态机与后台检测

**文件**

- 修改：`src-tauri/src/edge_auto_hide.rs`

**步骤**

1. 定义运行状态：

   ```rust
   enum EdgeMode {
       Detached,
       DockedVisible(DockEdge),
       HidePending { edge: DockEdge, deadline: Instant },
       DockedHidden(DockEdge),
       Showing(DockEdge),
       Hiding(DockEdge),
       Suspended,
   }
   ```

2. 定义 `EdgeAutoHideState`，保存：

   - 当前模式。
   - 暂停前模式。
   - 显示器矩形。
   - 完整显示位置。
   - 当前窗口尺寸。
   - 内部移动目标位置和短暂抑制期限。
   - 停止线程标志。
   - 上一次鼠标区域判断，仅用于限频日志。

3. 提供公开入口：

   ```rust
   pub fn start(app: AppHandle, state: Arc<Mutex<EdgeAutoHideState>>)
   pub fn handle_window_event(window: &WebviewWindow, event: &WindowEvent, state: &Arc<Mutex<EdgeAutoHideState>>)
   pub fn suspend(state: &Arc<Mutex<EdgeAutoHideState>>)
   pub fn resume(window: &WebviewWindow, state: &Arc<Mutex<EdgeAutoHideState>>)
   pub fn prepare_for_external_show(window: &WebviewWindow, state: &Arc<Mutex<EdgeAutoHideState>>)
   ```

4. Windows 使用 `GetCursorPos` 执行完整功能；其他平台保留可编译的空实现，不改变当前行为。

5. `Moved` 和 `Resized` 事件处理：

   - 仅处理 `main` 窗口。
   - `internal_move` 时忽略用户拖动判定。
   - 读取窗口位置、尺寸和可用显示器。
   - 进入阈值内时吸附并切换为 `DockedVisible`。
   - 当前已停靠且三边都超过退出阈值时切换为 `Detached`。
   - 尺寸变化时重新计算完整位置和隐藏位置。

6. 后台线程每 50ms：

   - 获取主窗口。
   - 检查 `is_visible` 和 `is_minimized`；不可见时保持 `Suspended`。
   - Windows 下使用 `GetCursorPos`，失败时跳过本轮。
   - `DockedVisible`：鼠标离开后进入 `HidePending`。
   - `HidePending`：鼠标返回则取消；到期则移动到隐藏位置。
   - `DockedHidden`：鼠标进入触发区则恢复完整位置。
   - `Showing/Hiding`：不触发新的转换。

7. 自动位置移动：

   - 加锁记录内部目标位置和短暂抑制期限。
   - 释放锁后调用 `window.set_position`，避免持锁调用窗口 API。
   - `Moved` 事件到达目标位置或仍处于抑制期限时，不执行用户拖动判定。
   - 成功后更新稳定状态，失败则清除目标并恢复前一稳定状态。

8. 日志只在状态变化时写入，统一前缀 `[edge-auto-hide]`。

9. 为状态转换补充测试：

   - 离开进入待隐藏。
   - 500ms 内返回取消隐藏。
   - 到期进入隐藏。
   - 隐藏时进入触发区进入显示。
   - `internal_move` 不触发解除停靠。
   - 暂停和恢复保留停靠方向。

10. 运行：

   ```powershell
   cargo test edge_auto_hide
   cargo check
   ```

**完成条件**

- 状态转换测试通过。
- 轮询线程不持锁调用 Tauri API。
- 不使用 focus/blur 判断鼠标离开。

## 任务 3：接入现有窗口生命周期和显隐入口

**文件**

- 修改：`src-tauri/src/lib.rs`
- 修改：`src/components/main-app.tsx`
- 删除：`src/hooks/use-edge-auto-hide.ts`

**步骤**

1. 在 `lib.rs` 声明模块：

   ```rust
   mod edge_auto_hide;
   ```

2. 在 Builder 中注册：

   ```rust
   .manage(Arc::new(Mutex::new(edge_auto_hide::EdgeAutoHideState::default())))
   ```

3. 在 `.setup` 获取主窗口后启动：

   ```rust
   edge_auto_hide::start(app.handle().clone(), edge_state.clone());
   ```

4. 扩展 `.on_window_event`：

   - 保留现有 `CloseRequested` 行为。
   - 对主窗口的 `Moved`、`Resized`、`ScaleFactorChanged` 调用 `handle_window_event`。
   - 不改其他窗口事件。

5. 修改 `set_main_window_visible`：

   - 整体隐藏前调用 `edge_auto_hide::suspend`。
   - 整体显示前调用 `prepare_for_external_show`，恢复完整停靠位置。
   - `show/unminimize/set_focus` 完成后调用 `resume`。
   - 保留现有 `MAIN_WINDOW_TOGGLING` 原子防重。

6. 修改 `main-app.tsx` 中 `useSmartHide` 回调：

   ```tsx
   onIdle: () => invoke("hide_main_window")
   onActive: () => invoke("show_main_window")
   ```

   同时删除不再使用的 `getCurrentWindow` 导入。这只移除前端直接 `window.hide/show` 的旁路，不改变“智能隐藏”的开关、延时或界面。

7. 托盘、`Alt+C`、单实例唤醒和智能隐藏统一通过现有 `show_main_window_impl`、`hide_main_window_impl`、`toggle_main_window_now`，不为贴边功能新增旁路。

8. `CloseRequested` 在隐藏主窗口前调用贴边模块的暂停入口，然后继续执行当前 `prevent_close + hide` 行为。

9. 删除 `src/hooks/use-edge-auto-hide.ts`。先用 `rg` 确认它仍无调用者：

   ```powershell
   rg -n "useEdgeAutoHide|use-edge-auto-hide" src
   ```

10. 检查无失效命令残留：

   ```powershell
   rg -n "set_edge_hidden" src src-tauri
   ```

11. 运行：

   ```powershell
   cargo test edge_auto_hide
   cargo check
   npm.cmd run build
   ```

**完成条件**

- 现有快捷键和托盘路径没有重复代码。
- 前端不再控制主窗口贴边位置。
- TypeScript 与 Rust 构建均通过。

## 任务 4：运行时验证和生产构建

**文件**

- 不新增业务文件。
- 仅在测试发现问题时回到前述模块做局部修复。

**步骤**

1. 启动开发版，按顺序测试：

   - 主屏左侧。
   - 主屏右侧。
   - 主屏顶部。
   - 500ms 内返回取消隐藏。
   - 拖离边缘超过 20px。
   - 快速掠过触发条。

2. 若存在副屏，测试：

   - 正坐标副屏。
   - 负坐标副屏。
   - 从一个显示器拖到另一个显示器后重新停靠。

3. 兼容性回归：

   - `Alt+C` 隐藏和唤醒。
   - 托盘显示和切换。
   - 关闭按钮隐藏到托盘。
   - 第二实例唤醒。
   - “智能隐藏”恢复。
   - “透明度自适应”。
   - `Ctrl+Shift+V` 剪贴板弹窗。
   - `Ctrl+Alt+右键` 径向菜单。
   - 主界面对话框。

4. 检查日志：

   - 进入、切换、退出停靠。
   - 隐藏和显示目标坐标。
   - 触发区进入。
   - 暂停和恢复。
   - 轮询期间没有刷屏。

5. 完整生产构建：

   ```powershell
   npm.cmd run tauri -- build --no-bundle
   ```

6. 只使用生产构建产物：

   ```text
   src-tauri/target/release/app.exe
   ```

7. 替换实际运行入口前备份旧 EXE，停止所有旧实例，随后同步：

   - `D:\财务小秘书.exe`
   - `C:\Users\云淡\Desktop\财务小秘书.exe`

8. 启动并确认：

   - 主窗口显示正常。
   - 不连接 `127.0.0.1:5173`。
   - 单实例端口 `19876` 正常。
   - 三边停靠再次通过。

**完成条件**

- 设计文档中的十一项手工测试全部通过。
- 原有快捷键、托盘和弹窗功能无回归。
- 最终 EXE 为完整 Tauri 生产构建。

## 提交建议

实现完成并验证后提交一个聚焦版本：

```text
fix: restore QQ-style edge auto-hide
```

提交仅包含：

- `src-tauri/src/edge_auto_hide.rs`
- `src-tauri/src/lib.rs`
- `src/components/main-app.tsx`
- 删除 `src/hooks/use-edge-auto-hide.ts`
- 必要的测试代码

不纳入构建产物、便携目录和现有未跟踪临时文件。
