use crate::layout::Bounds;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GlobalFree, HANDLE, HGLOBAL, POINT, RECT, RPC_E_CHANGED_MODE, S_FALSE, S_OK,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, CountClipboardFormats, EmptyClipboard, GetClipboardData,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData, CF_UNICODETEXT,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationTextPattern, TextUnit_Paragraph, UIA_TextPatternId,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_A, VK_C, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU,
    VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId,
};

const MAX_TEXT_CHARS: usize = 4096;
const MAX_CONTEXT_CHARS: usize = 600;
const UIA_TIMEOUT: Duration = Duration::from_millis(300);
const MAX_ABANDONED_UIA_WORKERS: usize = 3;

struct UiaRequest {
    cursor_pt: POINT,
    reply: mpsc::SyncSender<Option<SelectionFact>>,
}

struct UiaWorkerState {
    tx: Option<mpsc::Sender<UiaRequest>>,
    worker_id: u64,
    abandoned: usize,
}

static UIA_WORKER: Mutex<UiaWorkerState> = Mutex::new(UiaWorkerState {
    tx: None,
    worker_id: 0,
    abandoned: 0,
});

static CLIPBOARD_LOCK: Mutex<()> = Mutex::new(());

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionChannel {
    Uia,
    Clipboard,
}

#[allow(dead_code)]
impl SelectionChannel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Uia => "UIA",
            Self::Clipboard => "剪贴板",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SelectionFact {
    pub text: String,
    pub context: String,
    pub anchor_rect: Option<RECT>,
    pub cursor_pt: POINT,
    #[allow(dead_code)]
    pub channel: SelectionChannel,
}

pub fn current_cursor_pos() -> POINT {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    pt
}

pub fn monitor_layout_at(pt: POINT) -> (Bounds, f32) {
    unsafe {
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let scale = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x > 0
        {
            dpi_x as f32 / 96.0
        } else {
            1.0
        };
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            Bounds {
                left: (mi.rcWork.left as f32 / scale).round() as i32,
                top: (mi.rcWork.top as f32 / scale).round() as i32,
                right: (mi.rcWork.right as f32 / scale).round() as i32,
                bottom: (mi.rcWork.bottom as f32 / scale).round() as i32,
            }
        } else {
            Bounds {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        };
        (work, scale)
    }
}

pub fn extract_selection(cursor_pt: POINT, allow_clipboard_fallback: bool) -> Option<SelectionFact> {
    if let Some(fact) = try_uia_selection(cursor_pt) {
        return Some(fact);
    }
    if allow_clipboard_fallback {
        let source_process = foreground_process_name();
        return try_clipboard_selection(cursor_pt, &source_process);
    }
    None
}

#[allow(dead_code)]
pub fn extract_for_rewrite(cursor_pt: POINT) -> Option<SelectionFact> {
    if let Some(fact) = extract_selection(cursor_pt, true) {
        if !fact.text.trim().is_empty() {
            return Some(fact);
        }
    }
    let proc = foreground_process_name();
    if is_terminal_process(&proc) {
        return None;
    }
    let _guard = CLIPBOARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let previous = snapshot_clipboard();
    wait_or_release_modifiers();
    send_select_all_shortcut();
    thread::sleep(Duration::from_millis(25));
    let seq_before = unsafe { GetClipboardSequenceNumber() };
    send_copy_shortcut(false);

    let deadline = Instant::now() + Duration::from_millis(140);
    let mut seq_changed = false;
    while Instant::now() < deadline {
        if unsafe { GetClipboardSequenceNumber() } != seq_before {
            seq_changed = true;
            break;
        }
        thread::sleep(Duration::from_millis(4));
    }

    if !seq_changed {
        return None;
    }

    let copied = read_clipboard_text();
    restore_clipboard(previous);

    let text = copied?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }

    Some(SelectionFact {
        text: truncate_chars(trimmed, MAX_TEXT_CHARS),
        context: String::new(),
        anchor_rect: None,
        cursor_pt,
        channel: SelectionChannel::Clipboard,
    })
}

fn foreground_process_name() -> String {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return String::new();
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return String::new();
        }
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 512];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(handle);
        if ok.is_err() || size == 0 {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..size as usize]);
        full.rsplit('\\').next().unwrap_or(&full).to_ascii_lowercase()
    }
}

fn is_terminal_process(name: &str) -> bool {
    matches!(
        name,
        "windowsterminal.exe"
            | "wezterm-gui.exe"
            | "alacritty.exe"
            | "mintty.exe"
            | "kitty.exe"
            | "hyper.exe"
            | "tabby.exe"
            | "cmd.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "conhost.exe"
            | "openconsole.exe"
            | "putty.exe"
            | "wsl.exe"
    )
}

