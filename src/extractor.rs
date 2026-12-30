use crate::layout::Bounds;
use std::ffi::c_void;
use std::mem::size_of;
use std::ops::ControlFlow;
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
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern,
    TextUnit_Paragraph, UIA_TextPatternId, UIA_WindowControlTypeId,};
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
const SETTLE_FRAME: Duration = Duration::from_millis(16);
const MAX_ABANDONED_UIA_WORKERS: usize = 3;
#[derive(Default)]
struct UiaProbe {
    fact: Option<SelectionFact>,
    saw_text_pattern: bool,}
struct UiaRequest {
    cursor_pt: POINT,
    reply: mpsc::SyncSender<UiaProbe>,}
struct UiaWorkerState {
    tx: Option<mpsc::Sender<UiaRequest>>, worker_id: u64,
    abandoned: usize,}
static UIA_WORKER: Mutex<UiaWorkerState> = Mutex::new(UiaWorkerState {
    tx: None, worker_id: 0,
    abandoned: 0,});
static CLIPBOARD_LOCK: Mutex<()> = Mutex::new(());
#[derive(Debug, Clone, PartialEq)]
pub struct SelectionFact {
    pub text: String,
    pub context: String,
    pub anchor_rect: Option<RECT>,
    pub cursor_pt: POINT,}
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
pub fn normalize_pdf_text(raw: &str) -> String {
    if !raw.contains('\n') && !raw.contains('\r') {
        return raw.trim().to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut iter = raw.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).peekable();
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
    if let Some(mut fact) = try_uia_selection(cursor_pt) {
        fact.text = normalize_pdf_text(&fact.text);
        return Some(fact);}
    if allow_clipboard_fallback {
        let proc_name = foreground_process_name();
        return copy_via_clipboard(cursor_pt, false, is_terminal_process(&proc_name), 240);}
    None}
pub fn extract_drag_selection(cursor_pt: POINT, text_cursor: bool) -> Option<SelectionFact> {
    let first = try_uia_probe(cursor_pt);
    if let Some(mut fact) = first.fact {
        fact.text = normalize_pdf_text(&fact.text);
        return Some(fact);}
    thread::sleep(SETTLE_FRAME);
    let second = try_uia_probe(cursor_pt);
    if let Some(mut fact) = second.fact {
        fact.text = normalize_pdf_text(&fact.text);
        return Some(fact);}
    let in_text_surface = text_cursor || first.saw_text_pattern || second.saw_text_pattern;
    if in_text_surface && !is_terminal_process(&foreground_process_name()) {
        return copy_via_clipboard(cursor_pt, false, false, 140);}
    None}
pub fn extract_for_rewrite(cursor_pt: POINT) -> Option<SelectionFact> {
    if let Some(fact) = extract_selection(cursor_pt, true) {
        if !fact.text.trim().is_empty() {
            return Some(fact);}}
    if is_terminal_process(&foreground_process_name()) {
        return None;}
    copy_via_clipboard(cursor_pt, true, false, 140)}
fn copy_via_clipboard(
    cursor_pt: POINT, select_all: bool, terminal_shift: bool, timeout_ms: u64,
) -> Option<SelectionFact> {
    let _guard = CLIPBOARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let previous = snapshot_clipboard();
    wait_or_release_modifiers();
    if select_all {
        send_chord(&[VK_CONTROL, VK_A]);
        thread::sleep(Duration::from_millis(20));}
    let seq_before = unsafe { GetClipboardSequenceNumber() };
    if terminal_shift {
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
        return None;}
    let copied = read_clipboard_text();
    restore_clipboard(previous);
    let text = normalize_pdf_text(copied?.trim());
    if text.is_empty() {
        return None;}
    Some(SelectionFact {
        text: truncate_chars(&text, MAX_TEXT_CHARS), context: String::new(), anchor_rect: None,
        cursor_pt,})}
fn foreground_process_name() -> String {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return String::new();}
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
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
            let probe = uia
                .as_ref()
                .map(|u| try_uia_probe_with(u, req.cursor_pt))
                .unwrap_or_default();
            let _ = req.reply.try_send(probe);}
        drop(uia);
        if should_uninit {
            CoUninitialize();}});
    tx}
fn try_uia_selection(cursor_pt: POINT) -> Option<SelectionFact> {
    try_uia_probe(cursor_pt).fact}
fn try_uia_probe(cursor_pt: POINT) -> UiaProbe {
    let (tx, my_id) = {
        let mut state = UIA_WORKER.lock().unwrap_or_else(|e| e.into_inner());
        if state.tx.is_none() {
            if state.abandoned >= MAX_ABANDONED_UIA_WORKERS {
                return UiaProbe::default();}
            state.worker_id = state.worker_id.wrapping_add(1);
            state.tx = Some(spawn_uia_worker());}
        (match state.tx.as_ref() {
            Some(t) => t.clone(),
            None => return UiaProbe::default(),
        }, state.worker_id)};
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    if tx.send(UiaRequest { cursor_pt, reply: reply_tx }).is_err() {
        let mut state = UIA_WORKER.lock().unwrap_or_else(|e| e.into_inner());
        if state.worker_id == my_id {
            state.tx = None;}
        return UiaProbe::default();}
    match reply_rx.recv_timeout(UIA_TIMEOUT) {
        Ok(probe) => probe,
        Err(err) => {
            let mut state = UIA_WORKER.lock().unwrap_or_else(|e| e.into_inner());
            if state.worker_id == my_id {
                state.tx = None;
                if matches!(err, mpsc::RecvTimeoutError::Timeout) {
                    state.abandoned += 1;}}
            UiaProbe::default()}}}
