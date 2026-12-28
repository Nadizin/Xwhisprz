mod audio;
mod config;
mod engine_bridge;
#[cfg(windows)]
mod win32;
#[cfg(not(windows))]
mod unix;

#[cfg(windows)]
use win32 as platform;
#[cfg(not(windows))]
use unix as platform;

use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::window::Color;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

use audio::{
    list_input_devices, list_output_devices as list_audio_output_devices, play_chime, trim_silence,
    AudioInputDevice, AudioRecorder, NUM_BARS,
};
use config::{AppConfig, ConfigStore, HistoryEntry};
use engine_bridge::EngineBridge;
use platform::{
    apply_no_activate, format_hotkey_display, hide_pill, inject_text, is_autostart_enabled,
    normalize_hotkey, set_app_user_model_id, set_autostart, set_clipboard_text,
    set_hotkey_suppressed, show_pill_no_activate, start_hotkey_hook, update_hotkey, HotkeyEvent,
};
#[cfg(windows)]
use win32::get_cursor_monitor_work_area;

const PILL_W: i32 = 364;
const PILL_H: i32 = 112;

fn theme_bg_color(theme: &str) -> Color {
    match theme {
        "light" => Color(245, 246, 248, 255),
        "midnight" => Color(9, 9, 11, 255),
        "amber" => Color(20, 18, 16, 255),
        "graphite" => Color(17, 18, 20, 255),
        _ => Color(14, 14, 16, 255), // mono
    }
}

fn is_valid_theme(theme: &str) -> bool {
    matches!(theme, "graphite" | "light" | "midnight" | "amber" | "mono")
}

#[derive(Clone)]
struct EngineStatusState {
    state: String,
    message: String,
    model_id: String,
    device: String,
    compute_type: String,
}

struct AppState {
    store: Mutex<ConfigStore>,
    recorder: Mutex<AudioRecorder>,
    is_recording: Arc<AtomicBool>,
    studio_recording: Arc<AtomicBool>,
    studio_is_system: Arc<AtomicBool>,
    busy_file_transcribe: Arc<AtomicBool>,
    exiting: Arc<AtomicBool>,
    last_activity: Mutex<Instant>,
    session_id: AtomicU64,
    partial_busy: Arc<AtomicBool>,
    bridge: Mutex<Option<Arc<EngineBridge>>>,
    hardware: Mutex<Value>,
    models: Mutex<Vec<Value>>,
    engine_status: Mutex<EngineStatusState>,
    base_dir: PathBuf,
    model_menu_items: Mutex<Vec<(String, CheckMenuItem<tauri::Wry>)>>,
    auto_menu_item: Mutex<Option<CheckMenuItem<tauri::Wry>>>,
    toggle_menu_item: Mutex<Option<MenuItem<tauri::Wry>>>,
}

fn short_model_name(state: &AppState, model_id: &str) -> String {
    if let Ok(models) = state.models.lock() {
        for m in models.iter() {
            if m.get("id").and_then(|v| v.as_str()) == Some(model_id) {
                if let Some(sn) = m.get("short_name").and_then(|v| v.as_str()) {
                    return sn.to_string();
                }
            }
        }
    }
    match model_id {
        "parakeet-tdt-0.6b-v3" => "Parakeet v3".into(),
        "whisper-large-v3-turbo" => "Large v3 Turbo".into(),
        "whisper-large-v3" => "Large v3".into(),
        "whisper-medium" => "Medium".into(),
        "whisper-small" => "Small".into(),
        "whisper-base" => "Base".into(),
        "whisper-tiny" => "Tiny".into(),
        "" => "Carregando".into(),
        other => other.to_string(),
    }
}

fn resolve_active_model_id(state: &AppState) -> String {
    let cfg = state.store.lock().map(|s| s.config.clone()).unwrap_or_default();
    if !cfg.auto_select_fastest && !cfg.selected_model.is_empty() {
        return cfg.selected_model;
    }
    state
        .hardware
        .lock()
        .ok()
        .and_then(|hw| hw.get("recommended_model_id").and_then(|v| v.as_str()).map(|s| s.to_string()))
        .unwrap_or_else(|| "parakeet-tdt-0.6b-v3".into())
}

fn touch_activity(state: &AppState) {
    if let Ok(mut t) = state.last_activity.lock() {
        *t = Instant::now();
    }
}

fn trigger_reload_if_unloaded(app: &AppHandle) {
    let state = app.state::<Arc<AppState>>();
    let should_reload = {
        if let Ok(mut es) = state.engine_status.lock() {
            if es.state == "unloaded" || es.state == "idle" {
                es.state = "loading".into();
                es.message = "Recarregando modelo em memória...".into();
                true
            } else {
                false
            }
        } else {
            false
        }
    };
    if !should_reload {
        return;
    }
    let target = resolve_active_model_id(&state);
    let pref = state
        .store
        .lock()
        .map(|s| s.config.device_preference.clone())
        .unwrap_or_else(|_| "auto".into());
    touch_activity(&state);
    let model_label = short_model_name(&state, &target);
    let _ = app.emit(
        "engine:status",
        json!({
            "state": "loading",
            "message": format!("Recarregando {model_label}..."),
            "model_id": target,
            "device": "",
            "compute_type": "",
            "model_label": model_label,
        }),
    );
    if let Some(bridge) = state.bridge.lock().ok().and_then(|b| b.clone()) {
        if let Err(err) = bridge.load_model(&target, &pref, true) {
            if let Ok(mut es) = state.engine_status.lock() {
                es.state = "error".into();
                es.message = err.clone();
            }
            let _ = app.emit(
                "engine:status",
                json!({
                    "state": "error",
                    "message": err,
                    "model_id": target,
                    "device": "",
                    "compute_type": "",
                    "model_label": model_label,
                }),
            );
        }
    }
}

struct BusyResetGuard(Arc<AtomicBool>);

impl Drop for BusyResetGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn pill_hwnd(app: &AppHandle) -> isize {
    #[cfg(windows)]
    {
        return app
            .get_webview_window("pill")
            .and_then(|w| w.hwnd().ok())
            .map(|h| h.0 as isize)
            .unwrap_or(0);
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        0
    }
}

#[allow(unused_variables)]
fn compute_pill_coords(app: &AppHandle, cfg: &AppConfig) -> (i32, i32) {
    if let Some([x, y]) = cfg.pill_position {
        return (x, y);
    }
    #[cfg(windows)]
    {
        let (left, _top, right, bottom) = get_cursor_monitor_work_area();
        let x = left + ((right - left) - PILL_W) / 2;
        let y = bottom - PILL_H - 24;
        return (x, y);
    }
    #[cfg(not(windows))]
    {
        if let Ok(Some(mon)) = app.primary_monitor() {
            let pos = mon.position();
            let size = mon.size();
            let x = pos.x + ((size.width as i32) - PILL_W) / 2;
            let y = pos.y + (size.height as i32) - PILL_H - 48;
            return (x, y);
        }
        let _ = app;
        let (left, _top, right, bottom) = platform::get_cursor_monitor_work_area();
        (left + ((right - left) - PILL_W) / 2, bottom - PILL_H - 24)
    }
}

