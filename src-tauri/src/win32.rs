use once_cell::sync::Lazy;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HANDLE,
    HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VK_CONTROL, VK_ESCAPE, VK_F1, VK_F12, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU,
    VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_V,
};
use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, GetWindowLongPtrW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, SetWindowsHookExW, ShowWindow,
    TranslateMessage, UnhookWindowsHookEx, GWL_EXSTYLE, HC_ACTION, HWND_TOPMOST, KBDLLHOOKSTRUCT,
    MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_RESTORE,
    WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

const CF_UNICODETEXT: u32 = 13;
const AUTOSTART_RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const AUTOSTART_VALUE_NAME: &str = "Xwhisprz";

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

pub fn set_app_user_model_id(id: &str) {
    let w = wide(id);
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(w.as_ptr());
    }
}

pub fn is_autostart_enabled() -> bool {
    let subkey_w = wide(AUTOSTART_RUN_KEY);
    let value_w = wide(AUTOSTART_VALUE_NAME);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let open_status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        );
        if open_status != ERROR_SUCCESS {
            return false;
        }
        let status = RegQueryValueExW(
            hkey,
            value_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        RegCloseKey(hkey);
        status == ERROR_SUCCESS
    }
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let subkey_w = wide(AUTOSTART_RUN_KEY);
    let value_w = wide(AUTOSTART_VALUE_NAME);
    unsafe {
        if enabled {
            let exe_path = std::env::current_exe()
                .map_err(|e| format!("Falha ao obter caminho do executável: {e}"))?;
            let exe_str = exe_path
                .to_str()
                .ok_or_else(|| "Caminho do executável contém caracteres inválidos.".to_string())?;
            let clean_exe = exe_str.strip_prefix(r"\\?\").unwrap_or(exe_str);
            let cmd_val = format!("\"{clean_exe}\" --minimized");
            let data_w = wide(&cmd_val);
            let data_bytes = (data_w.len() * std::mem::size_of::<u16>()) as u32;

            let mut hkey: HKEY = std::ptr::null_mut();
            let create_status = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            );
            if create_status != ERROR_SUCCESS {
                return Err(format!(
                    "Falha ao abrir chave de inicialização do Windows (código {create_status})."
                ));
            }
            let set_status = RegSetValueExW(
                hkey,
                value_w.as_ptr(),
                0,
                REG_SZ,
                data_w.as_ptr() as *const u8,
                data_bytes,
            );
            RegCloseKey(hkey);
            if set_status != ERROR_SUCCESS {
                return Err(format!(
                    "Falha ao registrar inicialização automática (código {set_status})."
                ));
            }
            Ok(())
        } else {
            let mut hkey: HKEY = std::ptr::null_mut();
            let open_status = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut hkey,
            );
            if open_status == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            if open_status != ERROR_SUCCESS {
                return Err(format!(
                    "Falha ao abrir chave de inicialização do Windows (código {open_status})."
                ));
            }
            let del_status = RegDeleteValueW(hkey, value_w.as_ptr());
            RegCloseKey(hkey);
            if del_status == ERROR_SUCCESS || del_status == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(format!(
                    "Falha ao remover inicialização automática (código {del_status})."
                ))
            }
        }
    }
}

/// Ensures only one instance of Xwhisprz.exe runs. Returns Some(mutex_handle) if we are primary.
pub fn acquire_single_instance(mutex_name: &str, window_title: &str) -> Option<isize> {
    let name_w = wide(mutex_name);
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, name_w.as_ptr());
        if handle.is_null() {
            return None;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let title_w = wide(window_title);
            let existing = FindWindowW(std::ptr::null(), title_w.as_ptr());
            if !existing.is_null() {
                ShowWindow(existing, SW_RESTORE);
                SetForegroundWindow(existing);
            }
            CloseHandle(handle);
            return None;
        }
        Some(handle as isize)
    }
}

/// Windows Job Object that kills attached child processes when Xwhisprz.exe exits or crashes.
pub struct JobGuard(HANDLE);

unsafe impl Send for JobGuard {}
unsafe impl Sync for JobGuard {}

