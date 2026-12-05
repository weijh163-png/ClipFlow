use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, PhysicalPosition, WebviewWindow, Window, WindowEvent};

const DOCK_THRESHOLD: i32 = 10;
const UNDOCK_THRESHOLD: i32 = 20;
const VISIBLE_STRIP: i32 = 5;
const TRIGGER_TOLERANCE: i32 = 10;
const HIDE_DELAY: Duration = Duration::from_millis(500);
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const INTERNAL_MOVE_SUPPRESS: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockEdge {
    Left,
    Right,
    Top,
}

impl DockEdge {
    fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Point {
    x: i32,
    y: i32,
}

impl From<PhysicalPosition<i32>> for Point {
    fn from(value: PhysicalPosition<i32>) -> Self {
        Self {
            x: value.x,
            y: value.y,
        }
    }
}

impl From<Point> for PhysicalPosition<i32> {
    fn from(value: Point) -> Self {
        Self::new(value.x, value.y)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Size {
    width: i32,
    height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Rect {
    fn contains(self, point: Point) -> bool {
        point.x >= self.left && point.x < self.right && point.y >= self.top && point.y < self.bottom
    }

    fn overlap_area(self, other: Rect) -> i64 {
        let width = (self.right.min(other.right) - self.left.max(other.left)).max(0) as i64;
        let height = (self.bottom.min(other.bottom) - self.top.max(other.top)).max(0) as i64;
        width * height
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WindowGeometry {
    position: Point,
    size: Size,
}

impl WindowGeometry {
    fn rect(self) -> Rect {
        Rect {
            left: self.position.x,
            top: self.position.y,
            right: self.position.x + self.size.width,
            bottom: self.position.y + self.size.height,
        }
    }

    fn center(self) -> Point {
        Point {
            x: self.position.x + self.size.width / 2,
            y: self.position.y + self.size.height / 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EdgeMode {
    Detached,
    DockedVisible(DockEdge),
    HidePending { edge: DockEdge, deadline: Instant },
    DockedHidden(DockEdge),
    Showing(DockEdge),
    Hiding(DockEdge),
    Suspended,
}

impl EdgeMode {
    fn edge(&self) -> Option<DockEdge> {
        match self {
            Self::DockedVisible(edge)
            | Self::HidePending { edge, .. }
            | Self::DockedHidden(edge)
            | Self::Showing(edge)
            | Self::Hiding(edge) => Some(*edge),
            Self::Detached | Self::Suspended => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PollDecision {
    None,
    StartHide,
    CancelHide,
    Hide,
    Show,
}

fn poll_decision(
    mode: &EdgeMode,
    cursor_inside: bool,
    trigger_inside: bool,
    mouse_down: bool,
    now: Instant,
) -> PollDecision {
    match mode {
        EdgeMode::DockedVisible(_) if !cursor_inside && !mouse_down => PollDecision::StartHide,
        EdgeMode::HidePending { .. } if cursor_inside || mouse_down => PollDecision::CancelHide,
        EdgeMode::HidePending { deadline, .. } if now >= *deadline => PollDecision::Hide,
        EdgeMode::DockedHidden(_) if trigger_inside && !mouse_down => PollDecision::Show,
        _ => PollDecision::None,
    }
}

#[derive(Debug)]
pub struct EdgeAutoHideState {
    mode: EdgeMode,
    resume_edge: Option<DockEdge>,
    monitor: Option<Rect>,
    visible_position: Point,
    window_size: Size,
    internal_target: Option<Point>,
    suppress_move_until: Option<Instant>,
    user_move_pending: bool,
    stopped: bool,
    last_cursor_inside: Option<bool>,
    last_hidden_cursor: Option<Point>,
}

impl Default for EdgeAutoHideState {
    fn default() -> Self {
        Self {
            mode: EdgeMode::Detached,
            resume_edge: None,
            monitor: None,
            visible_position: Point { x: 0, y: 0 },
            window_size: Size {
                width: 0,
                height: 0,
            },
            internal_target: None,
            suppress_move_until: None,
            user_move_pending: false,
            stopped: false,
            last_cursor_inside: None,
            last_hidden_cursor: None,
        }
    }
}

impl EdgeAutoHideState {
    pub(crate) fn is_retracted(&self) -> bool {
        matches!(self.mode, EdgeMode::Hiding(_) | EdgeMode::DockedHidden(_) | EdgeMode::Suspended)
    }
}

fn select_monitor(window: WindowGeometry, monitors: &[Rect]) -> Option<Rect> {
    if monitors.is_empty() {
        return None;
    }

    let center = window.center();
    monitors
        .iter()
        .copied()
        .find(|monitor| monitor.contains(center))
        .or_else(|| {
            let window_rect = window.rect();
            monitors
                .iter()
                .copied()
                .max_by_key(|monitor| monitor.overlap_area(window_rect))
        })
}

fn edge_distances(window: WindowGeometry, monitor: Rect) -> [(DockEdge, i32); 3] {
    let rect = window.rect();
    [
        (DockEdge::Left, (rect.left - monitor.left).abs()),
        (DockEdge::Right, (monitor.right - rect.right).abs()),
        (DockEdge::Top, (rect.top - monitor.top).abs()),
    ]
}

fn nearest_edge(window: WindowGeometry, monitor: Rect) -> Option<(DockEdge, i32)> {
    edge_distances(window, monitor)
        .into_iter()
        .min_by_key(|(_, distance)| *distance)
        .filter(|(_, distance)| *distance <= DOCK_THRESHOLD)
}

fn should_undock(window: WindowGeometry, monitor: Rect) -> bool {
    edge_distances(window, monitor)
        .into_iter()
        .all(|(_, distance)| distance > UNDOCK_THRESHOLD)
}

fn visible_position(edge: DockEdge, window: WindowGeometry, monitor: Rect) -> Point {
    let max_x = (monitor.right - window.size.width).max(monitor.left);
    let max_y = (monitor.bottom - window.size.height).max(monitor.top);
    match edge {
        DockEdge::Left => Point {
            x: monitor.left,
            y: window.position.y.clamp(monitor.top, max_y),
        },
        DockEdge::Right => Point {
            x: max_x,
            y: window.position.y.clamp(monitor.top, max_y),
        },
        DockEdge::Top => Point {
            x: window.position.x.clamp(monitor.left, max_x),
            y: monitor.top,
        },
    }
}

fn hidden_position(edge: DockEdge, visible: Point, window_size: Size, monitor: Rect) -> Point {
    match edge {
        DockEdge::Left => Point {
            x: monitor.left - window_size.width + VISIBLE_STRIP,
            y: visible.y,
        },
        DockEdge::Right => Point {
            x: monitor.right - VISIBLE_STRIP,
            y: visible.y,
        },
        DockEdge::Top => Point {
            x: visible.x,
            y: monitor.top - window_size.height + VISIBLE_STRIP,
        },
    }
}

fn window_contains_cursor(window: WindowGeometry, cursor: Point) -> bool {
    window.rect().contains(cursor)
}

// Closing an overlapping tool can expose the strip under a stationary cursor.
// A hover requires pointer movement as well as a hit on the strip.
fn moved_over_strip(previous: &mut Option<Point>, cursor: Point, hits_strip: bool) -> bool {
    let moved = previous.replace(cursor).is_some_and(|last| last != cursor);
    hits_strip && moved
}

fn trigger_zone_contains_cursor(
    edge: DockEdge,
    visible_window: WindowGeometry,
    monitor: Rect,
    cursor: Point,
) -> bool {
    let visible = visible_window.rect();
    let zone = match edge {
        DockEdge::Left => Rect {
            left: monitor.left,
            top: visible.top,
            right: monitor.left + VISIBLE_STRIP + TRIGGER_TOLERANCE,
            bottom: visible.bottom,
        },
        DockEdge::Right => Rect {
            left: monitor.right - VISIBLE_STRIP - TRIGGER_TOLERANCE,
            top: visible.top,
            right: monitor.right,
            bottom: visible.bottom,
        },
        DockEdge::Top => Rect {
            left: visible.left,
            top: monitor.top,
            right: visible.right,
            bottom: monitor.top + VISIBLE_STRIP + TRIGGER_TOLERANCE,
        },
    };
    zone.contains(cursor)
}

fn monitor_rects(window: &WebviewWindow) -> Result<Vec<Rect>, String> {
    window
        .available_monitors()
        .map_err(|error| error.to_string())
        .map(|monitors| {
            monitors
                .into_iter()
                .map(|monitor| {
                    let position = monitor.position();
                    let size = monitor.size();
                    Rect {
                        left: position.x,
                        top: position.y,
                        right: position.x + size.width as i32,
                        bottom: position.y + size.height as i32,
                    }
                })
                .collect()
        })
}

fn window_geometry(window: &WebviewWindow) -> Result<WindowGeometry, String> {
    let position = window.outer_position().map_err(|error| error.to_string())?;
    let size = window.outer_size().map_err(|error| error.to_string())?;
    Ok(WindowGeometry {
        position: position.into(),
        size: Size {
            width: size.width as i32,
            height: size.height as i32,
        },
    })
}

#[cfg(windows)]
fn cursor_position() -> Option<Point> {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

    let mut point = std::mem::MaybeUninit::uninit();
    if unsafe { GetCursorPos(point.as_mut_ptr()) } == 0 {
        return None;
    }
    let point = unsafe { point.assume_init() };
    Some(Point {
        x: point.x,
        y: point.y,
    })
}

#[cfg(not(windows))]
fn cursor_position() -> Option<Point> {
    None
}

#[cfg(windows)]
fn cursor_hits_main(window: &WebviewWindow, cursor: Point) -> bool {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetAncestor, WindowFromPoint, GA_ROOT};

    let Ok(main) = window.hwnd() else { return false };
    let hit = unsafe { WindowFromPoint(POINT { x: cursor.x, y: cursor.y }) };
    !hit.is_null() && unsafe { GetAncestor(hit, GA_ROOT) } == main.0
}

#[cfg(not(windows))]
fn cursor_hits_main(_window: &WebviewWindow, _cursor: Point) -> bool {
    false
}

#[cfg(windows)]
fn left_mouse_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};

    unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16) & 0x8000 != 0 }
}

#[cfg(not(windows))]
fn left_mouse_down() -> bool {
    false
}

fn positions_close(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= 2 && (a.y - b.y).abs() <= 2
}

fn set_mode(state: &mut EdgeAutoHideState, mode: EdgeMode) {
    state.mode = mode;
}

fn move_window_to(
    window: &WebviewWindow,
    state: &Arc<Mutex<EdgeAutoHideState>>,
    target: Point,
    moving_mode: EdgeMode,
    stable_mode: EdgeMode,
) -> bool {
    let fallback_mode = stable_mode.clone();
    {
        let mut current = state.lock().unwrap();
        if matches!(current.mode, EdgeMode::Showing(_) | EdgeMode::Hiding(_)) {
            return false;
        }
        current.mode = moving_mode;
        current.internal_target = Some(target);
        current.suppress_move_until = Some(Instant::now() + INTERNAL_MOVE_SUPPRESS);
        current.user_move_pending = false;
    }

    let _ = crate::focus_guard::set_webview_window_opacity(window, 1.0);
    match window.set_position(PhysicalPosition::from(target)) {
        Ok(()) => {
            let mut current = state.lock().unwrap();
            current.mode = stable_mode;
            true
        }
        Err(error) => {
            log::warn!(
                "[edge-auto-hide] failed to move window to ({}, {}): {}",
                target.x,
                target.y,
                error
            );
            let mut current = state.lock().unwrap();
            current.internal_target = None;
            current.suppress_move_until = None;
            current.mode = fallback_mode;
            false
        }
    }
}

fn evaluate_user_position(
    window: &WebviewWindow,
    state: &Arc<Mutex<EdgeAutoHideState>>,
) -> Result<(), String> {
    let geometry = window_geometry(window)?;
    let monitors = monitor_rects(window)?;
    let monitor = select_monitor(geometry, &monitors)
        .ok_or_else(|| "no monitor overlaps the main window".to_string())?;

    // Windows can notify us of a resize or DPI change on display wake. Keep
    // a retracted window on its edge instead of docking its off-screen bounds anew.
    let (mode, previous_visible) = {
        let current = state.lock().unwrap();
        (current.mode.clone(), current.visible_position)
    };
    if let EdgeMode::DockedHidden(edge) = mode {
        let previous = WindowGeometry { position: previous_visible, size: geometry.size };
        let monitor = select_monitor(previous, &monitors).unwrap_or(monitor);
        let visible = visible_position(edge, previous, monitor);
        let target = hidden_position(edge, visible, geometry.size, monitor);
        {
            let mut current = state.lock().unwrap();
            current.monitor = Some(monitor);
            current.visible_position = visible;
            current.window_size = geometry.size;
            current.user_move_pending = false;
        }
        if !positions_close(geometry.position, target) {
            move_window_to(window, state, target, EdgeMode::Hiding(edge), EdgeMode::DockedHidden(edge));
        }
        return Ok(());
    }
    let previous_edge = mode.edge();
    if let Some((edge, distance)) = nearest_edge(geometry, monitor) {
        let target = visible_position(edge, geometry, monitor);
        {
            let mut current = state.lock().unwrap();
            current.monitor = Some(monitor);
            current.visible_position = target;
            current.window_size = geometry.size;
            current.resume_edge = Some(edge);
            current.user_move_pending = false;
        }

        if previous_edge != Some(edge) {
            log::info!(
                "[edge-auto-hide] docked edge={} distance={} monitor=({}, {})-({}, {})",
                edge.as_str(),
                distance,
                monitor.left,
                monitor.top,
                monitor.right,
                monitor.bottom
            );
        }

        if positions_close(geometry.position, target) {
            set_mode(&mut state.lock().unwrap(), EdgeMode::DockedVisible(edge));
        } else {
            log::info!(
                "[edge-auto-hide] snap edge={} from=({}, {}) to=({}, {})",
                edge.as_str(),
                geometry.position.x,
                geometry.position.y,
                target.x,
                target.y
            );
            move_window_to(
                window,
                state,
                target,
                EdgeMode::Showing(edge),
                EdgeMode::DockedVisible(edge),
            );
        }
    } else if previous_edge.is_some() && should_undock(geometry, monitor) {
        let mut current = state.lock().unwrap();
        current.mode = EdgeMode::Detached;
        current.resume_edge = None;
        current.monitor = None;
        current.user_move_pending = false;
        log::info!(
            "[edge-auto-hide] undocked position=({}, {})",
            geometry.position.x,
            geometry.position.y
        );
    } else {
        state.lock().unwrap().user_move_pending = false;
    }

    Ok(())
}

fn poll_once(window: &WebviewWindow, state: &Arc<Mutex<EdgeAutoHideState>>) {
    let visible = window.is_visible().unwrap_or(false);
    let minimized = window.is_minimized().unwrap_or(false);
    if !visible || minimized {
        suspend(state);
        return;
    }

    if matches!(state.lock().unwrap().mode, EdgeMode::Suspended) {
        resume(window, state);
    }

    let mouse_down = left_mouse_down();
    let should_evaluate_move = {
        let current = state.lock().unwrap();
        current.user_move_pending && !mouse_down
    };
    if should_evaluate_move {
        if let Err(error) = evaluate_user_position(window, state) {
            log::warn!(
                "[edge-auto-hide] failed to evaluate window position: {}",
                error
            );
        }
    }

    let Some(cursor) = cursor_position() else {
        return;
    };

    let geometry = match window_geometry(window) {
        Ok(value) => value,
        Err(error) => {
            log::warn!("[edge-auto-hide] failed to read window geometry: {}", error);
            return;
        }
    };

    let now = Instant::now();
    let mode = state.lock().unwrap().mode.clone();
    match mode.clone() {
        EdgeMode::DockedVisible(edge) => {
            let inside = window_contains_cursor(geometry, cursor);
            let mut current = state.lock().unwrap();
            if current.last_cursor_inside != Some(inside) {
                log::debug!(
                    "[edge-auto-hide] cursor window edge={} inside={}",
                    edge.as_str(),
                    inside
                );
                current.last_cursor_inside = Some(inside);
            }
            if poll_decision(&mode, inside, false, mouse_down, now) != PollDecision::StartHide {
                return;
            }
            current.mode = EdgeMode::HidePending {
                edge,
                deadline: now + HIDE_DELAY,
            };
            log::debug!(
                "[edge-auto-hide] hide pending edge={} delay={}ms",
                edge.as_str(),
                HIDE_DELAY.as_millis()
            );
        }
        EdgeMode::HidePending { edge, .. } => {
            let inside = window_contains_cursor(geometry, cursor);
            match poll_decision(&mode, inside, false, mouse_down, now) {
                PollDecision::CancelHide => {
                    set_mode(&mut state.lock().unwrap(), EdgeMode::DockedVisible(edge));
                    log::debug!("[edge-auto-hide] hide cancelled edge={}", edge.as_str());
                    return;
                }
                PollDecision::Hide => {}
                _ => return,
            }

            let (monitor, visible, size) = {
                let current = state.lock().unwrap();
                (
                    current.monitor,
                    current.visible_position,
                    current.window_size,
                )
            };
            let Some(monitor) = monitor else {
                return;
            };
            let target = hidden_position(edge, visible, size, monitor);
            state.lock().unwrap().last_hidden_cursor = Some(cursor);
            log::info!(
                "[edge-auto-hide] hide edge={} target=({}, {})",
                edge.as_str(),
                target.x,
                target.y
            );
            move_window_to(
                window,
                state,
                target,
                EdgeMode::Hiding(edge),
                EdgeMode::DockedHidden(edge),
            );
        }
        EdgeMode::DockedHidden(edge) => {
            let (monitor, visible, size) = {
                let current = state.lock().unwrap();
                (
                    current.monitor,
                    current.visible_position,
                    current.window_size,
                )
            };
            let Some(monitor) = monitor else {
                return;
            };
            let visible_window = WindowGeometry {
                position: visible,
                size,
            };
            let in_trigger = trigger_zone_contains_cursor(edge, visible_window, monitor, cursor)
                && cursor_hits_main(window, cursor);
            let hover = moved_over_strip(&mut state.lock().unwrap().last_hidden_cursor, cursor, in_trigger);
            if poll_decision(&mode, false, hover, mouse_down, now) != PollDecision::Show {
                return;
            }
            log::info!(
                "[edge-auto-hide] show edge={} target=({}, {})",
                edge.as_str(),
                visible.x,
                visible.y
            );
            move_window_to(
                window,
                state,
                visible,
                EdgeMode::Showing(edge),
                EdgeMode::DockedVisible(edge),
            );
        }
        EdgeMode::Detached | EdgeMode::Showing(_) | EdgeMode::Hiding(_) | EdgeMode::Suspended => {}
    }
}

pub fn start(app: AppHandle, state: Arc<Mutex<EdgeAutoHideState>>) {
    thread::spawn(move || loop {
        thread::sleep(POLL_INTERVAL);
        if state.lock().unwrap().stopped {
            break;
        }
        let Some(window) = app.get_webview_window("main") else {
            continue;
        };
        poll_once(&window, &state);
    });
}

pub fn handle_window_event(
    window: &Window,
    event: &WindowEvent,
    state: &Arc<Mutex<EdgeAutoHideState>>,
) {
    if window.label() != "main" {
        return;
    }

    match event {
        WindowEvent::Moved(position) => {
            let point = Point::from(*position);
            let now = Instant::now();
            let mut current = state.lock().unwrap();
            if let Some(target) = current.internal_target {
                if positions_close(point, target) {
                    current.internal_target = None;
                    current.suppress_move_until = Some(now + INTERNAL_MOVE_SUPPRESS);
                    return;
                }
            }
            if current
                .suppress_move_until
                .is_some_and(|deadline| now < deadline)
            {
                return;
            }
            current.internal_target = None;
            current.suppress_move_until = None;
            if !matches!(
                current.mode,
                EdgeMode::DockedHidden(_) | EdgeMode::Showing(_) | EdgeMode::Hiding(_)
            ) {
                current.user_move_pending = true;
            }
        }
        WindowEvent::Resized(size) => {
            let mut current = state.lock().unwrap();
            current.window_size = Size {
                width: size.width as i32,
                height: size.height as i32,
            };
            if !matches!(current.mode, EdgeMode::Suspended) {
                current.user_move_pending = true;
            }
        }
        WindowEvent::ScaleFactorChanged { .. } => {
            state.lock().unwrap().user_move_pending = true;
        }
        WindowEvent::Destroyed => {
            state.lock().unwrap().stopped = true;
        }
        _ => {}
    }
}

pub fn suspend(state: &Arc<Mutex<EdgeAutoHideState>>) {
    let mut current = state.lock().unwrap();
    if matches!(current.mode, EdgeMode::Suspended) {
        return;
    }
    current.resume_edge = current.mode.edge().or(current.resume_edge);
    current.mode = EdgeMode::Suspended;
    current.user_move_pending = false;
    log::debug!(
        "[edge-auto-hide] suspended edge={}",
        current
            .resume_edge
            .map(DockEdge::as_str)
            .unwrap_or("detached")
    );
}

pub fn prepare_for_external_show(window: &WebviewWindow, state: &Arc<Mutex<EdgeAutoHideState>>) {
    let (edge, target) = {
        let current = state.lock().unwrap();
        (current.resume_edge, current.visible_position)
    };
    let Some(edge) = edge else {
        return;
    };
    move_window_to(
        window,
        state,
        target,
        EdgeMode::Showing(edge),
        EdgeMode::Suspended,
    );
}

pub fn resume(window: &WebviewWindow, state: &Arc<Mutex<EdgeAutoHideState>>) {
    let edge = state.lock().unwrap().resume_edge;
    if let Some(edge) = edge {
        let mut current = state.lock().unwrap();
        current.mode = EdgeMode::DockedVisible(edge);
        current.last_cursor_inside = None;
        current.last_hidden_cursor = None;
        log::debug!("[edge-auto-hide] resumed edge={}", edge.as_str());
    } else {
        let mut current = state.lock().unwrap();
        current.mode = EdgeMode::Detached;
        current.user_move_pending = true;
        drop(current);
        let _ = evaluate_user_position(window, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(x: i32, y: i32, width: i32, height: i32) -> WindowGeometry {
        WindowGeometry {
            position: Point { x, y },
            size: Size { width, height },
        }
    }

    #[test]
    fn selects_monitor_by_center_then_overlap() {
        let monitors = [
            Rect {
                left: -1920,
                top: 0,
                right: 0,
                bottom: 1080,
            },
            Rect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
        ];
        assert_eq!(
            select_monitor(geometry(-400, 100, 380, 650), &monitors),
            Some(monitors[0])
        );
        assert_eq!(
            select_monitor(geometry(-100, 100, 380, 650), &monitors),
            Some(monitors[1])
        );
    }

    #[test]
    fn detects_nearest_edge_at_ten_pixels() {
        let monitor = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert_eq!(
            nearest_edge(geometry(10, 200, 380, 650), monitor),
            Some((DockEdge::Left, 10))
        );
        assert_eq!(
            nearest_edge(geometry(1530, 200, 380, 650), monitor),
            Some((DockEdge::Right, 10))
        );
        assert_eq!(
            nearest_edge(geometry(400, 8, 380, 650), monitor),
            Some((DockEdge::Top, 8))
        );
        assert_eq!(nearest_edge(geometry(11, 21, 380, 650), monitor), None);
    }

    #[test]
    fn undocks_only_beyond_twenty_pixels() {
        let monitor = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert!(!should_undock(geometry(20, 200, 380, 650), monitor));
        assert!(should_undock(geometry(21, 21, 380, 650), monitor));
    }

    #[test]
    fn calculates_visible_and_hidden_positions() {
        let monitor = Rect {
            left: -1920,
            top: -100,
            right: 0,
            bottom: 980,
        };
        let window = geometry(-1700, 900, 380, 650);

        let left_visible = visible_position(DockEdge::Left, window, monitor);
        assert_eq!(left_visible, Point { x: -1920, y: 330 });
        assert_eq!(
            hidden_position(DockEdge::Left, left_visible, window.size, monitor),
            Point { x: -2295, y: 330 }
        );

        let right_visible = visible_position(DockEdge::Right, window, monitor);
        assert_eq!(right_visible, Point { x: -380, y: 330 });
        assert_eq!(
            hidden_position(DockEdge::Right, right_visible, window.size, monitor),
            Point { x: -5, y: 330 }
        );

        let top_visible = visible_position(DockEdge::Top, window, monitor);
        assert_eq!(top_visible, Point { x: -1700, y: -100 });
        assert_eq!(
            hidden_position(DockEdge::Top, top_visible, window.size, monitor),
            Point { x: -1700, y: -745 }
        );
    }

    #[test]
    fn trigger_zone_is_limited_to_docked_window_span() {
        let monitor = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let visible = geometry(0, 200, 380, 650);

        assert!(trigger_zone_contains_cursor(
            DockEdge::Left,
            visible,
            monitor,
            Point { x: 12, y: 400 }
        ));
        assert!(!trigger_zone_contains_cursor(
            DockEdge::Left,
            visible,
            monitor,
            Point { x: 16, y: 400 }
        ));
        assert!(!trigger_zone_contains_cursor(
            DockEdge::Left,
            visible,
            monitor,
            Point { x: 5, y: 100 }
        ));

        let top = geometry(300, 0, 380, 650);
        assert!(trigger_zone_contains_cursor(
            DockEdge::Top,
            top,
            monitor,
            Point { x: 400, y: 14 }
        ));
        assert!(!trigger_zone_contains_cursor(
            DockEdge::Top,
            top,
            monitor,
            Point { x: 200, y: 5 }
        ));
    }

    #[test]
    fn cursor_inside_uses_window_bounds() {
        let window = geometry(100, 100, 380, 650);
        assert!(window_contains_cursor(window, Point { x: 100, y: 100 }));
        assert!(window_contains_cursor(window, Point { x: 479, y: 749 }));
        assert!(!window_contains_cursor(window, Point { x: 480, y: 750 }));
    }

    #[test]
    fn hide_delay_can_be_started_cancelled_and_completed() {
        let now = Instant::now();
        let visible = EdgeMode::DockedVisible(DockEdge::Left);
        assert_eq!(
            poll_decision(&visible, false, false, false, now),
            PollDecision::StartHide
        );
        assert_eq!(
            poll_decision(&visible, true, false, false, now),
            PollDecision::None
        );

        let pending = EdgeMode::HidePending {
            edge: DockEdge::Left,
            deadline: now + HIDE_DELAY,
        };
        assert_eq!(
            poll_decision(&pending, true, false, false, now),
            PollDecision::CancelHide
        );
        assert_eq!(
            poll_decision(&pending, false, false, false, now),
            PollDecision::None
        );
        assert_eq!(
            poll_decision(&pending, false, false, false, now + HIDE_DELAY),
            PollDecision::Hide
        );
    }

    #[test]
    fn hidden_window_shows_only_from_trigger_zone() {
        let now = Instant::now();
        let hidden = EdgeMode::DockedHidden(DockEdge::Right);
        assert_eq!(
            poll_decision(&hidden, false, false, false, now),
            PollDecision::None
        );
        assert_eq!(
            poll_decision(&hidden, false, true, false, now),
            PollDecision::Show
        );
    }

    #[test]
    fn closing_a_tool_above_the_strip_is_not_a_hover() {
        let point = Point { x: 1919, y: 300 };
        let mut previous = None;
        assert!(!moved_over_strip(&mut previous, point, false));
        assert!(!moved_over_strip(&mut previous, point, true));
        assert!(moved_over_strip(&mut previous, Point { y: 301, ..point }, true));
    }

    #[test]
    fn suspend_preserves_docked_edge() {
        let state = Arc::new(Mutex::new(EdgeAutoHideState {
            mode: EdgeMode::DockedHidden(DockEdge::Top),
            ..EdgeAutoHideState::default()
        }));

        suspend(&state);

        let current = state.lock().unwrap();
        assert_eq!(current.mode, EdgeMode::Suspended);
        assert_eq!(current.resume_edge, Some(DockEdge::Top));
    }
}