fn sync_tray_checks(app: &AppHandle) {
    let state = app.state::<Arc<AppState>>();
    let (auto_fast, sel_id, hk) = state
        .store
        .lock()
        .map(|s| {
            (
                s.config.auto_select_fastest,
                s.config.selected_model.clone(),
                s.config.hotkey.clone(),
            )
        })
        .unwrap_or((true, String::new(), "ctrl+shift+space".into()));
    let rec = state.is_recording.load(Ordering::Relaxed);

    if let Ok(guard) = state.auto_menu_item.lock() {
        if let Some(ref item) = *guard {
            let _ = item.set_checked(auto_fast);
        }
    }
    if let Ok(guard) = state.model_menu_items.lock() {
        for (id, item) in guard.iter() {
            let _ = item.set_checked(!auto_fast && *id == sel_id);
        }
    }
    if let Ok(guard) = state.toggle_menu_item.lock() {
        if let Some(ref item) = *guard {
            let hk_disp = format_hotkey_display(&hk);
            let label = if rec {
                format!("Parar ditado ({hk_disp})")
            } else {
                format!("Iniciar ditado ({hk_disp})")
            };
            let _ = item.set_text(label);
        }
    };
}

fn show_pill_window(app: &AppHandle) {
    let state = app.state::<Arc<AppState>>();
    let cfg = state.store.lock().map(|s| s.config.clone()).unwrap_or_default();
    let (x, y) = compute_pill_coords(app, &cfg);
    #[cfg(windows)]
    {
        let hwnd = pill_hwnd(app);
        apply_no_activate(hwnd);
        show_pill_no_activate(hwnd, x, y);
    }
    #[cfg(not(windows))]
    {
        if let Some(win) = app.get_webview_window("pill") {
            let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
            let _ = win.set_always_on_top(true);
            let _ = win.show();
        }
    }
}

fn hide_pill_window(app: &AppHandle) {
    #[cfg(windows)]
    {
        let hwnd = pill_hwnd(app);
        hide_pill(hwnd);
    }
    #[cfg(not(windows))]
    {
        if let Some(win) = app.get_webview_window("pill") {
            let _ = win.hide();
        }
    }
}

fn shutdown_and_exit(app: &AppHandle) {
    let state = app.state::<Arc<AppState>>();
    if state.exiting.swap(true, Ordering::SeqCst) {
        return;
    }
    state.is_recording.store(false, Ordering::SeqCst);
    state.studio_recording.store(false, Ordering::SeqCst);
    state.studio_is_system.store(false, Ordering::SeqCst);
    state.session_id.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut rec) = state.recorder.lock() {
        let _ = rec.stop();
    }
    hide_pill_window(app);
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }

    let app_h = app.clone();
    thread::spawn(move || {
        let st = app_h.state::<Arc<AppState>>();
        let bridge_opt = st.bridge.lock().ok().and_then(|mut g| g.take());
        if let Some(bridge) = bridge_opt {
            bridge.shutdown();
        }
        app_h.exit(0);
    });
}

fn main_hwnd(app: &AppHandle) -> isize {
    #[cfg(windows)]
    {
        return app
            .get_webview_window("main")
            .and_then(|w| w.hwnd().ok())
            .map(|h| h.0 as isize)
            .unwrap_or(0);
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        0
    }
}

fn do_start_dictation(app: &AppHandle) {
    let state = app.state::<Arc<AppState>>();
    if state.is_recording.load(Ordering::SeqCst) || state.studio_recording.load(Ordering::SeqCst) {
        return;
    }

    let (eng_state, active_model) = state
        .engine_status
        .lock()
        .map(|es| (es.state.clone(), es.model_id.clone()))
        .unwrap_or(("idle".into(), String::new()));

    if eng_state == "error" || eng_state == "downloading" {
        let msg = if eng_state == "downloading" {
            "Aguarde o download do modelo terminar."
        } else {
            "Modelo com erro. Verifique a aba Modelos."
        };
        let label_id = if active_model.is_empty() {
            resolve_active_model_id(&state)
        } else {
            active_model.clone()
        };
        let _ = app.emit(
            "pill:state",
            json!({ "phase": "loading", "message": msg, "model_label": short_model_name(&state, &label_id) }),
        );
        show_pill_window(app);
        let app_hide = app.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(1600));
            let st = app_hide.state::<Arc<AppState>>();
            if !st.is_recording.load(Ordering::Relaxed) {
                hide_pill_window(&app_hide);
            }
        });
        return;
    }

    touch_activity(&state);
    if eng_state == "unloaded" || eng_state == "idle" {
        let app_reload = app.clone();
        thread::spawn(move || {
            trigger_reload_if_unloaded(&app_reload);
        });
    }

    let cfg = state.store.lock().map(|s| s.config.clone()).unwrap_or_default();
    let app_levels = app.clone();
    let on_levels: Arc<dyn Fn(f32, [f32; NUM_BARS], f64) + Send + Sync> =
        Arc::new(move |rms, bars, elapsed_s| {
            let _ = app_levels.emit(
                "pill:levels",
                json!({ "rms": rms, "bars": bars.to_vec(), "elapsed_s": elapsed_s }),
            );
        });

    let start_res = state
        .recorder
        .lock()
        .map_err(|_| "Audio lock error".to_string())
        .and_then(|mut rec| rec.start(cfg.input_device.as_deref(), on_levels));

    if let Err(err_msg) = start_res {
        if cfg.sound_feedback {
            play_chime("error");
        }
        let _ = app.emit(
            "pill:state",
            json!({ "phase": "error", "message": err_msg, "model_label": short_model_name(&state, &active_model) }),
        );
        show_pill_window(app);
        let app_hide = app.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(2200));
            hide_pill_window(&app_hide);
        });
        return;
    }

    let my_session = state.session_id.fetch_add(1, Ordering::SeqCst) + 1;
    state.is_recording.store(true, Ordering::SeqCst);
    state.partial_busy.store(false, Ordering::SeqCst);

    if cfg.sound_feedback {
        play_chime("start");
    }

    let display_model_id = if active_model.is_empty() {
        resolve_active_model_id(&state)
    } else {
        active_model
    };
    let model_label = short_model_name(&state, &display_model_id);
    let _ = app.emit(
        "pill:state",
        json!({ "phase": "listening", "model_label": model_label, "partial": "", "elapsed_s": 0.0 }),
    );
    let _ = app.emit("recording:state", json!({ "is_recording": true }));
    show_pill_window(app);
    sync_tray_checks(app);

    // Live streaming partial transcription loop
    if cfg.live_streaming_preview {
        let app_stream = app.clone();
        let lang = cfg.language.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_millis(480));
            let st = app_stream.state::<Arc<AppState>>();
            if !st.is_recording.load(Ordering::Relaxed)
                || st.session_id.load(Ordering::Relaxed) != my_session
            {
                break;
            }
            let ready_now = st
                .engine_status
                .lock()
                .map(|es| es.state == "ready")
                .unwrap_or(false);
            if !ready_now {
                continue;
            }
            if st.partial_busy.swap(true, Ordering::SeqCst) {
                continue;
            }
            let (snapshot, max_rms) = st
                .recorder
                .lock()
                .map(|r| (r.snapshot(), r.max_rms()))
                .unwrap_or_default();
            if snapshot.len() < 6400 || max_rms < 0.006 {
                st.partial_busy.store(false, Ordering::SeqCst);
                continue;
            }
            let bridge_opt = st.bridge.lock().ok().and_then(|b| b.clone());
            if let Some(bridge) = bridge_opt {
                if let Ok(resp) = bridge.transcribe(&snapshot, &lang, true) {
                    if st.is_recording.load(Ordering::Relaxed)
                        && st.session_id.load(Ordering::Relaxed) == my_session
                    {
                        if let Some(txt) = resp.get("text").and_then(|v| v.as_str()) {
                            if !txt.trim().is_empty() {
                                let _ = app_stream.emit("pill:partial", json!({ "text": txt.trim() }));
                            }
                        }
                    }
                }
            }
            st.partial_busy.store(false, Ordering::SeqCst);
        });
    }
}