fn spawn_uia_worker() -> mpsc::Sender<UiaRequest> {
    let (tx, rx) = mpsc::channel::<UiaRequest>();
    thread::spawn(move || unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = hr == S_OK || hr == S_FALSE;
        if hr != S_OK && hr != S_FALSE && hr != RPC_E_CHANGED_MODE {
            return;
        }
        let uia: Option<IUIAutomation> =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok();
        while let Ok(req) = rx.recv() {
            let fact = uia
                .as_ref()
                .and_then(|u| try_uia_selection_with(u, req.cursor_pt));
            let _ = req.reply.try_send(fact);
        }
        drop(uia);
        if should_uninit {
            CoUninitialize();
        }
    });
    tx
}

fn try_uia_selection(cursor_pt: POINT) -> Option<SelectionFact> {
    let (tx, my_worker_id) = {
        let mut state = UIA_WORKER.lock().unwrap_or_else(|e| e.into_inner());
        if state.tx.is_none() {
            if state.abandoned >= MAX_ABANDONED_UIA_WORKERS {
                return None;
            }
            state.worker_id = state.worker_id.wrapping_add(1);
            state.tx = Some(spawn_uia_worker());
        }
        (state.tx.as_ref()?.clone(), state.worker_id)
    };

    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    if tx
        .send(UiaRequest {
            cursor_pt,
            reply: reply_tx,
        })
        .is_err()
    {
        let mut state = UIA_WORKER.lock().unwrap_or_else(|e| e.into_inner());
        if state.worker_id == my_worker_id {
            state.tx = None;
        }
        return None;
    }

    match reply_rx.recv_timeout(UIA_TIMEOUT) {
        Ok(fact) => fact,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            let mut state = UIA_WORKER.lock().unwrap_or_else(|e| e.into_inner());
            if state.worker_id == my_worker_id {
                state.tx = None;
                state.abandoned += 1;
            }
            None
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            let mut state = UIA_WORKER.lock().unwrap_or_else(|e| e.into_inner());
            if state.worker_id == my_worker_id {
                state.tx = None;
            }
            None
        }
    }
}

unsafe fn try_uia_selection_with(uia: &IUIAutomation, cursor_pt: POINT) -> Option<SelectionFact> {
    let elem = uia.GetFocusedElement().ok()?;
    let pattern: IUIAutomationTextPattern = elem.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
    let ranges = pattern.GetSelection().ok()?;
    if ranges.Length().ok()? == 0 {
        return None;
    }
    let range = ranges.GetElement(0).ok()?;
    let raw_text = range.GetText(MAX_TEXT_CHARS as i32).ok()?.to_string();
    let text = raw_text.trim().to_string();
    if text.is_empty() {
        return None;
    }

    let context = range
        .Clone()
        .ok()
        .and_then(|ctx_range| {
            ctx_range.ExpandToEnclosingUnit(TextUnit_Paragraph).ok()?;
            ctx_range
                .GetText((MAX_CONTEXT_CHARS + 200) as i32)
                .ok()
                .map(|b| truncate_chars(b.to_string().trim(), MAX_CONTEXT_CHARS))
        })
        .filter(|ctx| !ctx.is_empty() && ctx != &text)
        .unwrap_or_default();

    let anchor_rect = bounding_rect_from_range(&range);

    Some(SelectionFact {
        text,
        context,
        anchor_rect,
        cursor_pt,
        channel: SelectionChannel::Uia,
    })
}

unsafe fn bounding_rect_from_range(
    range: &windows::Win32::UI::Accessibility::IUIAutomationTextRange,
) -> Option<RECT> {
    let sa = range.GetBoundingRectangles().ok()?;
    if sa.is_null() {
        return None;
    }
    let rect = (|| {
        let lb = SafeArrayGetLBound(sa, 1).ok()?;
        let ub = SafeArrayGetUBound(sa, 1).ok()?;
        let count = ub - lb + 1;
        if count < 4 {
            return None;
        }
        let mut ptr_data: *mut c_void = ptr::null_mut();
        SafeArrayAccessData(sa, &mut ptr_data).ok()?;
        let slice = std::slice::from_raw_parts(ptr_data as *const f64, count as usize);
        let mut left = f64::INFINITY;
        let mut top = f64::INFINITY;
        let mut right = f64::NEG_INFINITY;
        let mut bottom = f64::NEG_INFINITY;
        for chunk in slice.chunks_exact(4) {
            let (l, t, w, h) = (chunk[0], chunk[1], chunk[2], chunk[3]);
            if w > 0.0 && h > 0.0 {
                left = left.min(l);
                top = top.min(t);
                right = right.max(l + w);
                bottom = bottom.max(t + h);
            }
        }
        let _ = SafeArrayUnaccessData(sa);
        if !left.is_finite() || !top.is_finite() || right <= left || bottom <= top {
            return None;
        }
        Some(RECT {
            left: left.round() as i32,
            top: top.round() as i32,
            right: right.round() as i32,
            bottom: bottom.round() as i32,
        })
    })();
    let _ = SafeArrayDestroy(sa);
    rect
}

