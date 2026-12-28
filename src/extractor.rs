use crate::layout::Bounds;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GlobalFree, HANDLE, HGLOBAL, POINT, RECT, RPC_E_CHANGED_MODE, S_FALSE, S_OK,};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,};
use windows::Win32::System::DataExchange::{
    CloseClipboard, CountClipboardFormats, EmptyClipboard, GetClipboardData,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData, CF_UNICODETEXT,};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationTextPattern, TextPatternRangeEndpoint_End,
    TextPatternRangeEndpoint_Start, TextUnit_Paragraph, UIA_TextPatternId,};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_A, VK_C, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU,
    VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_V,};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId,};
const MAX_TEXT_CHARS: usize = 4096;
const MAX_CONTEXT_CHARS: usize = 600;
const UIA_TIMEOUT: Duration = Duration::from_millis(300);
const MAX_ABANDONED_UIA_WORKERS: usize = 3;
struct UiaRequest {
    cursor_pt: POINT,
    reply: mpsc::SyncSender<Option<SelectionRead>>,}
struct UiaWorkerState {
    tx: Option<mpsc::Sender<UiaRequest>>, worker_id: u64,
    abandoned: usize,}
static UIA_WORKER: Mutex<UiaWorkerState> = Mutex::new(UiaWorkerState {
    tx: None, worker_id: 0,
    abandoned: 0,});
static CLIPBOARD_LOCK: Mutex<()> = Mutex::new(());
#[derive(Debug, Clone)]
pub struct SelectionFact {
    pub text: String,
    pub context: String,
    pub anchor_rect: Option<RECT>,
    pub cursor_pt: POINT,}

// A non-text selection must never authorize expanding a rewrite to the whole document.
enum SelectionRead {
    NoSelection,
    Unusable,
    Text(SelectionFact),
}

impl SelectionRead {
    fn from_uia(raw: &str, cursor_pt: POINT, source: &str, is_caret: impl FnOnce() -> bool) -> Self {
        // Check the range only for genuinely empty input, before normalization.
        if raw.is_empty() && is_caret() {
            return Self::NoSelection;
        }
        Self::from_text(raw, cursor_pt, source)
    }

    fn from_text(raw: &str, cursor_pt: POINT, source: &str) -> Self {
        let text = normalize_selection_text(raw, source);
        if text.is_empty() {
            return Self::Unusable;
        }
        Self::Text(SelectionFact {
            text: truncate_chars(&text, MAX_TEXT_CHARS),
            context: String::new(),
            anchor_rect: None,
            cursor_pt,
        })
    }

    fn from_clipboard(copied: Option<&str>, cursor_pt: POINT, source: &str) -> Self {
        match copied {
            Some(raw) => Self::from_text(raw, cursor_pt, source),
            None => Self::Unusable,
        }
    }

    fn into_text(self) -> Option<SelectionFact> {
        match self {
            Self::Text(fact) => Some(fact),
            _ => None,
        }
    }
}

pub fn prewarm_uia() {
    let mut state = UIA_WORKER.lock().unwrap_or_else(|e| e.into_inner());
    if state.tx.is_none() && state.abandoned < MAX_ABANDONED_UIA_WORKERS {
        state.worker_id = state.worker_id.wrapping_add(1);
        state.tx = Some(spawn_uia_worker());}}
pub fn current_cursor_pos() -> POINT {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);}
    pt}
pub fn monitor_layout_at(pt: POINT) -> (Bounds, f32) {
    unsafe {
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let (mut dx, mut dy) = (96u32, 96u32);
        let scale = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx > 0 {
            dx as f32 / 96.0
        } else {
            1.0};
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()};
        let work = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            Bounds {
                left: (mi.rcWork.left as f32 / scale).round() as i32, top: (mi.rcWork.top as f32 / scale).round() as i32, right: (mi.rcWork.right as f32 / scale).round() as i32,
                bottom: (mi.rcWork.bottom as f32 / scale).round() as i32,}
        } else {
            Bounds { left: 0, top: 0, right: 1920, bottom: 1040 }};
        (work, scale)}}
fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)}
fn is_list_or_heading(line: &str) -> bool {
    let t = line.trim_start();
    if ["- ", "* ", "• ", "· ", "> "].iter().any(|p| t.starts_with(p)) {
        return true;}
    let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
    digits > 0 && [". ", ") "].iter().any(|p| t[digits..].starts_with(p))}