fn do_cancel_dictation(app: &AppHandle) {
    let state = app.state::<Arc<AppState>>();
    if !state.is_recording.swap(false, Ordering::SeqCst) {
        return;
    }
    state.session_id.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut rec) = state.recorder.lock() {
        let _ = rec.stop();
    }
    let _ = app.emit("recording:state", json!({ "is_recording": false }));
    let _ = app.emit("pill:state", json!({ "phase": "hidden" }));
    hide_pill_window(app);
    sync_tray_checks(app);
}

fn do_stop_and_transcribe(app: &AppHandle) {
    let state = app.state::<Arc<AppState>>();
    if !state.is_recording.swap(false, Ordering::SeqCst) {
        return;
    }
    let my_session = state.session_id.fetch_add(1, Ordering::SeqCst) + 1;
    let audio = state
        .recorder
        .lock()
        .map(|mut rec| rec.stop())
        .unwrap_or_default();
    let cfg = state.store.lock().map(|s| s.config.clone()).unwrap_or_default();

    let _ = app.emit("recording:state", json!({ "is_recording": false }));
    sync_tray_checks(app);

    if cfg.sound_feedback {
        play_chime("stop");
    }

    if audio.len() < 2400 {
        let _ = app.emit("pill:state", json!({ "phase": "hidden" }));
        hide_pill_window(app);
        return;
    }

    touch_activity(&state);
    let trimmed = trim_silence(&audio);
    let duration_s = (trimmed.len() as f64) / 16_000.0;
    let _ = app.emit("pill:state", json!({ "phase": "transcribing" }));

    let app_tx = app.clone();
    thread::spawn(move || {
        trigger_reload_if_unloaded(&app_tx);
        let st = app_tx.state::<Arc<AppState>>();
        touch_activity(&st);
        let bridge_opt = st.bridge.lock().ok().and_then(|b| b.clone());
        let Some(bridge) = bridge_opt else {
            let _ = app_tx.emit(
                "pill:state",
                json!({ "phase": "error", "message": "Motor offline." }),
            );
            return;
        };

        let result = bridge.transcribe(&trimmed, &cfg.language, false);
        touch_activity(&st);
        match result {
            Ok(resp) => {
                if st.session_id.load(Ordering::Relaxed) != my_session {
                    return;
                }
                let text = resp
                    .get("text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let latency_ms = resp.get("latency_ms").and_then(|v| v.as_u64()).unwrap_or(0);
                let model_id = resp
                    .get("model_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let device = resp
                    .get("device")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();

                if text.is_empty() {
                    let _ = app_tx.emit("pill:state", json!({ "phase": "hidden" }));
                    hide_pill_window(&app_tx);
                    return;
                }

                let model_name = short_model_name(&st, &model_id);
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs_f64())
                    .unwrap_or(0.0);

                let entry = HistoryEntry {
                    timestamp: ts,
                    text: text.clone(),
                    model_id,
                    model_name: model_name.clone(),
                    device,
                    latency_ms,
                    audio_duration_s: (duration_s * 100.0).round() / 100.0,
                };
                if let Ok(mut store) = st.store.lock() {
                    store.add_history(entry.clone());
                    let _ = app_tx.emit("history:updated", store.history.clone());
                }

                if cfg.auto_paste {
                    inject_text(&text, cfg.restore_clipboard);
                } else {
                    set_clipboard_text(&text);
                }

                let _ = app_tx.emit(
                    "pill:state",
                    json!({
                        "phase": "done",
                        "text": text,
                        "latency_ms": latency_ms,
                        "model_label": model_name,
                    }),
                );

                thread::sleep(Duration::from_millis(820));
                if st.session_id.load(Ordering::Relaxed) == my_session
                    && !st.is_recording.load(Ordering::Relaxed)
                {
                    let _ = app_tx.emit("pill:state", json!({ "phase": "hidden" }));
                    hide_pill_window(&app_tx);
                }
            }
            Err(err) => {
                if cfg.sound_feedback {
                    play_chime("error");
                }
                let _ = app_tx.emit(
                    "pill:state",
                    json!({ "phase": "error", "message": err }),
                );
                thread::sleep(Duration::from_millis(1900));
                if st.session_id.load(Ordering::Relaxed) == my_session
                    && !st.is_recording.load(Ordering::Relaxed)
                {
                    hide_pill_window(&app_tx);
                }
            }
        }
    });
}

fn do_select_model(app: &AppHandle, model_id: String, auto_fastest: bool) -> Result<(), String> {
    let state = app.state::<Arc<AppState>>();
    let resolved = if auto_fastest || model_id.is_empty() {
        let mut rec = String::new();
        if let Ok(hw) = state.hardware.lock() {
            rec = hw
                .get("recommended_model_id")
                .and_then(|v| v.as_str())
                .unwrap_or("parakeet-tdt-0.6b-v3")
                .to_string();
        }
        if let Ok(mut store) = state.store.lock() {
            store.config.auto_select_fastest = true;
            store.config.selected_model.clear();
            store.save_config();
            let _ = app.emit("config:updated", store.config.clone());
        }
        rec
    } else {
        if let Ok(mut store) = state.store.lock() {
            store.config.auto_select_fastest = false;
            store.config.selected_model = model_id.clone();
            store.save_config();
            let _ = app.emit("config:updated", store.config.clone());
        }
        model_id
    };

    sync_tray_checks(app);
    let pref = state
        .store
        .lock()
        .map(|s| s.config.device_preference.clone())
        .unwrap_or_else(|_| "auto".into());
    let bridge = state
        .bridge
        .lock()
        .ok()
        .and_then(|b| b.clone())
        .ok_or_else(|| "Motor de transcrição ainda está inicializando.".to_string())?;
    let resp = bridge.load_model(&resolved, &pref, true)?;
    if resp.get("ok").and_then(|v| v.as_bool()) == Some(false) {
        let err = resp
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Falha ao trocar de modelo.");
        return Err(err.to_string());
    }
    Ok(())
}

fn spawn_engine_worker(app: AppHandle) {
    thread::spawn(move || {
        let state = app.state::<Arc<AppState>>();
        let app_ev = app.clone();
        let on_event: Arc<dyn Fn(Value) + Send + Sync> = Arc::new(move |val| {
            let ev_name = val.get("event").and_then(|v| v.as_str()).unwrap_or("");
            if ev_name == "engine_status" {
                let st_str = val.get("state").and_then(|v| v.as_str()).unwrap_or("idle").to_string();
                let msg = val.get("message").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let mid = val.get("model_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let dev = val.get("device").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let ct = val.get("compute_type").and_then(|v| v.as_str()).unwrap_or("").to_string();

                let state_ref = app_ev.state::<Arc<AppState>>();
                if let Ok(mut es) = state_ref.engine_status.lock() {
                    es.state = st_str.clone();
                    es.message = msg.clone();
                    es.model_id = mid.clone();
                    es.device = dev.clone();
                    es.compute_type = ct.clone();
                }

                // Refresh model cache badges and reset idle timer once a model finishes loading
                if st_str == "ready" {
                    touch_activity(&state_ref);
                    if let Some(bridge) = state_ref.bridge.lock().ok().and_then(|b| b.clone()) {
                        let app_ref = app_ev.clone();
                        thread::spawn(move || {
                            if let Ok(res) = bridge.refresh_models() {
                                if let Some(arr) = res.get("models").and_then(|v| v.as_array()) {
                                    let st2 = app_ref.state::<Arc<AppState>>();
                                    if let Ok(mut m) = st2.models.lock() {
                                        *m = arr.clone();
                                    }
                                    let _ = app_ref.emit("models:updated", arr);
                                }
                            }
                        });
                    }
                }

                let _ = app_ev.emit(
                    "engine:status",
                    json!({
                        "state": st_str,
                        "message": msg,
                        "model_id": mid,
                        "device": dev,
                        "compute_type": ct,
                        "model_label": short_model_name(&state_ref, &mid),
                    }),
                );
            }
        });

        let bridge = match EngineBridge::spawn(&state.base_dir, on_event) {
            Ok(b) => Arc::new(b),
            Err(e) => {
                if let Ok(mut es) = state.engine_status.lock() {
                    es.state = "error".into();
                    es.message = e.clone();
                }
                let _ = app.emit(
                    "engine:status",
                    json!({ "state": "error", "message": e, "model_id": "", "device": "", "compute_type": "" }),
                );
                return;
            }
        };

        if let Ok(mut guard) = state.bridge.lock() {
            *guard = Some(bridge.clone());
        }

        if let Ok(init_res) = bridge.init() {
            if let Some(hw) = init_res.get("hardware") {
                if let Ok(mut g) = state.hardware.lock() {
                    *g = hw.clone();
                }
                let _ = app.emit("hardware:updated", hw);
            }
            if let Some(models) = init_res.get("models").and_then(|v| v.as_array()) {
                if let Ok(mut m) = state.models.lock() {
                    *m = models.clone();
                }
                let _ = app.emit("models:updated", models);
            }
            let target = resolve_active_model_id(&state);
            let pref = state
                .store
                .lock()
                .map(|s| s.config.device_preference.clone())
                .unwrap_or_else(|_| "auto".into());
            let _ = bridge.load_model(&target, &pref, true);
        }
    });
}

// ---------------- Tauri Commands ----------------

#[tauri::command]
fn get_bootstrap_state(state: State<'_, Arc<AppState>>) -> Value {
    let (mut config, history) = state
        .store
        .lock()
        .map(|s| (s.config.clone(), s.history.clone()))
        .unwrap_or_default();
    config.launch_at_startup = is_autostart_enabled();
    let hardware = state.hardware.lock().map(|h| h.clone()).unwrap_or(json!(null));
    let models = state.models.lock().map(|m| m.clone()).unwrap_or_default();
    let es = state
        .engine_status
        .lock()
        .map(|e| e.clone())
        .unwrap_or(EngineStatusState {
            state: "loading".into(),
            message: "Inicializando motor...".into(),
            model_id: String::new(),
            device: String::new(),
            compute_type: String::new(),
        });
    json!({
        "config": config,
        "history": history,
        "hardware": hardware,
        "models": models,
        "engine_status": {
            "state": es.state,
            "message": es.message,
            "model_id": es.model_id,
            "device": es.device,
            "compute_type": es.compute_type,
            "model_label": short_model_name(&state, &es.model_id),
        },
        "is_recording": state.is_recording.load(Ordering::Relaxed),
        "microphones": list_input_devices(),
        "output_devices": list_audio_output_devices(),
    })
}

#[tauri::command(rename_all = "snake_case")]
fn select_model(app: AppHandle, model_id: String, auto_fastest: bool) -> Result<(), String> {
    do_select_model(&app, model_id, auto_fastest)
}

#[tauri::command(rename_all = "snake_case")]
fn update_config(app: AppHandle, updates: Value, state: State<'_, Arc<AppState>>) -> AppConfig {
    let mut reload_model = false;
    let mut hk_changed = false;

    let updated = {
        let mut store = state.store.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(obj) = updates.as_object() {
            if let Some(v) = obj.get("auto_select_fastest").and_then(|v| v.as_bool()) {
                store.config.auto_select_fastest = v;
            }
            if let Some(v) = obj.get("selected_model").and_then(|v| v.as_str()) {
                store.config.selected_model = v.to_string();
            }
            if let Some(v) = obj.get("device_preference").and_then(|v| v.as_str()) {
                if store.config.device_preference != v {
                    store.config.device_preference = v.to_string();
                    reload_model = true;
                }
            }
            if let Some(v) = obj.get("language").and_then(|v| v.as_str()) {
                store.config.language = v.to_string();
            }
            if let Some(v) = obj.get("hotkey").and_then(|v| v.as_str()) {
                let norm = normalize_hotkey(v);
                if store.config.hotkey != norm {
                    store.config.hotkey = norm;
                    hk_changed = true;
                }
            }
            if let Some(v) = obj.get("hotkey_mode").and_then(|v| v.as_str()) {
                if store.config.hotkey_mode != v {
                    store.config.hotkey_mode = if v == "hold" { "hold".into() } else { "toggle".into() };
                    hk_changed = true;
                }
            }
            if obj.contains_key("input_device") {
                store.config.input_device = obj
                    .get("input_device")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string());
            }
            if let Some(v) = obj.get("live_streaming_preview").and_then(|v| v.as_bool()) {
                store.config.live_streaming_preview = v;
            }
            if let Some(v) = obj.get("auto_paste").and_then(|v| v.as_bool()) {
                store.config.auto_paste = v;
            }
            if let Some(v) = obj.get("restore_clipboard").and_then(|v| v.as_bool()) {
                store.config.restore_clipboard = v;
            }
            if let Some(v) = obj.get("sound_feedback").and_then(|v| v.as_bool()) {
                store.config.sound_feedback = v;
            }
            if let Some(v) = obj.get("theme").and_then(|v| v.as_str()) {
                if is_valid_theme(v) {
                    store.config.theme = v.to_string();
                }
            }
            if let Some(v) = obj.get("idle_unload_minutes").and_then(|v| v.as_u64()) {
                store.config.idle_unload_minutes = (v as u32).min(120);
            }
            if let Some(v) = obj.get("minimize_to_tray").and_then(|v| v.as_bool()) {
                store.config.minimize_to_tray = v;
            }
            if let Some(v) = obj.get("launch_at_startup").and_then(|v| v.as_bool()) {
                if let Err(err) = set_autostart(v) {
                    eprintln!("[autostart] failed to set={v}: {err}");
                }
                store.config.launch_at_startup = is_autostart_enabled();
            }
        }
        store.save_config();
        store.config.clone()
    };

    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.set_background_color(Some(theme_bg_color(&updated.theme)));
    }

    if hk_changed {
        update_hotkey(&updated.hotkey, &updated.hotkey_mode);
        sync_tray_checks(&app);
    }
    let _ = app.emit("config:updated", updated.clone());

    if reload_model {
        let target = resolve_active_model_id(&state);
        if let Some(bridge) = state.bridge.lock().ok().and_then(|b| b.clone()) {
            let _ = bridge.load_model(&target, &updated.device_preference, true);
        }
    }
    updated
}

