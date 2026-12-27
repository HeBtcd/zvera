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
    pub fn set_popup_rect(&self, l: i32, t: i32, r: i32, b: i32) {
        self.popup_rect.set(l, t, r, b);
    }
    pub fn contains_point(&self, pt: POINT) -> bool {
        self.popup_rect.contains(pt)
    }
    pub fn set_bubble_open(&self, open: bool) {
        self.bubble_open.store(open, Ordering::Release);
    }
    pub fn set_bubble_rect(&self, l: i32, t: i32, r: i32, b: i32) {
        self.bubble_rect.set(l, t, r, b);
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
        if let Ok(h) = mouse { let _ = UnhookWindowsHookEx(h); }
        if let Ok(h) = kbd { let _ = UnhookWindowsHookEx(h); }
    });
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
                        DRAG_START.set((ctx.shared.drag_enabled.load(Ordering::Acquire) && !inside).then(|| (pt.x, pt.y, Instant::now())));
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
        s.set_bubble_rect(100, 200, 140, 240);
        assert!(s.contains_bubble_point(POINT { x: 120, y: 220 }));
        assert!(!s.contains_bubble_point(POINT { x: 99, y: 220 }));
        s.set_bubble_open(false);
        assert!(!s.bubble_open.load(Ordering::Acquire));
    }
}