fn normalize_selection_text(raw: &str, source: &str) -> String {
    // Word exposes paragraphs as CR through UIA, but as CRLF when copied.
    // Treat both (and Word's manual line break) like ordinary lines before reflow.
    if source == "winword.exe" && raw.contains(['\r', '\x0b']) {
        let lines = raw.replace("\r\n", "\n").replace(['\r', '\x0b'], "\n");
        return normalize_pdf_text(&lines);
    }
    normalize_pdf_text(raw)
}

pub fn normalize_pdf_text(raw: &str) -> String {
    // Trim before detecting hard breaks or indentation, regardless of input source.
    let raw = raw.trim();
    // UI Automation can put an object replacement character between web
    // blocks. Keep their boundaries and explicit lines out of PDF reflow.
    let lf;
    let raw = if raw.contains('\r') {
        lf = raw.replace("\r\n", "\n");
        lf.as_str()
    } else {
        raw
    };
    const HARD_BREAKS: [char; 4] = ['\u{fffc}', '\u{2028}', '\u{2029}', '\r'];
    if raw.contains(HARD_BREAKS) {
        return raw.split(HARD_BREAKS)
            .map(str::trim)
            .filter(|block| !block.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
    }
    if !raw.contains('\n') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut iter = raw.split('\n').peekable();
    while let Some(line) = iter.next() {
        let cur = line.trim_end();
        if cur.trim().is_empty() {
            if !out.ends_with("\n\n") && !out.is_empty() {
                out.push_str("\n\n");
            }
            continue;
        }
        let cur_t = cur.trim();
        let next_raw = iter.peek().copied().unwrap_or("");
        let next = next_raw.trim();
        if cur_t.ends_with('-') && cur_t.len() >= 2 && !next.is_empty() {
            let prev_c = cur_t[..cur_t.len() - 1].chars().next_back();
            let next_c = next.chars().next();
            if let (Some(pc), Some(nc)) = (prev_c, next_c) {
                if pc.is_ascii_alphabetic() && nc.is_ascii_lowercase() {
                    out.push_str(&cur_t[..cur_t.len() - 1]);
                    continue;
                }
            }
        }
        let keep_indent = cur.starts_with("    ") || cur.starts_with('\t');
        out.push_str(if keep_indent { cur } else { cur_t });
        if next.is_empty() {
            continue;
        }
        let ends_sentence = cur_t.ends_with(['.', '!', '?', ':', ';', '。', '！', '？', '：', '；']);
        let next_indent = next_raw.starts_with("    ") || next_raw.starts_with('\t');
        if ends_sentence || keep_indent || next_indent || is_list_or_heading(cur_t) || is_list_or_heading(next) {
            out.push('\n');
        } else {
            let lc = cur_t.chars().next_back();
            let fc = next.chars().next();
            let no_space = lc.map(is_cjk).unwrap_or(false) && fc.map(is_cjk).unwrap_or(false);
            if !no_space {
                out.push(' ');
            }
        }
    }
    let trimmed_end = out.trim_end().len();
    out.truncate(trimmed_end);
    if out.starts_with(|c: char| c.is_whitespace()) {
        out.trim_start().to_string()
    } else {
        out
    }
}
pub fn extract_selection(cursor_pt: POINT, allow_clipboard_fallback: bool) -> Option<SelectionFact> {
    if let Some(SelectionRead::Text(fact)) = try_uia_selection(cursor_pt) {
        return Some(fact);}
    if allow_clipboard_fallback {
        let proc_name = foreground_process_name();
        return copy_via_clipboard(cursor_pt, false, &proc_name, 240).into_text();}
    None}
pub fn extract_for_rewrite(cursor_pt: POINT) -> Option<SelectionFact> {
    let uia = try_uia_selection(cursor_pt);
    let source = foreground_process_name();
    resolve_rewrite(uia, is_terminal_process(&source), |select_all| {
        copy_via_clipboard(cursor_pt, select_all, &source, if select_all { 140 } else { 240 })
    })
}

fn resolve_rewrite(
    uia: Option<SelectionRead>, terminal: bool, mut copy: impl FnMut(bool) -> SelectionRead,
) -> Option<SelectionFact> {
    // A missing UIA response (e.g. timeout) is not evidence of an empty selection.
    let can_select_all = match uia {
        Some(SelectionRead::Text(fact)) => return Some(fact),
        Some(SelectionRead::Unusable) => return None,
        Some(SelectionRead::NoSelection) => !terminal,
        None => false,
    };
    match copy(false) {
        SelectionRead::NoSelection if can_select_all => copy(true).into_text(),
        selection => selection.into_text(),
    }
}

fn copy_via_clipboard(
    cursor_pt: POINT, select_all: bool, source: &str, timeout_ms: u64,
) -> SelectionRead {
    let _guard = CLIPBOARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let previous = snapshot_clipboard();
    wait_or_release_modifiers();
    if select_all {
        send_chord(&[VK_CONTROL, VK_A]);
        thread::sleep(Duration::from_millis(20));}
    let seq_before = unsafe { GetClipboardSequenceNumber() };
    if is_terminal_process(source) {
        send_chord(&[VK_CONTROL, VK_SHIFT, VK_C]);
    } else {
        send_chord(&[VK_CONTROL, VK_C]);}
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut backoff = 1u64;
    let mut changed = false;
    while Instant::now() < deadline {
        if unsafe { GetClipboardSequenceNumber() } != seq_before {
            changed = true;
            break;}
        thread::sleep(Duration::from_millis(backoff));
        backoff = (backoff * 2).min(4);}
    if !changed {
        return SelectionRead::NoSelection;}
    let copied = read_clipboard_text();
    restore_clipboard(previous);
    SelectionRead::from_clipboard(copied.as_deref(), cursor_pt, source)
}
fn foreground_process_name() -> String {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return String::new();}
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        process_name(pid)
    }
}
fn process_name(pid: u32) -> String {
    unsafe {
        if pid == 0 {
            return String::new();}
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();};
        let mut buf = [0u16; 512];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut size);
        let _ = CloseHandle(handle);
        if ok.is_err() || size == 0 {
            return String::new();}
        let full = String::from_utf16_lossy(&buf[..size as usize]);
        full.rsplit('\\').next().unwrap_or(&full).to_ascii_lowercase()}}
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
            | "wsl.exe")}