#[tauri::command]
fn redetect_hardware(app: AppHandle, state: State<'_, Arc<AppState>>) {
    let bridge_opt = state.bridge.lock().ok().and_then(|b| b.clone());
    let Some(bridge) = bridge_opt else {
        return;
    };
    let app_bg = app.clone();
    thread::spawn(move || {
        let st = app_bg.state::<Arc<AppState>>();
        if let Ok(res) = bridge.redetect() {
            if let Some(hw) = res.get("hardware") {
                if let Ok(mut g) = st.hardware.lock() {
                    *g = hw.clone();
                }
                let _ = app_bg.emit("hardware:updated", hw);
            }
            if let Some(models) = res.get("models").and_then(|v| v.as_array()) {
                if let Ok(mut m) = st.models.lock() {
                    *m = models.clone();
                }
                let _ = app_bg.emit("models:updated", models);
            }
            let (auto_fast, pref) = st
                .store
                .lock()
                .map(|s| (s.config.auto_select_fastest, s.config.device_preference.clone()))
                .unwrap_or((true, "auto".into()));
            if auto_fast {
                let target = resolve_active_model_id(&st);
                let _ = bridge.load_model(&target, &pref, true);
            }
        }
    });
}

#[tauri::command]
fn retry_load_model(app: AppHandle, state: State<'_, Arc<AppState>>) {
    let target = resolve_active_model_id(&state);
    let pref = state
        .store
        .lock()
        .map(|s| s.config.device_preference.clone())
        .unwrap_or_else(|_| "auto".into());
    touch_activity(&state);
    if let Some(bridge) = state.bridge.lock().ok().and_then(|b| b.clone()) {
        let _ = bridge.load_model(&target, &pref, true);
    } else {
        spawn_engine_worker(app);
    }
}

