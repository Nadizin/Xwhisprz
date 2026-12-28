use once_cell::sync::Lazy;
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub fn set_app_user_model_id(_id: &str) {}

fn autostart_desktop_path() -> Option<PathBuf> {
    let config_base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|s| !s.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(config_base.join("autostart").join("xwhisprz.desktop"))
}

pub fn is_autostart_enabled() -> bool {
    autostart_desktop_path()
        .map(|p| p.is_file())
        .unwrap_or(false)
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let path = autostart_desktop_path()
        .ok_or_else(|| "Não foi possível resolver a pasta de autostart do usuário.".to_string())?;
    if enabled {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Falha ao criar pasta de autostart: {e}"))?;
        }
        let exe = std::env::var("APPIMAGE")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                std::env::current_exe()
                    .ok()
                    .and_then(|p| p.to_str().map(|s| s.to_string()))
            })
            .ok_or_else(|| "Falha ao obter caminho do executável.".to_string())?;
        let escaped_exe = exe.replace('\\', "\\\\").replace('"', "\\\"");
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=Xwhisprz\nExec=\"{escaped_exe}\" --minimized\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
        );
        fs::write(&path, content)
            .map_err(|e| format!("Falha ao gravar arquivo de autostart: {e}"))?;
        Ok(())
    } else {
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Falha ao remover arquivo de autostart: {e}")),
        }
    }
}

fn pid_lock_path() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("xwhisprz.pid")
}

/// Ensures only one instance runs via a PID file under $XDG_RUNTIME_DIR or /tmp.
pub fn acquire_single_instance(_mutex_name: &str, _window_title: &str) -> Option<isize> {
    let path = pid_lock_path();
    if let Ok(content) = fs::read_to_string(&path) {
        if let Ok(pid) = content.trim().parse::<u32>() {
            if pid != std::process::id() && PathBuf::from(format!("/proc/{pid}")).exists() {
                return None;
            }
        }
    }
    let _ = fs::write(&path, std::process::id().to_string());
    Some(1)
}

/// Tracks a child PID and terminates it cleanly when dropped.
pub struct JobGuard(AtomicU32);

impl JobGuard {
    pub fn new() -> Option<Self> {
        Some(Self(AtomicU32::new(0)))
    }