fn spawn_uia_worker() -> mpsc::Sender<UiaRequest> {
    let (tx, rx) = mpsc::channel::<UiaRequest>();
    thread::spawn(move || unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = hr == S_OK || hr == S_FALSE;
        if hr != S_OK && hr != S_FALSE && hr != RPC_E_CHANGED_MODE {
            return;}
        let uia: Option<IUIAutomation> = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok();
        while let Ok(req) = rx.recv() {
            let fact = uia.as_ref().and_then(|u| try_uia_selection_with(u, req.cursor_pt));
            let _ = req.reply.try_send(fact);}
        drop(uia);
        if should_uninit {
            CoUninitialize();}});
    tx}
fn try_uia_selection(cursor_pt: POINT) -> Option<SelectionRead> {
    let (tx, my_id) = {
        let mut state = UIA_WORKER.lock().unwrap_or_else(|e| e.into_inner());
        if state.tx.is_none() {
            if state.abandoned >= MAX_ABANDONED_UIA_WORKERS {
                return None;}
            state.worker_id = state.worker_id.wrapping_add(1);
            state.tx = Some(spawn_uia_worker());}
        (state.tx.as_ref()?.clone(), state.worker_id)};
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    if tx.send(UiaRequest { cursor_pt, reply: reply_tx }).is_err() {
        let mut state = UIA_WORKER.lock().unwrap_or_else(|e| e.into_inner());
        if state.worker_id == my_id {
            state.tx = None;}
        return None;}
    match reply_rx.recv_timeout(UIA_TIMEOUT) {
        Ok(fact) => fact,
        Err(err) => {
            let mut state = UIA_WORKER.lock().unwrap_or_else(|e| e.into_inner());
            if state.worker_id == my_id {
                state.tx = None;
                if matches!(err, mpsc::RecvTimeoutError::Timeout) {
                    state.abandoned += 1;}}
            None}}}