#[tauri::command(rename_all = "snake_case")]
fn unload_model(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    if state.is_recording.load(Ordering::Relaxed)
        || state.studio_recording.load(Ordering::Relaxed)
        || state.busy_file_transcribe.load(Ordering::Relaxed)
    {
        return Err("Aguarde a transcrição atual terminar antes de descarregar o modelo.".to_string());
    }
    let bridge = state
        .bridge
        .lock()
        .ok()
        .and_then(|b| b.clone())
        .ok_or_else(|| "Motor de transcrição offline.".to_string())?;
    let resp = bridge.unload_model("manual")?;
    if resp.get("ok").and_then(|v| v.as_bool()) == Some(false) {
        let err = resp
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Falha ao descarregar modelo.");
        return Err(err.to_string());
    }
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
fn load_active_model(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let target = resolve_active_model_id(&state);
    let pref = state
        .store
        .lock()
        .map(|s| s.config.device_preference.clone())
        .unwrap_or_else(|_| "auto".into());
    touch_activity(&state);
    if let Some(bridge) = state.bridge.lock().ok().and_then(|b| b.clone()) {
        let resp = bridge.load_model(&target, &pref, true)?;
        if resp.get("ok").and_then(|v| v.as_bool()) == Some(false) {
            let err = resp
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Falha ao carregar modelo.");
            return Err(err.to_string());
        }
        Ok(())
    } else {
        spawn_engine_worker(app);
        Ok(())
    }
}

#[tauri::command]
fn list_microphones() -> Vec<AudioInputDevice> {
    list_input_devices()
}

#[tauri::command]
fn list_output_devices() -> Vec<AudioInputDevice> {
    list_audio_output_devices()
}

#[tauri::command]
fn toggle_dictation(app: AppHandle, state: State<'_, Arc<AppState>>) {
    if state.is_recording.load(Ordering::Relaxed) {
        do_stop_and_transcribe(&app);
    } else {
        do_start_dictation(&app);
    }
}

#[tauri::command]
fn stop_dictation(app: AppHandle) {
    do_stop_and_transcribe(&app);
}

#[tauri::command]
fn cancel_dictation(app: AppHandle) {
    do_cancel_dictation(&app);
}

#[tauri::command(rename_all = "snake_case")]
fn copy_text(text: String) -> bool {
    set_clipboard_text(&text)
}

#[tauri::command]
fn clear_history(app: AppHandle, state: State<'_, Arc<AppState>>) -> usize {
    let count = state
        .store
        .lock()
        .map(|mut s| s.clear_history())
        .unwrap_or(0);
    if let Ok(s) = state.store.lock() {
        let _ = app.emit("history:updated", s.history.clone());
    }
    count
}

#[tauri::command]
fn restore_history(app: AppHandle, state: State<'_, Arc<AppState>>) -> bool {
    let restored = state
        .store
        .lock()
        .map(|mut s| s.restore_history())
        .unwrap_or(false);
    if restored {
        if let Ok(s) = state.store.lock() {
            let _ = app.emit("history:updated", s.history.clone());
        }
    }
    restored
}

#[tauri::command]
fn reset_pill_position(app: AppHandle, state: State<'_, Arc<AppState>>) {
    if let Ok(mut s) = state.store.lock() {
        s.config.pill_position = None;
        s.save_config();
    }
    if state.is_recording.load(Ordering::Relaxed) {
        show_pill_window(&app);
    }
}

#[tauri::command(rename_all = "snake_case")]
fn save_pill_position(x: i32, y: i32, state: State<'_, Arc<AppState>>) {
    if let Ok(mut s) = state.store.lock() {
        s.config.pill_position = Some([x, y]);
        s.save_config();
    }
}

#[tauri::command(rename_all = "snake_case")]
fn set_hotkey_capture_mode(active: bool) {
    set_hotkey_suppressed(active);
}

// ---------------- In-App Studio & File Transcription Commands ----------------

#[tauri::command(rename_all = "snake_case")]
fn start_studio_recording(
    app: AppHandle,
    source: Option<String>,
    device: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    if state.studio_recording.load(Ordering::SeqCst) {
        return Ok(());
    }
    if state.is_recording.load(Ordering::SeqCst) {
        return Err("Ditado global já está gravando.".to_string());
    }
    let eng_state = state
        .engine_status
        .lock()
        .map(|es| es.state.clone())
        .unwrap_or_else(|_| "idle".into());
    if eng_state == "error" || eng_state == "downloading" {
        return Err(if eng_state == "downloading" {
            "Aguarde o download do modelo terminar antes de gravar.".to_string()
        } else {
            "Modelo com erro. Verifique a aba Modelos.".to_string()
        });
    }
    touch_activity(&state);
    if eng_state == "unloaded" || eng_state == "idle" {
        trigger_reload_if_unloaded(&app);
    }

    let is_system = source.as_deref() == Some("system");
    let cfg = state.store.lock().map(|s| s.config.clone()).unwrap_or_default();
    let app_levels = app.clone();
    let on_levels: Arc<dyn Fn(f32, [f32; NUM_BARS], f64) + Send + Sync> =
        Arc::new(move |rms, bars, elapsed_s| {
            let _ = app_levels.emit(
                "studio:levels",
                json!({ "rms": rms, "bars": bars.to_vec(), "elapsed_s": elapsed_s }),
            );
        });

    {
        let mut rec = state
            .recorder
            .lock()
            .map_err(|_| "Audio lock error".to_string())?;
        if is_system {
            rec.start_system_loopback(device.as_deref(), on_levels)?;
        } else {
            rec.start(cfg.input_device.as_deref(), on_levels)?;
        }
    }

    let my_session = state.session_id.fetch_add(1, Ordering::SeqCst) + 1;
    state.studio_is_system.store(is_system, Ordering::SeqCst);
    state.studio_recording.store(true, Ordering::SeqCst);
    state.partial_busy.store(false, Ordering::SeqCst);

    if cfg.sound_feedback && !is_system {
        play_chime("start");
    }
    let _ = app.emit(
        "studio:state",
        json!({ "phase": "recording", "source": if is_system { "system" } else { "mic" } }),
    );

    if cfg.live_streaming_preview {
        let app_stream = app.clone();
        let lang = cfg.language.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_millis(500));
            let st = app_stream.state::<Arc<AppState>>();
            if !st.studio_recording.load(Ordering::Relaxed)
                || st.session_id.load(Ordering::Relaxed) != my_session
            {
                break;
            }
            let ready_now = st
                .engine_status
                .lock()
                .map(|es| es.state == "ready")
                .unwrap_or(false);
            if !ready_now {
                continue;
            }
            if st.partial_busy.swap(true, Ordering::SeqCst) {
                continue;
            }
            let (snapshot, max_rms) = st
                .recorder
                .lock()
                .map(|r| (r.snapshot(), r.max_rms()))
                .unwrap_or_default();
            if snapshot.len() < 6400 || max_rms < 0.006 {
                st.partial_busy.store(false, Ordering::SeqCst);
                continue;
            }
            let bridge_opt = st.bridge.lock().ok().and_then(|b| b.clone());
            if let Some(bridge) = bridge_opt {
                if let Ok(resp) = bridge.transcribe(&snapshot, &lang, true) {
                    if st.studio_recording.load(Ordering::Relaxed)
                        && st.session_id.load(Ordering::Relaxed) == my_session
                    {
                        if let Some(txt) = resp.get("text").and_then(|v| v.as_str()) {
                            if !txt.trim().is_empty() {
                                let _ = app_stream.emit("studio:partial", json!({ "text": txt.trim() }));
                            }
                        }
                    }
                }
            }
            st.partial_busy.store(false, Ordering::SeqCst);
        });
    }
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
fn stop_studio_recording(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    if !state.studio_recording.swap(false, Ordering::SeqCst) {
        return Ok(());
    }
    let is_system = state.studio_is_system.swap(false, Ordering::SeqCst);
    let my_session = state.session_id.fetch_add(1, Ordering::SeqCst) + 1;
    let audio = state
        .recorder
        .lock()
        .map(|mut rec| rec.stop())
        .unwrap_or_default();
    let cfg = state.store.lock().map(|s| s.config.clone()).unwrap_or_default();

    if cfg.sound_feedback {
        play_chime("stop");
    }

    if audio.len() < 2400 {
        if is_system {
            let _ = app.emit(
                "studio:state",
                json!({
                    "phase": "error",
                    "message": "Nenhum áudio do sistema foi captado. Verifique se há som tocando na saída selecionada.",
                }),
            );
        } else {
            let _ = app.emit("studio:state", json!({ "phase": "idle" }));
        }
        return Ok(());
    }

    touch_activity(&state);
    let trimmed = trim_silence(&audio);
    let duration_s = (trimmed.len() as f64) / 16_000.0;
    let _ = app.emit("studio:state", json!({ "phase": "transcribing" }));

    let app_tx = app.clone();
    thread::spawn(move || {
        trigger_reload_if_unloaded(&app_tx);
        let st = app_tx.state::<Arc<AppState>>();
        touch_activity(&st);
        let Some(bridge) = st.bridge.lock().ok().and_then(|b| b.clone()) else {
            let _ = app_tx.emit(
                "studio:state",
                json!({ "phase": "error", "message": "Motor de transcrição offline." }),
            );
            return;
        };
        let result = bridge.transcribe(&trimmed, &cfg.language, false);
        touch_activity(&st);
        match result {
            Ok(resp) => {
                if st.session_id.load(Ordering::Relaxed) != my_session {
                    return;
                }
                let text = resp.get("text").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                let latency_ms = resp.get("latency_ms").and_then(|v| v.as_u64()).unwrap_or(0);
                let model_id = resp.get("model_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let device = resp.get("device").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let model_name = short_model_name(&st, &model_id);
                let dur_round = (duration_s * 100.0).round() / 100.0;

                if !text.is_empty() {
                    let ts = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_secs_f64())
                        .unwrap_or(0.0);
                    let entry = HistoryEntry {
                        timestamp: ts,
                        text: text.clone(),
                        model_id: model_id.clone(),
                        model_name: model_name.clone(),
                        device: device.clone(),
                        latency_ms,
                        audio_duration_s: dur_round,
                    };
                    if let Ok(mut store) = st.store.lock() {
                        store.add_history(entry);
                        let _ = app_tx.emit("history:updated", store.history.clone());
                    }
                }

                let _ = app_tx.emit(
                    "studio:result",
                    json!({
                        "text": text,
                        "segments": [],
                        "latency_ms": latency_ms,
                        "audio_duration_s": dur_round,
                        "model_id": model_id,
                        "model_name": model_name,
                        "device": device,
                    }),
                );
                let _ = app_tx.emit("studio:state", json!({ "phase": "idle" }));
            }
            Err(err) => {
                let _ = app_tx.emit(
                    "studio:state",
                    json!({ "phase": "error", "message": err }),
                );
            }
        }
    });
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
fn cancel_studio_recording(app: AppHandle, state: State<'_, Arc<AppState>>) {
    state.studio_is_system.store(false, Ordering::SeqCst);
    if state.studio_recording.swap(false, Ordering::SeqCst) {
        state.session_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut rec) = state.recorder.lock() {
            let _ = rec.stop();
        }
    }
    let _ = app.emit("studio:state", json!({ "phase": "idle" }));
}

