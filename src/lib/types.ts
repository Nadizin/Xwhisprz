export type ThemeId = "graphite" | "light" | "midnight" | "amber" | "mono";

export interface AppConfig {
  auto_select_fastest: boolean;
  selected_model: string;
  device_preference: "auto" | "cuda" | "cpu";
  language: string;
  hotkey: string;
  hotkey_mode: "toggle" | "hold";
  input_device: string | null;
  live_streaming_preview: boolean;
  auto_paste: boolean;
  restore_clipboard: boolean;
  sound_feedback: boolean;
  pill_position: [number, number] | null;
  theme: ThemeId;
  idle_unload_minutes: number;
  minimize_to_tray: boolean;
  minimized_notice_shown: boolean;
  launch_at_startup: boolean;
}

export interface HardwareProfile {
  gpu_available: boolean;
  gpu_name: string;
  vram_total_mb: number;
  vram_free_mb: number;
  vram_total_gb: number;
  driver_version: string;
  onnx_cuda_ready: boolean;
  ct2_cuda_ready: boolean;
  cuda_summary: string;
  cpu_name: string;
  cpu_cores: number;
  cpu_threads: number;
  ram_gb: number;
  recommended_model_id: string;
  recommended_device: string;
  recommendation_reason: string;
}

export interface ModelCacheStatus {
  available_locally: boolean;
  source: "xxl" | "hf_cache" | "download";
  path: string | null;
  badge: string;
}

export interface ModelSpec {
  id: string;
  name: string;
  short_name: string;
  provider_label: string;
  engine: "onnx_asr" | "faster_whisper";
  size_label: string;
  speed_rating: number;
  accuracy_rating: number;
  pt_br_note: string;
  description: string;
  is_realtime_star: boolean;
  cache_status: ModelCacheStatus;
}

export interface EngineStatus {
  state: "idle" | "downloading" | "loading" | "ready" | "unloaded" | "error";
  message: string;
  model_id: string;
  device: string;
  compute_type: string;
  model_label: string;
}

export interface HistoryEntry {
  timestamp: number;
  text: string;
  model_id: string;
  model_name: string;
  device: string;
  latency_ms: number;
  audio_duration_s: number;
}

export interface AudioInputDevice {
  id: string;
  name: string;
  is_default: boolean;
}

export interface BootstrapState {
  config: AppConfig;
  history: HistoryEntry[];
  hardware: HardwareProfile | null;
  models: ModelSpec[];
  engine_status: EngineStatus;
  is_recording: boolean;
  microphones: AudioInputDevice[];
  output_devices: AudioInputDevice[];
}

export interface PillStatePayload {
  phase: "hidden" | "loading" | "listening" | "transcribing" | "done" | "error";
  message?: string;
  model_label?: string;
  partial?: string;
  text?: string;
  latency_ms?: number;
  elapsed_s?: number;
}

export interface TranscriptSegment {
  start: number;
  end: number;
  text: string;
}

export interface TranscribeResult {
  text: string;
  segments: TranscriptSegment[];
  latency_ms: number;
  audio_duration_s: number;
  model_id: string;
  model_name: string;
  device: string;
}

export interface SelectedFileInfo {
  path: string;
  name: string;
  size_bytes: number;
}

export interface PillLevelsPayload {
  rms: number;
  bars: number[];
  elapsed_s: number;
}
