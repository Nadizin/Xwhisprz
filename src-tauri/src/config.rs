use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const MAX_HISTORY_ITEMS: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_true")]
    pub auto_select_fastest: bool,
    #[serde(default)]
    pub selected_model: String,
    #[serde(default = "default_auto")]
    pub device_preference: String,
    #[serde(default = "default_pt")]
    pub language: String,
    #[serde(default = "default_hotkey")]
    pub hotkey: String,
    #[serde(default = "default_toggle")]
    pub hotkey_mode: String,
    #[serde(default)]
    pub input_device: Option<String>,
    #[serde(default = "default_true")]
    pub live_streaming_preview: bool,
    #[serde(default = "default_true")]
    pub auto_paste: bool,
    #[serde(default = "default_true")]
    pub restore_clipboard: bool,
    #[serde(default = "default_true")]
    pub sound_feedback: bool,
    #[serde(default)]
    pub pill_position: Option<[i32; 2]>,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_idle_unload_minutes")]
    pub idle_unload_minutes: u32,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default)]
    pub minimized_notice_shown: bool,
}

fn default_theme() -> String {
    "mono".into()
}

fn default_idle_unload_minutes() -> u32 {
    3
}

fn default_true() -> bool {
    true
}
fn default_auto() -> String {
    "auto".into()
}
fn default_pt() -> String {
    "pt".into()
}
fn default_hotkey() -> String {
    "rctrl".into()
}
fn default_toggle() -> String {
    "toggle".into()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            auto_select_fastest: true,
            selected_model: String::new(),
            device_preference: "auto".into(),
            language: "pt".into(),
            hotkey: "rctrl".into(),
            hotkey_mode: "toggle".into(),
            input_device: None,
            live_streaming_preview: true,
            auto_paste: true,
            restore_clipboard: true,
            sound_feedback: true,
            pill_position: None,
            theme: "mono".into(),
            idle_unload_minutes: 3,
            minimize_to_tray: true,
            minimized_notice_shown: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub timestamp: f64,
    pub text: String,
    pub model_id: String,
    pub model_name: String,
    pub device: String,
    pub latency_ms: u64,
    #[serde(default)]
    pub audio_duration_s: f64,
}

pub struct ConfigStore {
    config_path: PathBuf,
    history_path: PathBuf,
    pub config: AppConfig,
    pub history: Vec<HistoryEntry>,
    undo_history: Option<Vec<HistoryEntry>>,
}

impl ConfigStore {
    pub fn load(base_dir: &Path) -> Self {
        let config_path = base_dir.join("config.json");
        let history_path = base_dir.join("history.json");

        let config = fs::read_to_string(&config_path)
            .ok()
            .and_then(|s| serde_json::from_str::<AppConfig>(&s).ok())
            .unwrap_or_default();

        let history = fs::read_to_string(&history_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<HistoryEntry>>(&s).ok())
            .unwrap_or_default();

        let store = Self {
            config_path,
            history_path,
            config,
            history,
            undo_history: None,
        };
        store.save_config();
        store
    }

    pub fn save_config(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.config) {
            let tmp = self.config_path.with_extension("tmp");
            if fs::write(&tmp, json).is_ok() {
                let _ = fs::rename(&tmp, &self.config_path);
            }
        }
    }

    pub fn save_history(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.history) {
            let tmp = self.history_path.with_extension("tmp");
            if fs::write(&tmp, json).is_ok() {
                let _ = fs::rename(&tmp, &self.history_path);
            }
        }
    }

    pub fn add_history(&mut self, entry: HistoryEntry) -> HistoryEntry {
        self.history.insert(0, entry.clone());
        if self.history.len() > MAX_HISTORY_ITEMS {
            self.history.truncate(MAX_HISTORY_ITEMS);
        }
        self.undo_history = None;
        self.save_history();
        entry
    }

    pub fn clear_history(&mut self) -> usize {
        let count = self.history.len();
        if count > 0 {
            self.undo_history = Some(self.history.clone());
            self.history.clear();
            self.save_history();
        }
        count
    }

    pub fn restore_history(&mut self) -> bool {
        if let Some(prev) = self.undo_history.take() {
            self.history = prev;
            self.save_history();
            return true;
        }
        false
    }
}
