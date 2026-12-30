use crate::layout::PhysicalBounds;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetClassNameW, GetCursorInfo, GetForegroundWindow,
    GetMessageW, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, LoadCursorW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
    CURSORINFO, CURSOR_SHOWING, GWL_STYLE, IDC_IBEAM, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_RBUTTONDOWN, WM_SYSKEYDOWN, WS_CAPTION, WS_THICKFRAME,
};

#[link(name = "shell32")]
extern "system" {
    fn SHQueryUserNotificationState(pquns: *mut i32) -> i32;
}

#[derive(Debug, Clone, Copy)]
pub enum HookEvent {
    OutsideClick,
    BubbleOutsideClick,
    DragSelect { pt: POINT, text_cursor: bool },
    Escape,
    FullscreenChanged(bool),
}

#[derive(Default)]
struct HitRect {
    l: AtomicI32,
    t: AtomicI32,
    r: AtomicI32,
    b: AtomicI32,
}

impl HitRect {
    fn set(&self, l: i32, t: i32, r: i32, b: i32) {
        self.l.store(l, Ordering::Release);
        self.t.store(t, Ordering::Release);
        self.r.store(r, Ordering::Release);
        self.b.store(b, Ordering::Release);
    }
    fn contains(&self, pt: POINT) -> bool {
        pt.x >= self.l.load(Ordering::Acquire)
            && pt.x <= self.r.load(Ordering::Acquire)
            && pt.y >= self.t.load(Ordering::Acquire)
            && pt.y <= self.b.load(Ordering::Acquire)
    }
}

#[derive(Default)]
pub struct HookShared {
    pub popup_open: AtomicBool,
    pub popup_pinned: AtomicBool,
    pub bubble_open: AtomicBool,
    pub drag_enabled: AtomicBool,
    popup_rect: HitRect,
    bubble_rect: HitRect,
}

impl HookShared {
    pub fn set_popup_rect(&self, rect: PhysicalBounds) {
        self.popup_rect.set(rect.left, rect.top, rect.right, rect.bottom);
    }
    pub fn contains_point(&self, pt: POINT) -> bool {
        self.popup_rect.contains(pt)
    }
    pub fn set_bubble_open(&self, open: bool) {
        self.bubble_open.store(open, Ordering::Release);
    }
    pub fn set_bubble_rect(&self, rect: PhysicalBounds) {
        self.bubble_rect.set(rect.left, rect.top, rect.right, rect.bottom);
    }
    pub fn contains_bubble_point(&self, pt: POINT) -> bool {
        self.bubble_rect.contains(pt)
    }
}

struct HookContext {
    shared: Arc<HookShared>,
    tx: UnboundedSender<HookEvent>,
}

static HOOK_CTX: OnceLock<HookContext> = OnceLock::new();
thread_local! {
    static DRAG_START: Cell<Option<(i32, i32, isize, Option<RECT>, bool, Instant)>> = const { Cell::new(None) };
}

pub fn is_ibeam_cursor() -> bool {
    unsafe {
        let mut ci = CURSORINFO {
            cbSize: std::mem::size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        if GetCursorInfo(&mut ci).is_err() || (ci.flags.0 & CURSOR_SHOWING.0) == 0 {
            return false;
        }
        LoadCursorW(None, IDC_IBEAM)
            .ok()
            .is_some_and(|ib| ci.hCursor == ib)
    }
}

fn rect_changed(a: RECT, b: RECT) -> bool {
    a.left != b.left || a.top != b.top || a.right != b.right || a.bottom != b.bottom
}

pub fn start_hooks(shared: Arc<HookShared>, tx: UnboundedSender<HookEvent>) {
    let tx_fs = tx.clone();
    if HOOK_CTX.set(HookContext { shared, tx }).is_err() {
        return;
    }
    thread::spawn(|| unsafe {
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), None, 0);
        let kbd = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kbd_hook_proc), None, 0);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if let Ok(h) = mouse { let _ = UnhookWindowsHookEx(h); }
        if let Ok(h) = kbd { let _ = UnhookWindowsHookEx(h); }
    });
    thread::spawn(move || {
        let mut prev = false;
        loop {
            let active = is_fullscreen_app_active();
            if active != prev {
                prev = active;
                if tx_fs.send(HookEvent::FullscreenChanged(active)).is_err() {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(1000));
        }
    });
}

fn is_quns_fullscreen(quns: i32) -> bool {
    matches!(quns, 2 | 3 | 4)
}

fn is_borderless_fullscreen_window(wr: RECT, mon: RECT, style: u32, class_name: &str) -> bool {
    if matches!(
        class_name,
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Windows.UI.Core.CoreWindow"
    ) {
        return false;
    }
    if mon.right <= mon.left || mon.bottom <= mon.top {
        return false;
    }
    let covers_monitor = wr.left <= mon.left
        && wr.top <= mon.top
        && wr.right >= mon.right
        && wr.bottom >= mon.bottom;
    let borderless = (style & WS_CAPTION.0) != WS_CAPTION.0 && (style & WS_THICKFRAME.0) == 0;
    covers_monitor && borderless
}

pub fn is_self_foreground() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}