enum ClipboardSnapshot {
    Empty,
    Text(String),
    NonText,
}

fn try_clipboard_selection(cursor_pt: POINT, source_process: &str) -> Option<SelectionFact> {
    let _guard = CLIPBOARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let previous = snapshot_clipboard();
    let seq_before = unsafe { GetClipboardSequenceNumber() };

    wait_or_release_modifiers();
    send_copy_shortcut(is_terminal_process(source_process));

    let deadline = Instant::now() + Duration::from_millis(240);
    let mut seq_changed = false;
    while Instant::now() < deadline {
        if unsafe { GetClipboardSequenceNumber() } != seq_before {
            seq_changed = true;
            break;
        }
        thread::sleep(Duration::from_millis(4));
    }

    if !seq_changed {
        return None;
    }

    let copied = read_clipboard_text();
    restore_clipboard(previous);

    let text = copied?.trim().to_string();
    if text.is_empty() {
        return None;
    }

    Some(SelectionFact {
        text: truncate_chars(&text, MAX_TEXT_CHARS),
        context: String::new(),
        anchor_rect: None,
        cursor_pt,
        channel: SelectionChannel::Clipboard,
    })
}

pub fn replace_selection_text(replacement: &str) -> Result<(), String> {
    let _guard = CLIPBOARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let previous = snapshot_clipboard();

    if !open_clipboard_retry() {
        return Err("failed to open clipboard".to_string());
    }
    let write_ok = unsafe {
        let _ = EmptyClipboard();
        let res = set_unicode_text(replacement);
        if res.is_ok() {
            mark_clipboard_excluded();
        }
        let _ = CloseClipboard();
        res
    };
    if write_ok.is_err() {
        restore_clipboard(previous);
        return Err("failed to write replacement text to clipboard".to_string());
    }

    wait_or_release_modifiers();
    send_paste_shortcut();
    thread::sleep(Duration::from_millis(90));
    restore_clipboard(previous);
    Ok(())
}