unsafe fn try_uia_selection_with(uia: &IUIAutomation, cursor_pt: POINT) -> Option<SelectionRead> {
    let elem = uia.GetFocusedElement().ok()?;
    let pattern: IUIAutomationTextPattern = elem.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
    let ranges = pattern.GetSelection().ok()?;
    let count = ranges.Length().ok()?;
    if count == 0 {
        return Some(SelectionRead::NoSelection);}
    let range = ranges.GetElement(0).ok()?;
    let raw = range.GetText(MAX_TEXT_CHARS as i32).ok()?.to_string();
    let source = elem.CurrentProcessId().map(|pid| process_name(pid as u32)).unwrap_or_default();
    let mut selection = SelectionRead::from_uia(&raw, cursor_pt, &source, || {
        count == 1 && matches!(range.CompareEndpoints(
            TextPatternRangeEndpoint_Start, &range, TextPatternRangeEndpoint_End,
        ), Ok(0))
    });
    let SelectionRead::Text(fact) = &mut selection else {
        return Some(selection);
    };
    fact.context = range
        .Clone()
        .ok()
        .and_then(|r| {
            r.ExpandToEnclosingUnit(TextUnit_Paragraph).ok()?;
            r.GetText((MAX_CONTEXT_CHARS + 200) as i32)
                .ok()
                .map(|b| truncate_chars(&normalize_selection_text(&b.to_string(), &source), MAX_CONTEXT_CHARS))})
        .filter(|ctx| !ctx.is_empty() && ctx != &fact.text)
        .unwrap_or_default();
    fact.anchor_rect = bounding_rect_from_range(&range);
    Some(selection)
}
unsafe fn bounding_rect_from_range(
    range: &windows::Win32::UI::Accessibility::IUIAutomationTextRange,
) -> Option<RECT> {
    let sa = range.GetBoundingRectangles().ok()?;
    if sa.is_null() {
        return None;}
    let rect = (|| {
        let count = SafeArrayGetUBound(sa, 1).ok()? - SafeArrayGetLBound(sa, 1).ok()? + 1;
        if count < 4 {
            return None;}
        let mut ptr_data: *mut c_void = ptr::null_mut();
        SafeArrayAccessData(sa, &mut ptr_data).ok()?;
        let slice = std::slice::from_raw_parts(ptr_data as *const f64, count as usize);
        let (mut l, mut t, mut r, mut b) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for c in slice.chunks_exact(4) {
            if c[2] > 0.0 && c[3] > 0.0 {
                l = l.min(c[0]);
                t = t.min(c[1]);
                r = r.max(c[0] + c[2]);
                b = b.max(c[1] + c[3]);}}
        let _ = SafeArrayUnaccessData(sa);
        (l.is_finite() && t.is_finite() && r > l && b > t).then(|| RECT {
            left: l.round() as i32, top: t.round() as i32, right: r.round() as i32,
            bottom: b.round() as i32,})
    })();
    let _ = SafeArrayDestroy(sa);
    rect}
enum ClipboardSnapshot {
    Empty,
    Text(String),
    NonText,}
pub fn write_clipboard_text(text: &str) -> Result<(), String> {
    let _guard = CLIPBOARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if !open_clipboard_retry() {
        return Err("Clipboard unavailable".to_string());}
    let res = unsafe {
        let _ = EmptyClipboard();
        let ok = set_unicode_text(text);
        let _ = CloseClipboard();
        ok};
    res.map_err(|_| "Clipboard write failed".to_string())}
pub fn replace_selection_text(replacement: &str) -> Result<(), String> {
    let _guard = CLIPBOARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let previous = snapshot_clipboard();
    if !open_clipboard_retry() {
        return Err("Clipboard unavailable".to_string());}
    let res = unsafe {
        let _ = EmptyClipboard();
        let ok = set_unicode_text(replacement);
        if ok.is_ok() {
            mark_clipboard_excluded();}
        let _ = CloseClipboard();
        ok};
    if res.is_err() {
        restore_clipboard(previous);
        return Err("Clipboard write failed".to_string());}
    wait_or_release_modifiers();
    send_chord(&[VK_CONTROL, VK_V]);
    thread::sleep(Duration::from_millis(90));
    restore_clipboard(previous);
    Ok(())}