    pub fn assign_pid(&self, pid: u32) {
        self.0.store(pid, Ordering::SeqCst);
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        let pid = self.0.load(Ordering::SeqCst);
        if pid == 0 {
            return;
        }
        let pid_str = pid.to_string();
        let _ = Command::new("kill")
            .args(["-TERM", &pid_str])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        thread::sleep(Duration::from_millis(120));
        if PathBuf::from(format!("/proc/{pid}")).exists() {
            let _ = Command::new("kill")
                .args(["-KILL", &pid_str])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

pub fn apply_no_activate(_hwnd_raw: isize) {}
pub fn show_pill_no_activate(_hwnd_raw: isize, _x: i32, _y: i32) {}
pub fn hide_pill(_hwnd_raw: isize) {}

pub fn get_cursor_monitor_work_area() -> (i32, i32, i32, i32) {
    (0, 0, 1920, 1040)
}

fn is_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}

pub fn get_clipboard_text() -> Option<String> {
    let candidates: &[(&str, &[&str])] = if is_wayland() {
        &[
            ("wl-paste", &["--no-newline"]),
            ("xclip", &["-selection", "clipboard", "-o"]),
            ("xsel", &["--clipboard", "--output"]),
        ]
    } else {
        &[
            ("xclip", &["-selection", "clipboard", "-o"]),
            ("xsel", &["--clipboard", "--output"]),
            ("wl-paste", &["--no-newline"]),
        ]
    };

    for (cmd, args) in candidates {
        if let Ok(out) = Command::new(cmd).args(*args).output() {
            if out.status.success() {
                return Some(String::from_utf8_lossy(&out.stdout).to_string());
            }
        }
    }
    None
}

pub fn set_clipboard_text(text: &str) -> bool {
    let candidates: &[(&str, &[&str])] = if is_wayland() {
        &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    } else {
        &[
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
            ("wl-copy", &[]),
        ]
    };

    for (cmd, args) in candidates {
        let Ok(mut child) = Command::new(cmd)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        if let Ok(status) = child.wait() {
            if status.success() {
                return true;
            }
        }
    }
    false
}

static CLIPBOARD_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

fn send_ctrl_v() {
    if is_wayland() {
        let _ = Command::new("wtype")
            .args(["-M", "ctrl", "-k", "v", "-m", "ctrl"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    } else {
        let _ = Command::new("xdotool")
            .args(["key", "--clearmodifiers", "ctrl+v"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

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
    set_hotkey_suppressed(true);
    thread::sleep(Duration::from_millis(28));
    send_ctrl_v();
    thread::sleep(Duration::from_millis(48));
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

// ---------------- Global Hotkey (X11 query_keymap polling) ----------------

#[derive(Debug, Clone, Copy)]
pub enum HotkeyEvent {
    Toggle,
    HoldStart,
    HoldEnd,
    Cancel,
}

struct HookState {
    tokens: HashSet<String>,
    mode: String,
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
        }
    }
}

#[cfg(target_os = "linux")]
fn keysym_to_tokens(ks: u32) -> Vec<&'static str> {
    match ks {
        0xffe3 => vec!["lctrl", "ctrl"],
        0xffe4 => vec!["rctrl", "ctrl"],
        0xffe1 => vec!["lshift", "shift"],
        0xffe2 => vec!["rshift", "shift"],
        0xffe9 => vec!["lalt", "alt"],
        0xffea | 0xfe03 => vec!["ralt", "alt"],
        0xffeb | 0xffec => vec!["win"],
        0x0020 => vec!["space"],
        0xff1b => vec!["esc"],
        0xff0d => vec!["enter"],
        0xff09 => vec!["tab"],
        0xffaa => vec!["numpad_mul"],
        0xff63 => vec!["insert"],
        0xff13 => vec!["pause"],
        0xffbe => vec!["f1"],
        0xffbf => vec!["f2"],
        0xffc0 => vec!["f3"],
        0xffc1 => vec!["f4"],
        0xffc2 => vec!["f5"],
        0xffc3 => vec!["f6"],
        0xffc4 => vec!["f7"],
        0xffc5 => vec!["f8"],
        0xffc6 => vec!["f9"],
        0xffc7 => vec!["f10"],
        0xffc8 => vec!["f11"],
        0xffc9 => vec!["f12"],
        _ => Vec::new(),
    }
}

#[cfg(target_os = "linux")]
fn keysym_to_char_token(ks: u32) -> Option<String> {
    if (0x0061..=0x007a).contains(&ks) || (0x0030..=0x0039).contains(&ks) {
        return Some((ks as u8 as char).to_string());
    }
    if (0x0041..=0x005a).contains(&ks) {
        return Some((ks as u8 as char).to_ascii_lowercase().to_string());
    }
    None
}

fn is_modifier_token(tok: &str) -> bool {
    matches!(
        tok,
        "ctrl" | "rctrl" | "lctrl" | "alt" | "ralt" | "lalt" | "shift" | "rshift" | "lshift" | "win"
    )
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

    #[cfg(target_os = "linux")]
    thread::spawn(|| {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::ConnectionExt;

        let Ok((conn, _screen_num)) = x11rb::connect(None) else {
            return;
        };
        let setup = conn.setup();
        let min_kc = setup.min_keycode;
        let max_kc = setup.max_keycode;
        let count = max_kc.saturating_sub(min_kc).saturating_add(1);
        let Ok(cookie) = conn.get_keyboard_mapping(min_kc, count) else {
            return;
        };
        let Ok(map) = cookie.reply() else {
            return;
        };
        let per = map.keysyms_per_keycode as usize;
        if per == 0 {
            return;
        }

        let mut kc_tokens: Vec<Vec<String>> = vec![Vec::new(); 256];
        for i in 0..count as usize {
            let kc = (min_kc as usize) + i;
            if kc >= 256 {
                break;
            }
            let base = i * per;
            if base >= map.keysyms.len() {
                break;
            }
            let ks = map.keysyms[base];
            let mut toks: Vec<String> = keysym_to_tokens(ks).into_iter().map(String::from).collect();
            if toks.is_empty() {
                if let Some(c) = keysym_to_char_token(ks) {
                    toks.push(c);
                }
            }
            kc_tokens[kc] = toks;
        }

        loop {
            thread::sleep(Duration::from_millis(25));
            if HOOK_SUPPRESSED.load(Ordering::Relaxed) {
                continue;
            }
            let Ok(km_cookie) = conn.query_keymap() else {
                break;
            };
            let Ok(km) = km_cookie.reply() else {
                break;
            };

            let mut pressed: HashSet<String> = HashSet::new();
            for (byte_idx, &b) in km.keys.iter().enumerate() {
                if b == 0 {
                    continue;
                }
                for bit in 0..8 {
                    if (b & (1 << bit)) != 0 {
                        let kc = byte_idx * 8 + bit;
                        if kc < 256 {
                            for t in &kc_tokens[kc] {
                                pressed.insert(t.clone());
                            }
                        }
                    }
                }
            }

            let mut emit: Option<(Arc<dyn Fn(HotkeyEvent) + Send + Sync>, HotkeyEvent)> = None;
            if let Ok(mut guard) = HOOK_STATE.try_lock() {
                if let Some(st) = guard.as_mut() {
                    let esc_down = pressed.contains("esc");
                    if esc_down && st.is_recording.load(Ordering::Relaxed) {
                        if !st.combo_active {
                            emit = Some((st.callback.clone(), HotkeyEvent::Cancel));
                        }
                    } else {
                        let single_mod = st.tokens.len() == 1
                            && st.tokens.iter().all(|t| is_modifier_token(t));
                        let no_extra_key = if single_mod {
                            pressed.iter().all(|p| is_modifier_token(p))
                        } else {
                            true
                        };
                        let all_down = !st.tokens.is_empty() && st.tokens.is_subset(&pressed);
                        if all_down && no_extra_key && !st.combo_active {
                            let now = Instant::now();
                            if now.duration_since(st.last_trigger) >= Duration::from_millis(220) {
                                st.combo_active = true;
                                st.last_trigger = now;
                                let ev = if st.mode == "hold" {
                                    HotkeyEvent::HoldStart
                                } else {
                                    HotkeyEvent::Toggle
                                };
                                emit = Some((st.callback.clone(), ev));
                            }
                        } else if st.combo_active && !all_down {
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
    });
}

// ---------------- Native Linux File Dialogs (zenity / kdialog) ----------------

pub fn pick_media_file_dialog(_owner_hwnd: isize) -> Option<String> {
    if let Ok(out) = Command::new("zenity")
        .args([
            "--file-selection",
            "--title=Selecionar arquivo de áudio ou vídeo",
            "--file-filter=Áudio e Vídeo | *.mp3 *.wav *.m4a *.aac *.flac *.ogg *.opus *.mp4 *.mkv *.mov *.webm *.avi",
            "--file-filter=Todos os arquivos | *",
        ])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
        return None;
    }

    if let Ok(out) = Command::new("kdialog")
        .args([
            "--getopenfilename",
            ".",
            "*.mp3 *.wav *.m4a *.aac *.flac *.ogg *.opus *.mp4 *.mkv *.mov *.webm *.avi|Áudio e Vídeo",
        ])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

pub fn save_text_file_dialog(_owner_hwnd: isize, default_name: &str, ext: &str) -> Option<String> {
    let clean_ext = ext.trim_start_matches('.').to_lowercase();
    let filter = if clean_ext == "srt" {
        "Legenda SRT (*.srt) | *.srt"
    } else {
        "Arquivo de texto (*.txt) | *.txt"
    };
    if let Ok(out) = Command::new("zenity")
        .args([
            "--file-selection",
            "--save",
            "--confirm-overwrite",
            "--title=Salvar transcrição",
            &format!("--filename={default_name}"),
            &format!("--file-filter={filter}"),
        ])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
        return None;
    }

    if let Ok(out) = Command::new("kdialog")
        .args(["--getsavefilename", default_name])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}