fn wait_or_release_modifiers() {
    let candidates = [
        VK_LMENU,
        VK_RMENU,
        VK_MENU,
        VK_LSHIFT,
        VK_RSHIFT,
        VK_SHIFT,
        VK_LCONTROL,
        VK_RCONTROL,
        VK_CONTROL,
        VK_LWIN,
        VK_RWIN,
    ];
    let deadline = Instant::now() + Duration::from_millis(180);
    unsafe {
        while Instant::now() < deadline {
            if candidates.iter().all(|vk| GetAsyncKeyState(vk.0 as i32) >= 0) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let held: Vec<VIRTUAL_KEY> = candidates
            .iter()
            .copied()
            .filter(|vk| GetAsyncKeyState(vk.0 as i32) < 0)
            .collect();
        if !held.is_empty() {
            let mut inputs = Vec::with_capacity(held.len() + 2);
            inputs.push(key_input(VIRTUAL_KEY(0xFF), false));
            inputs.push(key_input(VIRTUAL_KEY(0xFF), true));
            for vk in held {
                inputs.push(key_input(vk, true));
            }
            SendInput(&inputs, size_of::<INPUT>() as i32);
            thread::sleep(Duration::from_millis(15));
        }
    }
}

#[allow(dead_code)]
fn send_select_all_shortcut() {
    let down = [key_input(VK_CONTROL, false), key_input(VK_A, false)];
    unsafe {
        SendInput(&down, size_of::<INPUT>() as i32);
    }
    thread::sleep(Duration::from_millis(15));
    let up = [key_input(VK_A, true), key_input(VK_CONTROL, true)];
    unsafe {
        SendInput(&up, size_of::<INPUT>() as i32);
    }
}

fn send_copy_shortcut(use_shift: bool) {
    let mut down = Vec::with_capacity(3);
    down.push(key_input(VK_CONTROL, false));
    if use_shift {
        down.push(key_input(VK_SHIFT, false));
    }
    down.push(key_input(VK_C, false));
    unsafe {
        SendInput(&down, size_of::<INPUT>() as i32);
    }
    thread::sleep(Duration::from_millis(15));
    let mut up = Vec::with_capacity(3);
    up.push(key_input(VK_C, true));
    if use_shift {
        up.push(key_input(VK_SHIFT, true));
    }
    up.push(key_input(VK_CONTROL, true));
    unsafe {
        SendInput(&up, size_of::<INPUT>() as i32);
    }
}

fn send_paste_shortcut() {
    let down = [key_input(VK_CONTROL, false), key_input(VK_V, false)];
    unsafe {
        SendInput(&down, size_of::<INPUT>() as i32);
    }
    thread::sleep(Duration::from_millis(15));
    let up = [key_input(VK_V, true), key_input(VK_CONTROL, true)];
    unsafe {
        SendInput(&up, size_of::<INPUT>() as i32);
    }
}

fn key_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if key_up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn open_clipboard_retry() -> bool {
    for _ in 0..8 {
        if unsafe { OpenClipboard(None).is_ok() } {
            return true;
        }
        thread::sleep(Duration::from_millis(8));
    }
    false
}

unsafe fn read_unicode_text_open() -> Option<String> {
    GetClipboardData(CF_UNICODETEXT.0 as u32).ok().and_then(|h| {
        let hmem = HGLOBAL(h.0);
        let ptr = GlobalLock(hmem) as *const u16;
        if ptr.is_null() {
            return None;
        }
        let mut len = 0usize;
        while len < 1_000_000 && *ptr.add(len) != 0 {
            len += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
        let _ = GlobalUnlock(hmem);
        Some(text)
    })
}

fn snapshot_clipboard() -> ClipboardSnapshot {
    if !open_clipboard_retry() {
        return ClipboardSnapshot::NonText;
    }
    unsafe {
        let snapshot = if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() {
            read_unicode_text_open()
                .map(ClipboardSnapshot::Text)
                .unwrap_or(ClipboardSnapshot::NonText)
        } else if CountClipboardFormats() > 0 {
            ClipboardSnapshot::NonText
        } else {
            ClipboardSnapshot::Empty
        };
        let _ = CloseClipboard();
        snapshot
    }
}

fn read_clipboard_text() -> Option<String> {
    if !open_clipboard_retry() {
        return None;
    }
    unsafe {
        let content = if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() {
            read_unicode_text_open()
        } else {
            None
        };
        let _ = CloseClipboard();
        content
    }
}

fn restore_clipboard(snapshot: ClipboardSnapshot) {
    let previous = match snapshot {
        ClipboardSnapshot::NonText => return,
        ClipboardSnapshot::Empty => None,
        ClipboardSnapshot::Text(text) => Some(text),
    };
    if !open_clipboard_retry() {
        return;
    }
    unsafe {
        let _ = EmptyClipboard();
        if let Some(text) = previous.as_deref() {
            let _ = set_unicode_text(text);
        }
        mark_clipboard_excluded();
        let _ = CloseClipboard();
    }
}

unsafe fn set_unicode_text(text: &str) -> Result<(), ()> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let bytes = wide.len() * size_of::<u16>();
    let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes).map_err(|_| ())?;
    let dst = GlobalLock(hmem) as *mut u16;
    if dst.is_null() {
        let _ = GlobalFree(Some(hmem));
        return Err(());
    }
    ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
    let _ = GlobalUnlock(hmem);
    if SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(hmem.0))).is_err() {
        let _ = GlobalFree(Some(hmem));
        return Err(());
    }
    Ok(())
}

unsafe fn mark_clipboard_excluded() {
    let monitor_fmt = RegisterClipboardFormatW(&HSTRING::from(
        "ExcludeClipboardContentFromMonitorProcessing",
    ));
    if monitor_fmt != 0 {
        let _ = set_dword_format(monitor_fmt, 1);
    }
    let history_fmt = RegisterClipboardFormatW(&HSTRING::from("CanIncludeInClipboardHistory"));
    if history_fmt != 0 {
        let _ = set_dword_format(history_fmt, 0);
    }
    let cloud_fmt = RegisterClipboardFormatW(&HSTRING::from("CanUploadToCloudClipboard"));
    if cloud_fmt != 0 {
        let _ = set_dword_format(cloud_fmt, 0);
    }
}

unsafe fn set_dword_format(format: u32, value: u32) -> Result<(), ()> {
    let hmem = GlobalAlloc(GMEM_MOVEABLE, size_of::<u32>()).map_err(|_| ())?;
    let dst = GlobalLock(hmem) as *mut u32;
    if dst.is_null() {
        let _ = GlobalFree(Some(hmem));
        return Err(());
    }
    *dst = value;
    let _ = GlobalUnlock(hmem);
    if SetClipboardData(format, Some(HANDLE(hmem.0))).is_err() {
        let _ = GlobalFree(Some(hmem));
        return Err(());
    }
    Ok(())
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => s[..idx].to_string(),
        None => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_all_windows_terminals() {
        for proc_name in [
            "windowsterminal.exe",
            "cmd.exe",
            "powershell.exe",
            "pwsh.exe",
            "conhost.exe",
            "openconsole.exe",
            "putty.exe",
            "wsl.exe",
            "alacritty.exe",
            "wezterm-gui.exe",
        ] {
            assert!(is_terminal_process(proc_name), "expected terminal: {proc_name}");
        }
        assert!(!is_terminal_process("notepad.exe"));
        assert!(!is_terminal_process("chrome.exe"));
    }
}