impl JobGuard {
    pub fn new() -> Option<Self> {
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                CloseHandle(job);
                return None;
            }
            Some(Self(job))
        }
    }

    pub fn assign_pid(&self, pid: u32) {
        unsafe {
            let proc_handle = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
            if !proc_handle.is_null() {
                let _ = AssignProcessToJobObject(self.0, proc_handle);
                CloseHandle(proc_handle);
            }
        }
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

pub fn apply_no_activate(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = hwnd_raw as HWND;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let new_style =
            style | (WS_EX_NOACTIVATE as isize) | (WS_EX_TOOLWINDOW as isize) | (WS_EX_TOPMOST as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_style);

        // Remove Windows 11 DWM rectangular border and forced corner rounding
        let no_round: u32 = 1; // DWMWCP_DONOTROUND
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &no_round as *const _ as *const _,
            std::mem::size_of::<u32>() as u32,
        );
        let no_border: u32 = 0xFFFF_FFFE; // DWMWA_COLOR_NONE
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            &no_border as *const _ as *const _,
            std::mem::size_of::<u32>() as u32,
        );

        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

pub fn show_pill_no_activate(hwnd_raw: isize, x: i32, y: i32) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = hwnd_raw as HWND;
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

pub fn hide_pill(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    unsafe {
        ShowWindow(hwnd_raw as HWND, SW_HIDE);
    }
}

/// Returns (left, top, right, bottom) work area of the monitor under the current cursor.
pub fn get_cursor_monitor_work_area() -> (i32, i32, i32, i32) {
    unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        let _ = GetCursorPos(&mut pt);
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            rcWork: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            },
            dwFlags: 0,
        };
        if GetMonitorInfoW(monitor, &mut info) != 0 {
            return (
                info.rcWork.left,
                info.rcWork.top,
                info.rcWork.right,
                info.rcWork.bottom,
            );
        }
        (0, 0, 1920, 1040)
    }
}

// ---------------- Clipboard & SendInput Injection ----------------

fn open_clipboard_retry() -> bool {
    for _ in 0..10 {
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            return true;
        }
        thread::sleep(Duration::from_millis(18));
    }
    false
}

pub fn get_clipboard_text() -> Option<String> {
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
            return None;
        }
        if !open_clipboard_retry() {
            return None;
        }
        let mut result = None;
        let handle = GetClipboardData(CF_UNICODETEXT);
        if !handle.is_null() {
            let ptr = GlobalLock(handle) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                result = Some(String::from_utf16_lossy(slice));
                GlobalUnlock(handle);
            }
        }
        CloseClipboard();
        result
    }
}

pub fn set_clipboard_text(text: &str) -> bool {
    let encoded: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let byte_len = encoded.len() * 2;
    unsafe {
        if !open_clipboard_retry() {
            return false;
        }
        EmptyClipboard();
        let hglobal = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if hglobal.is_null() {
            CloseClipboard();
            return false;
        }
        let ptr = GlobalLock(hglobal) as *mut u16;
        if ptr.is_null() {
            CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(encoded.as_ptr(), ptr, encoded.len());
        GlobalUnlock(hglobal);
        let ok = !SetClipboardData(CF_UNICODETEXT, hglobal).is_null();
        CloseClipboard();
        ok
    }
}

pub fn wait_modifiers_released(timeout_ms: u64) {
    let vks = [
        VK_CONTROL, VK_LCONTROL, VK_RCONTROL, VK_SHIFT, VK_LSHIFT, VK_RSHIFT, VK_MENU, VK_LMENU,
        VK_RMENU, VK_LWIN, VK_RWIN,
    ];
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        let any_down = vks
            .iter()
            .any(|&vk| unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 });
        if !any_down {
            return;
        }
        thread::sleep(Duration::from_millis(12));
    }
}

fn send_ctrl_v() {
    let make = |vk: u16, flags: u32| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [
        make(VK_CONTROL, 0),
        make(VK_V, 0),
        make(VK_V, KEYEVENTF_KEYUP),
        make(VK_CONTROL, KEYEVENTF_KEYUP),
    ];
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        );
    }
}

static CLIPBOARD_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

pub fn inject_text(text: &str, restore_clipboard: bool) -> bool {
    if text.is_empty() {
        return false;
    }
    let _guard = CLIPBOARD_LOCK.lock().ok();
    let prev = if restore_clipboard {
        get_clipboard_text()
    } else {
        None
    };

    if !set_clipboard_text(text) {
        return false;
    }
    wait_modifiers_released(350);
    set_hotkey_suppressed(true);
    thread::sleep(Duration::from_millis(24));
    send_ctrl_v();
    thread::sleep(Duration::from_millis(42));
    set_hotkey_suppressed(false);

    if let Some(prev_text) = prev {
        let injected = text.to_string();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(220));
            let _g = CLIPBOARD_LOCK.lock().ok();
            if get_clipboard_text().as_deref() == Some(injected.as_str()) {
                set_clipboard_text(&prev_text);
            }
        });
    }
    true
}

