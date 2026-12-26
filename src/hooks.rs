use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, SetWindowsHookExW, TranslateMessage,
    UnhookWindowsHookEx, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
};

#[derive(Debug, Clone, Copy)]
pub enum HookEvent {
    OutsideClick,
    BubbleOutsideClick,
    DragSelect(POINT),
    Escape,
}

pub struct HookShared {
    pub popup_open: AtomicBool,
    pub popup_pinned: AtomicBool,
    pub bubble_open: AtomicBool,
    pub drag_enabled: AtomicBool,
    left: AtomicI32,
    top: AtomicI32,
    right: AtomicI32,
    bottom: AtomicI32,
    bubble_left: AtomicI32,
    bubble_top: AtomicI32,
    bubble_right: AtomicI32,
    bubble_bottom: AtomicI32,
}

impl Default for HookShared {
    fn default() -> Self {
        Self {
            popup_open: AtomicBool::new(false),
            popup_pinned: AtomicBool::new(false),
            bubble_open: AtomicBool::new(false),
            drag_enabled: AtomicBool::new(false),
            left: AtomicI32::new(0),
            top: AtomicI32::new(0),
            right: AtomicI32::new(0),
            bottom: AtomicI32::new(0),
            bubble_left: AtomicI32::new(0),
            bubble_top: AtomicI32::new(0),
            bubble_right: AtomicI32::new(0),
            bubble_bottom: AtomicI32::new(0),
        }
    }
}

impl HookShared {
    pub fn set_popup_rect(&self, left: i32, top: i32, right: i32, bottom: i32) {
        self.left.store(left, Ordering::Release);
        self.top.store(top, Ordering::Release);
        self.right.store(right, Ordering::Release);
        self.bottom.store(bottom, Ordering::Release);
    }

    pub fn contains_point(&self, pt: POINT) -> bool {
        let l = self.left.load(Ordering::Acquire);
        let t = self.top.load(Ordering::Acquire);
        let r = self.right.load(Ordering::Acquire);
        let b = self.bottom.load(Ordering::Acquire);
        pt.x >= l && pt.x <= r && pt.y >= t && pt.y <= b
    }

    pub fn set_bubble_open(&self, open: bool) {
        self.bubble_open.store(open, Ordering::Release);
    }

    pub fn set_bubble_rect(&self, left: i32, top: i32, right: i32, bottom: i32) {
        self.bubble_left.store(left, Ordering::Release);
        self.bubble_top.store(top, Ordering::Release);
        self.bubble_right.store(right, Ordering::Release);
        self.bubble_bottom.store(bottom, Ordering::Release);
    }

    pub fn contains_bubble_point(&self, pt: POINT) -> bool {
        let l = self.bubble_left.load(Ordering::Acquire);
        let t = self.bubble_top.load(Ordering::Acquire);
        let r = self.bubble_right.load(Ordering::Acquire);
        let b = self.bubble_bottom.load(Ordering::Acquire);
        pt.x >= l && pt.x <= r && pt.y >= t && pt.y <= b
    }
}

struct HookContext {
    shared: Arc<HookShared>,
    tx: UnboundedSender<HookEvent>,
}

static HOOK_CTX: OnceLock<HookContext> = OnceLock::new();

thread_local! {
    static DRAG_START: Cell<Option<(i32, i32, Instant)>> = const { Cell::new(None) };
}

pub fn start_hooks(shared: Arc<HookShared>, tx: UnboundedSender<HookEvent>) {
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
        if let Ok(h) = mouse {
            let _ = UnhookWindowsHookEx(h);
        }
        if let Ok(h) = kbd {
            let _ = UnhookWindowsHookEx(h);
        }
    });
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let msg = wparam.0 as u32;
        if msg == WM_LBUTTONDOWN
            || msg == WM_LBUTTONUP
            || msg == WM_RBUTTONDOWN
            || msg == WM_MBUTTONDOWN
        {
            if let Some(ctx) = HOOK_CTX.get() {
                let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
                let pt = info.pt;
                let popup_open = ctx.shared.popup_open.load(Ordering::Acquire);
                let inside_popup = popup_open && ctx.shared.contains_point(pt);
                let bubble_open = ctx.shared.bubble_open.load(Ordering::Acquire);
                let inside_bubble = bubble_open && ctx.shared.contains_bubble_point(pt);
                let inside = inside_popup || inside_bubble;
                if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN || msg == WM_MBUTTONDOWN {
                    if popup_open
                        && !ctx.shared.popup_pinned.load(Ordering::Acquire)
                        && !inside_popup
                    {
                        let _ = ctx.tx.send(HookEvent::OutsideClick);
                    }
                    if bubble_open && !inside_bubble {
                        let _ = ctx.tx.send(HookEvent::BubbleOutsideClick);
                    }
                    if msg == WM_LBUTTONDOWN {
                        if ctx.shared.drag_enabled.load(Ordering::Acquire) && !inside {
                            DRAG_START.set(Some((pt.x, pt.y, Instant::now())));
                        } else {
                            DRAG_START.set(None);
                        }
                    }
                } else if let Some((sx, sy, started)) = DRAG_START.take() {
                    if ctx.shared.drag_enabled.load(Ordering::Acquire)
                        && !inside
                        && ((pt.x - sx).abs() >= 12 || (pt.y - sy).abs() >= 12)
                        && started.elapsed() >= Duration::from_millis(120)
                    {
                        let _ = ctx.tx.send(HookEvent::DragSelect(pt));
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
            if ctx.shared.popup_open.load(Ordering::Acquire)
                && !ctx.shared.popup_pinned.load(Ordering::Acquire)
            {
                let msg = wparam.0 as u32;
                if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                    let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
                    if info.vkCode == VK_ESCAPE.0 as u32 && ctx.tx.send(HookEvent::Escape).is_ok() {
                        return LRESULT(1);
                    }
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
        let shared = HookShared::default();
        assert!(!shared.bubble_open.load(Ordering::Acquire));
        shared.set_bubble_open(true);
        assert!(shared.bubble_open.load(Ordering::Acquire));
        shared.set_bubble_rect(100, 200, 140, 240);
        assert!(shared.contains_bubble_point(POINT { x: 100, y: 200 }));
        assert!(shared.contains_bubble_point(POINT { x: 120, y: 220 }));
        assert!(shared.contains_bubble_point(POINT { x: 140, y: 240 }));
        assert!(!shared.contains_bubble_point(POINT { x: 99, y: 220 }));
        assert!(!shared.contains_bubble_point(POINT { x: 120, y: 241 }));
        shared.set_bubble_open(false);
        assert!(!shared.bubble_open.load(Ordering::Acquire));
    }
}