fn file_info_json(path_str: &str) -> Result<Value, String> {
    let p = PathBuf::from(path_str);
    let meta = std::fs::metadata(&p).map_err(|_| format!("Arquivo não encontrado: {path_str}"))?;
    if !meta.is_file() {
        return Err("O caminho selecionado não é um arquivo.".to_string());
    }
    let name = p
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("arquivo")
        .to_string();
    Ok(json!({
        "path": path_str,
        "name": name,
        "size_bytes": meta.len(),
    }))
}

#[tauri::command(rename_all = "snake_case")]
fn pick_media_file(app: AppHandle) -> Option<Value> {
    let owner = main_hwnd(&app);
    let picked = platform::pick_media_file_dialog(owner)?;
    file_info_json(&picked).ok()
}

#[tauri::command(rename_all = "snake_case")]
fn inspect_media_file(path: String) -> Result<Value, String> {
    file_info_json(&path)
}

#[tauri::command(rename_all = "snake_case")]
async fn transcribe_file(
    app: AppHandle,
    file_path: String,
    language: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let eng_state = state
        .engine_status
        .lock()
        .map(|es| es.state.clone())
        .unwrap_or_else(|_| "idle".into());
    if eng_state == "error" || eng_state == "downloading" {
        return Err(if eng_state == "downloading" {
            "Aguarde o download do modelo terminar antes de transcrever.".to_string()
        } else {
            "Modelo com erro. Verifique a aba Modelos.".to_string()
        });
    }

    state.busy_file_transcribe.store(true, Ordering::SeqCst);
    let _busy_guard = BusyResetGuard(state.busy_file_transcribe.clone());
    touch_activity(&state);
    trigger_reload_if_unloaded(&app);

    let lang = language
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            state
                .store
                .lock()
                .map(|s| s.config.language.clone())
                .unwrap_or_else(|_| "pt".into())
        });
    let bridge = state
        .bridge
        .lock()
        .ok()
        .and_then(|b| b.clone())
        .ok_or_else(|| "Motor de transcrição offline.".to_string())?;

    let fp = file_path.clone();
    let res = tauri::async_runtime::spawn_blocking(move || bridge.transcribe_file(&fp, &lang))
        .await
        .map_err(|e| format!("Falha na tarefa de transcrição: {e}"))??;
    touch_activity(&state);

    if res.get("ok").and_then(|v| v.as_bool()) == Some(false) {
        let err = res
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Falha ao transcrever arquivo.");
        return Err(err.to_string());
    }

    let text = res.get("text").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let segments = res.get("segments").cloned().unwrap_or_else(|| json!([]));
    let latency_ms = res.get("latency_ms").and_then(|v| v.as_u64()).unwrap_or(0);
    let audio_duration_s = res.get("audio_duration_s").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let model_id = res.get("model_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let device = res.get("device").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let model_name = short_model_name(&state, &model_id);

    if !text.is_empty() {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let entry = HistoryEntry {
            timestamp: ts,
            text: text.clone(),
            model_id: model_id.clone(),
            model_name: model_name.clone(),
            device: device.clone(),
            latency_ms,
            audio_duration_s,
        };
        if let Ok(mut store) = state.store.lock() {
            store.add_history(entry);
            let _ = app.emit("history:updated", store.history.clone());
        }
    }

    Ok(json!({
        "text": text,
        "segments": segments,
        "latency_ms": latency_ms,
        "audio_duration_s": audio_duration_s,
        "model_id": model_id,
        "model_name": model_name,
        "device": device,
    }))
}