fn wait_or_release_modifiers() {
    let cands = [
        VK_LMENU, VK_RMENU, VK_MENU, VK_LSHIFT, VK_RSHIFT, VK_SHIFT,
        VK_LCONTROL, VK_RCONTROL, VK_CONTROL, VK_LWIN, VK_RWIN,];
    let deadline = Instant::now() + Duration::from_millis(180);
    unsafe {
        while Instant::now() < deadline {
            if cands.iter().all(|vk| GetAsyncKeyState(vk.0 as i32) >= 0) {
                return;}
            thread::sleep(Duration::from_millis(8));}
        let held: Vec<VIRTUAL_KEY> = cands.into_iter().filter(|vk| GetAsyncKeyState(vk.0 as i32) < 0).collect();
        if !held.is_empty() {
            let mut inputs = Vec::with_capacity(held.len() + 2);
            inputs.push(key_input(VIRTUAL_KEY(0xFF), false));
            inputs.push(key_input(VIRTUAL_KEY(0xFF), true));
            for vk in held {
                inputs.push(key_input(vk, true));}
            SendInput(&inputs, size_of::<INPUT>() as i32);
            thread::sleep(Duration::from_millis(12));}}}
fn send_chord(keys: &[VIRTUAL_KEY]) {
    let down: Vec<INPUT> = keys.iter().map(|&k| key_input(k, false)).collect();
    let up: Vec<INPUT> = keys.iter().rev().map(|&k| key_input(k, true)).collect();
    unsafe {
        SendInput(&down, size_of::<INPUT>() as i32);}
    thread::sleep(Duration::from_millis(12));
    unsafe {
        SendInput(&up, size_of::<INPUT>() as i32);}}
fn key_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if key_up { KEYEVENTF_KEYUP } else { Default::default() },
                time: 0,
                dwExtraInfo: 0,},},}}
fn open_clipboard_retry() -> bool {
    for _ in 0..8 {
        if unsafe { OpenClipboard(None).is_ok() } {
            return true;}
        thread::sleep(Duration::from_millis(6));}
    false}
unsafe fn read_unicode_text_open() -> Option<String> {
    let h = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
    let hmem = HGLOBAL(h.0);
    let ptr = GlobalLock(hmem) as *const u16;
    if ptr.is_null() {
        return None;}
    let mut len = 0usize;
    while len < 1_000_000 && *ptr.add(len) != 0 {
        len += 1;}
    let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
    let _ = GlobalUnlock(hmem);
    Some(text)}
fn snapshot_clipboard() -> ClipboardSnapshot {
    if !open_clipboard_retry() {
        return ClipboardSnapshot::NonText;}
    unsafe {
        let s = if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() {
            read_unicode_text_open().map(ClipboardSnapshot::Text).unwrap_or(ClipboardSnapshot::NonText)
        } else if CountClipboardFormats() > 0 {
            ClipboardSnapshot::NonText
        } else {
            ClipboardSnapshot::Empty};
        let _ = CloseClipboard();
        s}}
fn read_clipboard_text() -> Option<String> {
    if !open_clipboard_retry() {
        return None;}
    unsafe {
        let text = IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32)
            .ok()
            .and_then(|_| read_unicode_text_open());
        let _ = CloseClipboard();
        text}}
fn restore_clipboard(snapshot: ClipboardSnapshot) {
    let prev = match snapshot {
        ClipboardSnapshot::NonText => return,
        ClipboardSnapshot::Empty => None,
        ClipboardSnapshot::Text(t) => Some(t),};
    if !open_clipboard_retry() {
        return;}
    unsafe {
        let _ = EmptyClipboard();
        if let Some(t) = prev.as_deref() {
            let _ = set_unicode_text(t);}
        mark_clipboard_excluded();
        let _ = CloseClipboard();}}
unsafe fn set_unicode_text(text: &str) -> Result<(), ()> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let bytes = wide.len() * size_of::<u16>();
    let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes).map_err(|_| ())?;
    let dst = GlobalLock(hmem) as *mut u16;
    if dst.is_null() {
        let _ = GlobalFree(Some(hmem));
        return Err(());}
    ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
    let _ = GlobalUnlock(hmem);
    if SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(hmem.0))).is_err() {
        let _ = GlobalFree(Some(hmem));
        return Err(());}
    Ok(())}