// ---------------- Global Low-Level Keyboard Hook ----------------

#[derive(Debug, Clone, Copy)]
pub enum HotkeyEvent {
    Toggle,
    HoldStart,
    HoldEnd,
    Cancel,
}

struct HookState {
    tokens: HashSet<String>,
    pressed: HashSet<String>,
    mode: String, // "toggle" | "hold"
    combo_active: bool,
    last_trigger: Instant,
    is_recording: Arc<AtomicBool>,
    callback: Arc<dyn Fn(HotkeyEvent) + Send + Sync>,
}

static HOOK_STATE: Lazy<Mutex<Option<HookState>>> = Lazy::new(|| Mutex::new(None));
static HOOK_SUPPRESSED: AtomicBool = AtomicBool::new(false);

pub fn set_hotkey_suppressed(suppressed: bool) {
    HOOK_SUPPRESSED.store(suppressed, Ordering::SeqCst);
    if suppressed {
        if let Ok(mut guard) = HOOK_STATE.lock() {
            if let Some(st) = guard.as_mut() {
                st.pressed.clear();
                st.combo_active = false;
            }
        }
    }
}

pub fn normalize_hotkey(hotkey: &str) -> String {
    let raw_parts: Vec<String> = hotkey
        .split('+')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    if raw_parts.is_empty() {
        return "rctrl".into();
    }

    // Standalone side-specific modifier hotkeys (e.g. Right Ctrl, Right Alt)
    if raw_parts.len() == 1 {
        return match raw_parts[0].as_str() {
            "rctrl" | "controlright" | "right_ctrl" => "rctrl".into(),
            "lctrl" | "controlleft" | "left_ctrl" => "lctrl".into(),
            "ralt" | "altright" | "alt_gr" | "altgr" | "right_alt" => "ralt".into(),
            "lalt" | "altleft" | "left_alt" => "lalt".into(),
            "rshift" | "shiftright" | "right_shift" => "rshift".into(),
            "lshift" | "shiftleft" | "left_shift" => "lshift".into(),
            "numpad_mul" | "numpadmultiply" | "num*" => "numpad_mul".into(),
            other => other.to_string(),
        };
    }

    let mut mods: HashSet<&str> = HashSet::new();
    let mut main_key = String::new();
    for p in raw_parts {
        match p.as_str() {
            "ctrl" | "control" | "lctrl" | "rctrl" | "controlleft" | "controlright" => {
                mods.insert("ctrl");
            }
            "shift" | "lshift" | "rshift" | "shiftleft" | "shiftright" => {
                mods.insert("shift");
            }
            "alt" | "lalt" | "ralt" | "alt_gr" | "altgr" | "altleft" | "altright" => {
                mods.insert("alt");
            }
            "win" | "cmd" | "super" | "meta" | "metaleft" | "metaright" => {
                mods.insert("win");
            }
            "numpadmultiply" | "num*" => {
                main_key = "numpad_mul".into();
            }
            other => main_key = other.to_string(),
        }
    }
    let mut out = Vec::new();
    for m in ["ctrl", "shift", "alt", "win"] {
        if mods.contains(m) {
            out.push(m.to_string());
        }
    }
    if !main_key.is_empty() {
        out.push(main_key);
    }
    if out.is_empty() {
        "rctrl".into()
    } else {
        out.join("+")
    }
}