unsafe fn try_uia_probe_with(uia: &IUIAutomation, cursor_pt: POINT) -> UiaProbe {
    let mut saw_text_pattern = false;
    if let Ok(elem) = uia.GetFocusedElement() {
        let probe = probe_ancestors(uia, elem, cursor_pt);
        if probe.fact.is_some() {
            return probe;
        }
        saw_text_pattern |= probe.saw_text_pattern;
    }
    if let Ok(elem) = uia.ElementFromPoint(cursor_pt) {
        let probe = probe_ancestors(uia, elem, cursor_pt);
        return UiaProbe {
            fact: probe.fact,
            saw_text_pattern: saw_text_pattern || probe.saw_text_pattern,
        };
    }
    UiaProbe { fact: None, saw_text_pattern }
}

unsafe fn same_process_ancestors(
    uia: &IUIAutomation,
    start: IUIAutomationElement,
) -> impl Iterator<Item = IUIAutomationElement> + '_ {
    let start_pid = start.CurrentProcessId().ok();
    let walker = uia.ControlViewWalker().ok();
    std::iter::successors(Some(start), move |cur| {
        if cur.CurrentControlType().ok()? == UIA_WindowControlTypeId {
            return None;
        }
        let parent = walker.as_ref()?.GetParentElement(cur).ok()?;
        if parent.CurrentProcessId().ok() != start_pid {
            return None;
        }
        if uia.CompareElements(cur, &parent).is_ok_and(|same| same.as_bool()) {
            return None;
        }
        Some(parent)
    })
}

unsafe fn probe_ancestors(
    uia: &IUIAutomation,
    start: IUIAutomationElement,
    cursor_pt: POINT,
) -> UiaProbe {
    match same_process_ancestors(uia, start).try_fold(false, |saw_tp, elem| {
        let (fact, has_tp) = inspect_uia_element(&elem, cursor_pt);
        match fact {
            Some(f) => ControlFlow::Break(f),
            None => ControlFlow::Continue(saw_tp || has_tp),
        }
    }) {
        ControlFlow::Break(fact) => UiaProbe { fact: Some(fact), saw_text_pattern: true },
        ControlFlow::Continue(saw_tp) => UiaProbe { fact: None, saw_text_pattern: saw_tp },
    }
}

unsafe fn inspect_uia_element(
    elem: &IUIAutomationElement,
    cursor_pt: POINT,
) -> (Option<SelectionFact>, bool) {
    let Ok(pattern) = elem.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) else {
        return (None, false);
    };
    let Ok(ranges) = pattern.GetSelection() else {
        return (None, true);
    };
    if ranges.Length().unwrap_or(0) == 0 {
        return (None, true);
    }
    let Ok(range) = ranges.GetElement(0) else {
        return (None, true);
    };
    let Ok(bstr) = range.GetText(MAX_TEXT_CHARS as i32) else {
        return (None, true);
    };
    let text = bstr.to_string().trim().to_string();
    if text.is_empty() {
        return (None, true);
    }
    let context = range
        .Clone()
        .ok()
        .and_then(|r| {
            r.ExpandToEnclosingUnit(TextUnit_Paragraph).ok()?;
            r.GetText((MAX_CONTEXT_CHARS + 200) as i32)
                .ok()
                .map(|b| truncate_chars(b.to_string().trim(), MAX_CONTEXT_CHARS))})
        .filter(|ctx| !ctx.is_empty() && ctx != &text)
        .unwrap_or_default();
    let anchor_rect = bounding_rect_from_range(&range);
    (Some(SelectionFact { text, context, anchor_rect, cursor_pt }), true)}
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
    fn normalizes_pdf_hyphenation_paragraphs_and_cjk() {
        let academic = "Transformer archi-\ntectures achieve remark-\nable accuracy on\nmachine translation.\n\nSecond para-\ngraph starts here.";
        assert_eq!(
            normalize_pdf_text(academic),
            "Transformer architectures achieve remarkable accuracy on machine translation.\n\nSecond paragraph starts here.");
        assert_eq!(normalize_pdf_text("中文断\n行拼接测试。\n下一句开始。"), "中文断行拼接测试。\n下一句开始。");
        assert_eq!(normalize_pdf_text("Items:\n- first item\n- second item"), "Items:\n- first item\n- second item");
        assert_eq!(normalize_pdf_text("well-\nKnown compound"), "well- Known compound");}}