unsafe fn mark_clipboard_excluded() {
    for (name, val) in [
        ("ExcludeClipboardContentFromMonitorProcessing", 1u32),
        ("CanIncludeInClipboardHistory", 0u32),
        ("CanUploadToCloudClipboard", 0u32),
    ] {
        let fmt = RegisterClipboardFormatW(&HSTRING::from(name));
        if fmt != 0 {
            if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, size_of::<u32>()) {
                let dst = GlobalLock(hmem) as *mut u32;
                if !dst.is_null() {
                    *dst = val;
                    let _ = GlobalUnlock(hmem);
                    if SetClipboardData(fmt, Some(HANDLE(hmem.0))).is_err() {
                        let _ = GlobalFree(Some(hmem));}
                } else {
                    let _ = GlobalFree(Some(hmem));}}}}}
fn truncate_chars(s: &str, max_chars: usize) -> String {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => s[..idx].to_string(),
        None => s.to_string(),}}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::translator::{classify_query, TranslateMode};

    #[test]
    fn object_only_uia_selection_never_copies_selects_all_or_submits_rewrite() {
        let pt = POINT::default();
        for clipboard in [None, Some("\u{fffc}")] {
            let mut calls = Vec::new();
            let uia = SelectionRead::from_uia("\u{fffc}", pt, "winword.exe", || false);
            let rewrite = resolve_rewrite(Some(uia), false, |select_all| {
                calls.push(select_all);
                if select_all {
                    return SelectionRead::from_text("before \u{fffc} after", pt, "winword.exe");
                }
                SelectionRead::from_clipboard(clipboard, pt, "winword.exe")
            });
            assert!(calls.is_empty(), "unexpected copy for {clipboard:?}: {calls:?}");
            assert!(rewrite.is_none(), "must not send RewriteReady");
        }
    }

    #[test]
    fn only_a_collapsed_empty_uia_range_counts_as_a_caret() {
        let pt = POINT::default();
        let caret = SelectionRead::from_uia("", pt, "", || true);
        assert!(matches!(caret, SelectionRead::NoSelection));
        for raw in ["", " \r\n ", "\u{fffc}"] {
            let selected = SelectionRead::from_uia(raw, pt, "", || false);
            assert!(matches!(selected, SelectionRead::Unusable));
        }
    }

    #[test]
    fn unusable_clipboard_selection_stops_rewrite() {
        for clipboard in [None, Some("\u{fffc}"), Some(" \r\n\t")] {
            let rewrite = resolve_rewrite(Some(SelectionRead::NoSelection), false, |select_all| {
                assert!(!select_all, "must not select all for {clipboard:?}");
                SelectionRead::from_clipboard(clipboard, POINT::default(), "")
            });
            assert!(rewrite.is_none());
        }
    }

    #[test]
    fn only_confirmed_no_selection_allows_whole_document_rewrite_outside_terminals() {
        for (uia, terminal) in [(None, false), (Some(SelectionRead::NoSelection), true)] {
            let rewrite = resolve_rewrite(uia, terminal, |select_all| {
                assert!(!select_all);
                SelectionRead::NoSelection
            });
            assert!(rewrite.is_none());
        }
        let mut calls = Vec::new();
        let rewrite = resolve_rewrite(Some(SelectionRead::NoSelection), false, |select_all| {
            calls.push(select_all);
            if select_all {
                SelectionRead::from_text("whole document", POINT::default(), "")
            } else {
                SelectionRead::NoSelection
            }
        });
        assert_eq!(calls, [false, true]);
        assert_eq!(rewrite.unwrap().text, "whole document");
    }

    #[test]
    fn uia_and_clipboard_agree_on_text_and_translation_mode() {
        let pt = POINT::default();
        for (raw, expected, mode) in [
            ("archi-\r\ntecture\r", "architecture", TranslateMode::Dictionary),
            ("    machine\r\nlearning", "machine learning", TranslateMode::Dictionary),
            ("  first\u{fffc}second\r", "first\nsecond", TranslateMode::Standard),
            ("\tfirst\rsecond  ", "first\nsecond", TranslateMode::Standard),
        ] {
            let selected = SelectionRead::from_uia(raw, pt, "", || false);
            let uia = resolve_rewrite(Some(selected), false, |_| {
                panic!("usable UIA text should not require copying")
            }).unwrap();
            let clipboard = resolve_rewrite(None, false, |select_all| {
                assert!(!select_all);
                SelectionRead::from_clipboard(Some(raw), pt, "")
            }).unwrap();
            for fact in [uia, clipboard] {
                assert_eq!(fact.text, expected, "input: {raw:?}");
                assert_eq!(classify_query(&fact.text), mode, "input: {raw:?}");
            }
        }
    }

    #[test]
    fn word_uia_paragraphs_match_clipboard_reflow() {
        let pt = POINT::default();
        for (raw, expected) in [
            ("archi-\rtecture\r", "architecture"),
            ("    machine\rlearning\r", "machine learning"),
            ("archi-\x0btecture", "architecture"),
            ("machine\rlearning", "machine learning"),
        ] {
            let clipboard = raw.replace('\r', "\r\n");
            for result in [
                SelectionRead::from_uia(raw, pt, "winword.exe", || false),
                SelectionRead::from_clipboard(Some(&clipboard), pt, "winword.exe"),
            ] {
                let fact = result.into_text().unwrap();
                assert_eq!(fact.text, expected, "input: {raw:?}");
                assert_eq!(classify_query(&fact.text), TranslateMode::Dictionary);
            }
        }
    }

    #[test]
    fn word_reflow_preserves_structural_boundaries() {
        assert_eq!(normalize_selection_text("Title\u{fffc}Yesterday\rNews", "winword.exe"), "Title\nYesterday\nNews");
        assert_eq!(normalize_selection_text("Done.\rNext\r\rNew paragraph", "winword.exe"), "Done.\nNext\n\nNew paragraph");
        assert_eq!(normalize_selection_text("one\rtwo", "browser.exe"), "one\ntwo");
    }

    #[test]
    fn recognizes_all_windows_terminals() {
        for p in [
            "windowsterminal.exe", "cmd.exe", "powershell.exe", "pwsh.exe",
            "conhost.exe", "openconsole.exe", "putty.exe", "wsl.exe",
            "alacritty.exe", "wezterm-gui.exe",
        ] {
            assert!(is_terminal_process(p), "expected terminal: {p}");}
        assert!(!is_terminal_process("notepad.exe"));
        assert!(!is_terminal_process("chrome.exe"));}
    #[test]
    fn preserves_web_selection_boundaries() {
        let selection = "Latest from our changelog\u{fffc}Yesterday\r\n\
                         Secret scanning adds Anthropic and Baseten detectors\
                         \u{fffc}3 days ago\r\nAutomations cron trigger\u{fffc}View changelog →";
        assert_eq!(
            normalize_pdf_text(selection),
            "Latest from our changelog\nYesterday\nSecret scanning adds Anthropic and Baseten detectors\n\
             3 days ago\nAutomations cron trigger\nView changelog →"
        );
        assert_eq!(normalize_pdf_text("一\u{fffc}二\u{2028}三\u{2029}四"), "一\n二\n三\n四");
        assert_eq!(normalize_pdf_text("a\u{fffc}b"), "a\nb");
    }

    #[test]
    fn ignores_empty_objects_and_keeps_literal_obj() {
        assert_eq!(normalize_pdf_text("\u{fffc}  \r\n\u{fffc}"), "");
        assert_eq!(
            normalize_pdf_text("\u{fffc}OBJ file \r\n\u{fffc} \u{fffc}\n model.obj\u{fffc}"),
            "OBJ file\nmodel.obj"
        );
        assert_eq!(normalize_pdf_text("archi-\r\ntecture"), "architecture");
    }

    #[test]
    fn normalizes_pdf_hyphenation_paragraphs_and_cjk() {
        let academic = "Transformer archi-\ntectures achieve remark-\nable accuracy on\nmachine translation.\n\nSecond para-\ngraph starts here.";
        assert_eq!(
            normalize_pdf_text(academic),
            "Transformer architectures achieve remarkable accuracy on machine translation.\n\nSecond paragraph starts here.");
        assert_eq!(normalize_pdf_text("中文断\n行拼接测试。\n下一句开始。"), "中文断行拼接测试。\n下一句开始。");
        assert_eq!(normalize_pdf_text("Items:\n- first item\n- second item"), "Items:\n- first item\n- second item");
        assert_eq!(normalize_pdf_text("well-\nKnown compound"), "well- Known compound");}}