pub fn format_hotkey_display(hotkey: &str) -> String {
    normalize_hotkey(hotkey)
        .split('+')
        .map(|p| match p {
            "rctrl" => "Ctrl Direito".to_string(),
            "lctrl" => "Ctrl Esquerdo".to_string(),
            "ralt" => "Alt Direito".to_string(),
            "lalt" => "Alt Esquerdo".to_string(),
            "rshift" => "Shift Direito".to_string(),
            "lshift" => "Shift Esquerdo".to_string(),
            "ctrl" => "Ctrl".to_string(),
            "shift" => "Shift".to_string(),
            "alt" => "Alt".to_string(),
            "win" => "Win".to_string(),
            "space" => "Space".to_string(),
            "enter" => "Enter".to_string(),
            "tab" => "Tab".to_string(),
            "esc" => "Esc".to_string(),
            "numpad_mul" => "Num *".to_string(),
            "insert" => "Insert".to_string(),
            "pause" => "Pause".to_string(),
            other => other.to_uppercase(),
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

fn vk_to_tokens(vk: u32) -> Vec<String> {
    let v = vk as u16;
    if v == VK_RCONTROL {
        return vec!["rctrl".into(), "ctrl".into()];
    }
    if v == VK_LCONTROL {
        return vec!["lctrl".into(), "ctrl".into()];
    }
    if v == VK_CONTROL {
        return vec!["ctrl".into()];
    }
    if v == VK_RMENU {
        return vec!["ralt".into(), "alt".into()];
    }
    if v == VK_LMENU {
        return vec!["lalt".into(), "alt".into()];
    }
    if v == VK_MENU {
        return vec!["alt".into()];
    }
    if v == VK_RSHIFT {
        return vec!["rshift".into(), "shift".into()];
    }
    if v == VK_LSHIFT {
        return vec!["lshift".into(), "shift".into()];
    }
    if v == VK_SHIFT {
        return vec!["shift".into()];
    }
    if v == VK_LWIN || v == VK_RWIN {
        return vec!["win".into()];
    }
    if v == VK_SPACE {
        return vec!["space".into()];
    }
    if v == VK_ESCAPE {
        return vec!["esc".into()];
    }
    if v == 0x0D {
        return vec!["enter".into()];
    }
    if v == 0x09 {
        return vec!["tab".into()];
    }
    if v == 0x6A {
        return vec!["numpad_mul".into()];
    }
    if v == 0x2D {
        return vec!["insert".into()];
    }
    if v == 0x13 {
        return vec!["pause".into()];
    }
    if v >= VK_F1 && v <= VK_F12 {
        return vec![format!("f{}", v - VK_F1 + 1)];
    }
    if (0x41..=0x5A).contains(&v) {
        return vec![(v as u8 as char).to_ascii_lowercase().to_string()];
    }
    if (0x30..=0x39).contains(&v) {
        return vec![(v as u8 as char).to_string()];
    }
    Vec::new()
}

fn is_modifier_token(tok: &str) -> bool {
    matches!(
        tok,
        "ctrl" | "rctrl" | "lctrl" | "alt" | "ralt" | "lalt" | "shift" | "rshift" | "lshift" | "win"
    )
}

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && !HOOK_SUPPRESSED.load(Ordering::Relaxed) {
        let info = &*(lparam as *const KBDLLHOOKSTRUCT);
        let msg = wparam as u32;
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

        let tokens = vk_to_tokens(info.vkCode);
        if !tokens.is_empty() {
            let mut emit: Option<(Arc<dyn Fn(HotkeyEvent) + Send + Sync>, HotkeyEvent)> = None;
            if let Ok(mut guard) = HOOK_STATE.try_lock() {
                if let Some(st) = guard.as_mut() {
                    if is_down && tokens.iter().any(|t| t == "esc") && st.is_recording.load(Ordering::Relaxed) {
                        emit = Some((st.callback.clone(), HotkeyEvent::Cancel));
                    } else if is_down {
                        for t in &tokens {
                            st.pressed.insert(t.clone());
                        }
                        let single_mod = st.tokens.len() == 1
                            && st.tokens.iter().all(|t| is_modifier_token(t));
                        let no_extra_key = if single_mod {
                            st.pressed.iter().all(|p| is_modifier_token(p))
                        } else {
                            true
                        };
                        if !st.tokens.is_empty()
                            && st.tokens.is_subset(&st.pressed)
                            && no_extra_key
                            && !st.combo_active
                        {
                            let now = Instant::now();
                            if now.duration_since(st.last_trigger) >= Duration::from_millis(180) {
                                st.combo_active = true;
                                st.last_trigger = now;
                                let ev = if st.mode == "hold" {
                                    HotkeyEvent::HoldStart
                                } else {
                                    HotkeyEvent::Toggle
                                };
                                emit = Some((st.callback.clone(), ev));
                            }
                        }
                    } else if is_up {
                        let any_in_hotkey = tokens.iter().any(|t| st.tokens.contains(t));
                        for t in &tokens {
                            st.pressed.remove(t);
                        }
                        if st.combo_active && any_in_hotkey {
                            st.combo_active = false;
                            if st.mode == "hold" {
                                emit = Some((st.callback.clone(), HotkeyEvent::HoldEnd));
                            }
                        }
                    }
                }
            }
            if let Some((cb, ev)) = emit {
                thread::spawn(move || cb(ev));
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

pub fn update_hotkey(hotkey: &str, mode: &str) {
    let norm = normalize_hotkey(hotkey);
    let tokens: HashSet<String> = norm.split('+').map(|s| s.to_string()).collect();
    if let Ok(mut guard) = HOOK_STATE.lock() {
        if let Some(st) = guard.as_mut() {
            st.tokens = tokens;
            st.mode = if mode == "hold" {
                "hold".into()
            } else {
                "toggle".into()
            };
            st.combo_active = false;
            st.pressed.clear();
        }
    }
}

pub fn start_hotkey_hook(
    hotkey: &str,
    mode: &str,
    is_recording: Arc<AtomicBool>,
    callback: Arc<dyn Fn(HotkeyEvent) + Send + Sync>,
) {
    let norm = normalize_hotkey(hotkey);
    let tokens: HashSet<String> = norm.split('+').map(|s| s.to_string()).collect();
    if let Ok(mut guard) = HOOK_STATE.lock() {
        *guard = Some(HookState {
            tokens,
            pressed: HashSet::new(),
            mode: if mode == "hold" {
                "hold".into()
            } else {
                "toggle".into()
            },
            combo_active: false,
            last_trigger: Instant::now() - Duration::from_secs(1),
            is_recording,
            callback,
        });
    }

    thread::spawn(|| unsafe {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), std::ptr::null_mut(), 0);
        if hook.is_null() {
            return;
        }
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        UnhookWindowsHookEx(hook);
    });
}

// ---------------- Native Windows Open/Save File Dialogs ----------------

pub fn pick_media_file_dialog(owner_hwnd: isize) -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    let mut file_buf = vec![0u16; 1024];
    // Double-NUL terminated UTF-16 filter pairs
    let filter_str = "Áudio e Vídeo\0*.mp3;*.wav;*.m4a;*.aac;*.flac;*.ogg;*.opus;*.mp4;*.mkv;*.mov;*.webm;*.avi\0Todos os arquivos\0*.*\0\0";
    let filter_w: Vec<u16> = filter_str.encode_utf16().collect();
    let title_w = wide("Selecionar arquivo de áudio ou vídeo");

    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner_hwnd as HWND;
        ofn.lpstrFilter = filter_w.as_ptr();
        ofn.lpstrFile = file_buf.as_mut_ptr();
        ofn.nMaxFile = file_buf.len() as u32;
        ofn.lpstrTitle = title_w.as_ptr();
        ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

        if GetOpenFileNameW(&mut ofn) != 0 {
            let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            let path = String::from_utf16_lossy(&file_buf[..len]);
            if !path.is_empty() {
                return Some(path);
            }
        }
    }
    None
}

pub fn save_text_file_dialog(owner_hwnd: isize, default_name: &str, ext: &str) -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OPENFILENAMEW,
    };

    let mut file_buf = vec![0u16; 1024];
    let def_w: Vec<u16> = default_name.encode_utf16().collect();
    let copy_len = def_w.len().min(file_buf.len() - 1);
    file_buf[..copy_len].copy_from_slice(&def_w[..copy_len]);

    let clean_ext = ext.trim_start_matches('.').to_lowercase();
    let filter_str = if clean_ext == "srt" {
        "Legenda SRT (*.srt)\0*.srt\0Todos os arquivos\0*.*\0\0"
    } else {
        "Arquivo de texto (*.txt)\0*.txt\0Todos os arquivos\0*.*\0\0"
    };
    let filter_w: Vec<u16> = filter_str.encode_utf16().collect();
    let def_ext_w = wide(&clean_ext);
    let title_w = wide("Salvar transcrição");

    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner_hwnd as HWND;
        ofn.lpstrFilter = filter_w.as_ptr();
        ofn.lpstrFile = file_buf.as_mut_ptr();
        ofn.nMaxFile = file_buf.len() as u32;
        ofn.lpstrDefExt = def_ext_w.as_ptr();
        ofn.lpstrTitle = title_w.as_ptr();
        ofn.Flags = OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR;

        if GetSaveFileNameW(&mut ofn) != 0 {
            let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            let path = String::from_utf16_lossy(&file_buf[..len]);
            if !path.is_empty() {
                return Some(path);
            }
        }
    }
    None
}