pub fn is_fullscreen_app_active() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return false;
        }
        if IsIconic(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        if is_self_foreground() {
            return false;
        }
        let mut quns = 0i32;
        if SHQueryUserNotificationState(&mut quns) == 0 && is_quns_fullscreen(quns) {
            return true;
        }
        let mut wr = RECT::default();
        if GetWindowRect(hwnd, &mut wr).is_err() {
            return false;
        }
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return false;
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let mut buf = [0u16; 128];
        let len = GetClassNameW(hwnd, &mut buf) as usize;
        let class_name = String::from_utf16_lossy(&buf[..len]);
        is_borderless_fullscreen_window(wr, mi.rcMonitor, style, &class_name)
    }
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let msg = wparam.0 as u32;
        if matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
            if let Some(ctx) = HOOK_CTX.get() {
                let pt = (*(lparam.0 as *const MSLLHOOKSTRUCT)).pt;
                let pop = ctx.shared.popup_open.load(Ordering::Acquire);
                let in_pop = pop && ctx.shared.contains_point(pt);
                let bub = ctx.shared.bubble_open.load(Ordering::Acquire);
                let in_bub = bub && ctx.shared.contains_bubble_point(pt);
                let inside = in_pop || in_bub;
                if msg != WM_LBUTTONUP {
                    if pop && !ctx.shared.popup_pinned.load(Ordering::Acquire) && !in_pop {
                        let _ = ctx.tx.send(HookEvent::OutsideClick);
                    }
                    if bub && !in_bub {
                        let _ = ctx.tx.send(HookEvent::BubbleOutsideClick);
                    }
                    if msg == WM_LBUTTONDOWN {
                        let start = (ctx.shared.drag_enabled.load(Ordering::Acquire) && !inside).then(|| {
                            let fg = GetForegroundWindow();
                            let fg_rect = if !fg.0.is_null() {
                                let mut r = RECT::default();
                                GetWindowRect(fg, &mut r).ok().map(|_| r)
                            } else {
                                None
                            };
                            (pt.x, pt.y, fg.0 as isize, fg_rect, is_ibeam_cursor(), Instant::now())
                        });
                        DRAG_START.set(start);
                    }
                } else if let Some((sx, sy, fg_id, fg_rect, start_ibeam, started)) = DRAG_START.take() {
                    let window_moved_or_resized = match fg_rect {
                        Some(prev) if fg_id != 0 => {
                            let fg_now = GetForegroundWindow();
                            if fg_now.0 as isize == fg_id {
                                let mut cur = RECT::default();
                                GetWindowRect(fg_now, &mut cur).is_ok() && rect_changed(prev, cur)
                            } else {
                                false
                            }
                        }
                        _ => false,
                    };
                    if ctx.shared.drag_enabled.load(Ordering::Acquire)
                        && !inside
                        && !window_moved_or_resized
                        && ((pt.x - sx).abs() >= 12 || (pt.y - sy).abs() >= 12)
                        && started.elapsed() >= Duration::from_millis(120)
                    {
                        let text_cursor = start_ibeam || is_ibeam_cursor();
                        let _ = ctx.tx.send(HookEvent::DragSelect { pt, text_cursor });
                    }
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

unsafe extern "system" fn kbd_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        if let Some(ctx) = HOOK_CTX.get() {
            if ctx.shared.popup_open.load(Ordering::Acquire) && !ctx.shared.popup_pinned.load(Ordering::Acquire) {
                let msg = wparam.0 as u32;
                if (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN)
                    && (*(lparam.0 as *const KBDLLHOOKSTRUCT)).vkCode == VK_ESCAPE.0 as u32
                    && ctx.tx.send(HookEvent::Escape).is_ok()
                {
                    return LRESULT(1);
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_bubble_open_and_hit_rect() {
        let s = HookShared::default();
        s.set_bubble_open(true);
        s.set_bubble_rect(PhysicalBounds { left: 100, top: 200, right: 140, bottom: 240 });
        assert!(s.contains_bubble_point(POINT { x: 120, y: 220 }));
        assert!(!s.contains_bubble_point(POINT { x: 99, y: 220 }));
        s.set_bubble_open(false);
        assert!(!s.bubble_open.load(Ordering::Acquire));
    }

    #[test]
    fn detects_window_rect_change() {
        let a = RECT { left: 100, top: 100, right: 800, bottom: 600 };
        assert!(!rect_changed(a, a));
        assert!(rect_changed(a, RECT { left: 101, ..a }));
        assert!(rect_changed(a, RECT { right: 820, ..a }));
    }

    #[test]
    fn maps_quns_states() {
        for q in [2, 3, 4] {
            assert!(is_quns_fullscreen(q));
        }
        for q in [1, 5, 6, 7] {
            assert!(!is_quns_fullscreen(q));
        }
    }

    #[test]
    fn detects_borderless_fullscreen_windows() {
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let popup = 0x8000_0000u32;
        assert!(is_borderless_fullscreen_window(mon, mon, popup, "UnityWndClass"));

        let max_style = WS_CAPTION.0 | WS_THICKFRAME.0;
        let work = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let overflow = RECT { left: -8, top: -8, right: 1928, bottom: 1088 };
        assert!(!is_borderless_fullscreen_window(work, mon, max_style, "Chrome_WidgetWin_1"));
        assert!(!is_borderless_fullscreen_window(overflow, mon, max_style, "Chrome_WidgetWin_1"));

        for shell in ["Progman", "WorkerW", "Shell_TrayWnd"] {
            assert!(!is_borderless_fullscreen_window(mon, mon, popup, shell));
        }

        let small = RECT { left: 100, top: 100, right: 500, bottom: 400 };
        assert!(!is_borderless_fullscreen_window(small, mon, popup, "UnityWndClass"));
    }
}