#[tauri::command(rename_all = "snake_case")]
fn save_text_file(
    app: AppHandle,
    content: String,
    default_name: String,
    ext: String,
) -> Result<Option<String>, String> {
    let owner = main_hwnd(&app);
    let Some(path) = platform::save_text_file_dialog(owner, &default_name, &ext) else {
        return Ok(None);
    };
    std::fs::write(&path, content.as_bytes())
        .map_err(|e| format!("Falha ao salvar arquivo: {e}"))?;
    Ok(Some(path))
}

fn build_tray(app: &AppHandle, state: &Arc<AppState>) -> tauri::Result<()> {
    let toggle_item = MenuItem::with_id(app, "toggle", "Iniciar ditado", true, None::<&str>)?;
    let open_item = MenuItem::with_id(app, "open", "Abrir Xwhisprz", true, None::<&str>)?;
    let settings_item = MenuItem::with_id(app, "settings", "Configurações...", true, None::<&str>)?;
    let center_item = MenuItem::with_id(app, "center", "Centralizar pílula", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Sair", true, None::<&str>)?;

    let auto_item = CheckMenuItem::with_id(
        app,
        "model:auto",
        "Automático (mais rápido)",
        true,
        true,
        None::<&str>,
    )?;
    let model_defs = [
        ("parakeet-tdt-0.6b-v3", "NVIDIA Parakeet TDT 0.6B v3"),
        ("whisper-large-v3-turbo", "Whisper Large v3 Turbo"),
        ("whisper-large-v3", "Whisper Large v3"),
        ("whisper-medium", "Whisper Medium"),
        ("whisper-small", "Whisper Small"),
        ("whisper-base", "Whisper Base"),
        ("whisper-tiny", "Whisper Tiny"),
    ];

    let models_sub = Submenu::new(app, "Trocar modelo", true)?;
    models_sub.append(&auto_item)?;
    models_sub.append(&PredefinedMenuItem::separator(app)?)?;
    let mut created_items = Vec::new();
    for (id, label) in model_defs {
        let mi = CheckMenuItem::with_id(app, format!("model:{id}"), label, true, false, None::<&str>)?;
        models_sub.append(&mi)?;
        created_items.push((id.to_string(), mi));
    }

    if let Ok(mut g) = state.auto_menu_item.lock() {
        *g = Some(auto_item);
    }
    if let Ok(mut g) = state.model_menu_items.lock() {
        *g = created_items;
    }
    if let Ok(mut g) = state.toggle_menu_item.lock() {
        *g = Some(toggle_item.clone());
    }

    let menu = Menu::with_items(
        app,
        &[
            &toggle_item,
            &models_sub,
            &PredefinedMenuItem::separator(app)?,
            &open_item,
            &settings_item,
            &center_item,
            &PredefinedMenuItem::separator(app)?,
            &quit_item,
        ],
    )?;

    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("Xwhisprz")
        .show_menu_on_left_click(false)
        .on_menu_event(|app_h, ev| {
            let id = ev.id().as_ref();
            match id {
                "toggle" => {
                    let st = app_h.state::<Arc<AppState>>();
                    if st.is_recording.load(Ordering::Relaxed) {
                        do_stop_and_transcribe(app_h);
                    } else {
                        do_start_dictation(app_h);
                    }
                }
                "open" => {
                    if let Some(win) = app_h.get_webview_window("main") {
                        let _ = win.show();
                        let _ = win.unminimize();
                        let _ = win.set_focus();
                    }
                }
                "settings" => {
                    if let Some(win) = app_h.get_webview_window("main") {
                        let _ = win.show();
                        let _ = win.unminimize();
                        let _ = win.set_focus();
                    }
                    let _ = app_h.emit("ui:navigate", json!({ "tab": "settings" }));
                }
                "center" => {
                    let st = app_h.state::<Arc<AppState>>();
                    if let Ok(mut s) = st.store.lock() {
                        s.config.pill_position = None;
                        s.save_config();
                    };
                }
                "quit" => {
                    shutdown_and_exit(app_h);
                }
                "model:auto" => {
                    let _ = do_select_model(app_h, String::new(), true);
                }
                other if other.starts_with("model:") => {
                    let mid = other.trim_start_matches("model:").to_string();
                    let _ = do_select_model(app_h, mid, false);
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                let app_h = tray.app_handle();
                if let Some(win) = app_h.get_webview_window("main") {
                    let _ = win.show();
                    let _ = win.unminimize();
                    let _ = win.set_focus();
                }
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    sync_tray_checks(app);
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    set_app_user_model_id("Nadizin.Xwhisprz.Desktop");

    let Some(_single_instance_mutex) =
        platform::acquire_single_instance("Local\\Nadizin_Xwhisprz_SingleInstance", "Xwhisprz")
    else {
        return;
    };

    let base_dir = config::resolve_data_dir();

    let mut store = ConfigStore::load(&base_dir);
    let autostart_now = is_autostart_enabled();
    if store.config.launch_at_startup != autostart_now {
        store.config.launch_at_startup = autostart_now;
        store.save_config();
    }
    let init_hotkey = store.config.hotkey.clone();
    let init_mode = store.config.hotkey_mode.clone();
    let init_theme = store.config.theme.clone();

    let state = Arc::new(AppState {
        store: Mutex::new(store),
        recorder: Mutex::new(AudioRecorder::new()),
        is_recording: Arc::new(AtomicBool::new(false)),
        studio_recording: Arc::new(AtomicBool::new(false)),
        studio_is_system: Arc::new(AtomicBool::new(false)),
        busy_file_transcribe: Arc::new(AtomicBool::new(false)),
        exiting: Arc::new(AtomicBool::new(false)),
        last_activity: Mutex::new(Instant::now()),
        session_id: AtomicU64::new(0),
        partial_busy: Arc::new(AtomicBool::new(false)),
        bridge: Mutex::new(None),
        hardware: Mutex::new(json!(null)),
        models: Mutex::new(Vec::new()),
        engine_status: Mutex::new(EngineStatusState {
            state: "loading".into(),
            message: "Inicializando motor local...".into(),
            model_id: String::new(),
            device: String::new(),
            compute_type: String::new(),
        }),
        base_dir,
        model_menu_items: Mutex::new(Vec::new()),
        auto_menu_item: Mutex::new(None),
        toggle_menu_item: Mutex::new(None),
    });

    let start_minimized = std::env::args().any(|a| a == "--minimized");

    let state_for_setup = state.clone();
    tauri::Builder::default()
        .manage(state)
        .setup(move |app| {
            let app_h = app.handle().clone();

            // Force true RGBA(0,0,0,0) WebView2 background + remove DWM border & corners on pill
            if let Some(pill_win) = app_h.get_webview_window("pill") {
                let _ = pill_win.set_background_color(Some(Color(0, 0, 0, 0)));
            }
            if let Some(main_win) = app_h.get_webview_window("main") {
                let _ = main_win.set_background_color(Some(theme_bg_color(&init_theme)));
            }
            #[cfg(windows)]
            {
                let phwnd = pill_hwnd(&app_h);
                apply_no_activate(phwnd);
                hide_pill(phwnd);
            }
            #[cfg(not(windows))]
            {
                let _ = (pill_hwnd(&app_h), apply_no_activate, hide_pill, show_pill_no_activate);
                if let Some(pill_win) = app_h.get_webview_window("pill") {
                    let _ = pill_win.hide();
                }
            }

            if start_minimized {
                if let Some(win) = app_h.get_webview_window("main") {
                    let _ = win.hide();
                }
            }

            let _ = build_tray(&app_h, &state_for_setup);

            // Global hotkey hook
            let app_hk = app_h.clone();
            let rec_flag = state_for_setup.is_recording.clone();
            start_hotkey_hook(
                &init_hotkey,
                &init_mode,
                rec_flag,
                Arc::new(move |ev| match ev {
                    HotkeyEvent::Toggle => {
                        let st = app_hk.state::<Arc<AppState>>();
                        if st.is_recording.load(Ordering::Relaxed) {
                            do_stop_and_transcribe(&app_hk);
                        } else {
                            do_start_dictation(&app_hk);
                        }
                    }
                    HotkeyEvent::HoldStart => do_start_dictation(&app_hk),
                    HotkeyEvent::HoldEnd => do_stop_and_transcribe(&app_hk),
                    HotkeyEvent::Cancel => do_cancel_dictation(&app_hk),
                }),
            );

            // Start headless CUDA inference worker
            spawn_engine_worker(app_h.clone());

            // Idle auto-unload watchdog (checks every 15 s)
            let app_idle = app_h.clone();
            thread::spawn(move || loop {
                thread::sleep(Duration::from_secs(15));
                let st = app_idle.state::<Arc<AppState>>();
                let idle_mins = st
                    .store
                    .lock()
                    .map(|s| s.config.idle_unload_minutes)
                    .unwrap_or(3);
                if idle_mins == 0 {
                    continue;
                }
                let is_ready = st
                    .engine_status
                    .lock()
                    .map(|es| es.state == "ready")
                    .unwrap_or(false);
                if !is_ready {
                    continue;
                }
                if st.is_recording.load(Ordering::Relaxed)
                    || st.studio_recording.load(Ordering::Relaxed)
                    || st.busy_file_transcribe.load(Ordering::Relaxed)
                {
                    continue;
                }
                let elapsed = st
                    .last_activity
                    .lock()
                    .map(|t| t.elapsed())
                    .unwrap_or_default();
                if elapsed >= Duration::from_secs(idle_mins as u64 * 60) {
                    if let Some(bridge) = st.bridge.lock().ok().and_then(|b| b.clone()) {
                        let _ = bridge.unload_model("idle");
                    }
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let app_h = window.app_handle();
                    let minimize_to_tray = app_h
                        .state::<Arc<AppState>>()
                        .store
                        .lock()
                        .map(|s| s.config.minimize_to_tray)
                        .unwrap_or(true);
                    if minimize_to_tray {
                        let _ = window.hide();
                    } else {
                        shutdown_and_exit(app_h);
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_bootstrap_state,
            select_model,
            update_config,
            redetect_hardware,
            retry_load_model,
            unload_model,
            load_active_model,
            list_microphones,
            list_output_devices,
            toggle_dictation,
            stop_dictation,
            cancel_dictation,
            copy_text,
            clear_history,
            restore_history,
            reset_pill_position,
            save_pill_position,
            set_hotkey_capture_mode,
            start_studio_recording,
            stop_studio_recording,
            cancel_studio_recording,
            pick_media_file,
            inspect_media_file,
            transcribe_file,
            save_text_file,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Xwhisprz");
}
