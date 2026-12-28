import type {
  AppConfig,
  AudioInputDevice,
  BootstrapState,
  HistoryEntry,
  ModelSpec,
  TranscriptSegment,
} from "./types";

const isTauriRuntime = (): boolean =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export const isPreviewMode = (): boolean =>
  typeof window !== "undefined" &&
  new URLSearchParams(window.location.search).has("preview");

export const PREVIEW_MODELS: ModelSpec[] = [
  {
    id: "parakeet-tdt-0.6b-v3",
    name: "NVIDIA Parakeet TDT 0.6B v3",
    short_name: "Parakeet v3",
    provider_label: "NVIDIA FastConformer TDT",
    engine: "onnx_asr",
    size_label: "1.2 GB",
    speed_rating: 5,
    accuracy_rating: 4,
    pt_br_note: "25 idiomas europeus; foco de treino em PT-EU",
    description: "Baixa latência em GPU com pontuação e maiúsculas nativas.",
    is_realtime_star: true,
    cache_status: { available_locally: true, source: "hf_cache", path: null, badge: "Em cache" },
  },
  {
    id: "whisper-large-v3-turbo",
    name: "Whisper Large v3 Turbo",
    short_name: "Large v3 Turbo",
    provider_label: "OpenAI Faster-Whisper",
    engine: "faster_whisper",
    size_label: "1.6 GB",
    speed_rating: 4,
    accuracy_rating: 5,
    pt_br_note: "Alta fidelidade em nomes próprios e gírias PT-BR",
    description: "Decoder reduzido para rodar rápido na GPU mantendo precisão.",
    is_realtime_star: false,
    cache_status: { available_locally: true, source: "xxl", path: null, badge: "Local (XXL)" },
  },
  {
    id: "whisper-large-v3",
    name: "Whisper Large v3",
    short_name: "Large v3",
    provider_label: "OpenAI Faster-Whisper",
    engine: "faster_whisper",
    size_label: "3.1 GB",
    speed_rating: 2,
    accuracy_rating: 5,
    pt_br_note: "Máxima precisão em PT-BR e sotaques complexos",
    description: "Modelo completo para transcrição fiel sem foco em velocidade.",
    is_realtime_star: false,
    cache_status: { available_locally: true, source: "xxl", path: null, badge: "Local (XXL)" },
  },
  {
    id: "whisper-medium",
    name: "Whisper Medium",
    short_name: "Medium",
    provider_label: "OpenAI Faster-Whisper",
    engine: "faster_whisper",
    size_label: "1.5 GB",
    speed_rating: 3,
    accuracy_rating: 4,
    pt_br_note: "Equilíbrio para GPUs intermediárias ou CPU forte",
    description: "Tamanho intermediário com boa qualidade multilíngue.",
    is_realtime_star: false,
    cache_status: { available_locally: false, source: "download", path: null, badge: "Incompleto" },
  },
  {
    id: "whisper-small",
    name: "Whisper Small",
    short_name: "Small",
    provider_label: "OpenAI Faster-Whisper",
    engine: "faster_whisper",
    size_label: "480 MB",
    speed_rating: 4,
    accuracy_rating: 3,
    pt_br_note: "Boa opção para rodar leve apenas em CPU",
    description: "Compacto e bem superior a Base e Tiny em português.",
    is_realtime_star: false,
    cache_status: { available_locally: true, source: "xxl", path: null, badge: "Local (XXL)" },
  },
  {
    id: "whisper-base",
    name: "Whisper Base",
    short_name: "Base",
    provider_label: "OpenAI Faster-Whisper",
    engine: "faster_whisper",
    size_label: "145 MB",
    speed_rating: 5,
    accuracy_rating: 2,
    pt_br_note: "Pode errar acentuação em frases rápidas",
    description: "Ultraleve para pouca memória.",
    is_realtime_star: false,
    cache_status: { available_locally: true, source: "xxl", path: null, badge: "Local (XXL)" },
  },
  {
    id: "whisper-tiny",
    name: "Whisper Tiny",
    short_name: "Tiny",
    provider_label: "OpenAI Faster-Whisper",
    engine: "faster_whisper",
    size_label: "75 MB",
    speed_rating: 5,
    accuracy_rating: 1,
    pt_br_note: "Indicado apenas para hardware muito limitado",
    description: "O menor modelo Whisper disponível.",
    is_realtime_star: false,
    cache_status: { available_locally: true, source: "xxl", path: null, badge: "Local (XXL)" },
  },
];

const PREVIEW_HISTORY: HistoryEntry[] = [
  {
    timestamp: Date.now() / 1000 - 45,
    text: "Teste de ditado local em tempo real no aplicativo Xwhisprz.",
    model_id: "parakeet-tdt-0.6b-v3",
    model_name: "Parakeet v3",
    device: "cuda",
    latency_ms: 399,
    audio_duration_s: 12.72,
  },
  {
    timestamp: Date.now() / 1000 - 210,
    text: "Transcrição local rodando na GPU com pontuação automática.",
    model_id: "whisper-large-v3-turbo",
    model_name: "Large v3 Turbo",
    device: "cuda",
    latency_ms: 580,
    audio_duration_s: 12.72,
  },
];

export const PREVIEW_BOOTSTRAP: BootstrapState = {
  config: {
    auto_select_fastest: true,
    selected_model: "",
    device_preference: "auto",
    language: "pt",
    hotkey: "rctrl",
    hotkey_mode: "toggle",
    input_device: null,
    live_streaming_preview: true,
    auto_paste: true,
    restore_clipboard: true,
    sound_feedback: true,
    pill_position: null,
    theme: "mono",
    idle_unload_minutes: 3,
    minimize_to_tray: true,
    minimized_notice_shown: false,
    launch_at_startup: false,
  },
  hardware: {
    gpu_available: true,
    gpu_name: "NVIDIA GeForce RTX 5060",
    vram_total_mb: 8151,
    vram_free_mb: 7420,
    vram_total_gb: 8.0,
    driver_version: "621.47",
    onnx_cuda_ready: true,
    ct2_cuda_ready: true,
    cuda_summary: "ONNX CUDA + CTranslate2 CUDA",
    cpu_name: "12th Gen Intel Core i5-12400",
    cpu_cores: 6,
    cpu_threads: 12,
    ram_gb: 31.8,
    recommended_model_id: "parakeet-tdt-0.6b-v3",
    recommended_device: "cuda",
    recommendation_reason: "Parakeet TDT 0.6B v3 em CUDA oferece menor latência nesta RTX 5060.",
  },
  models: PREVIEW_MODELS,
  history: PREVIEW_HISTORY,
  engine_status: {
    state: "ready",
    message: "Parakeet v3 pronto (CUDA fp32)",
    model_id: "parakeet-tdt-0.6b-v3",
    device: "cuda",
    compute_type: "fp32",
    model_label: "Parakeet v3",
  },
  is_recording: false,
  microphones: [
    { id: "Microfone (Realtek Audio)", name: "Microfone (Realtek Audio)", is_default: true },
  ],
  output_devices: [
    { id: "Alto-falantes (Realtek Audio)", name: "Alto-falantes (Realtek Audio)", is_default: true },
  ],
};

export async function invokeCmd<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<T>(cmd, args);
  }
  if (cmd === "get_bootstrap_state") return PREVIEW_BOOTSTRAP as unknown as T;
  if (cmd === "list_microphones") return PREVIEW_BOOTSTRAP.microphones as unknown as T;
  if (cmd === "list_output_devices") return PREVIEW_BOOTSTRAP.output_devices as unknown as T;
  if (cmd === "update_config") {
    return { ...PREVIEW_BOOTSTRAP.config, ...(args?.updates as Partial<AppConfig>) } as unknown as T;
  }
  if (cmd === "clear_history") return PREVIEW_HISTORY.length as unknown as T;
  if (cmd === "restore_history") return true as unknown as T;
  if (cmd === "copy_text") return true as unknown as T;
  if (cmd === "unload_model" || cmd === "load_active_model") return undefined as unknown as T;
  if (cmd === "pick_media_file") {
    return { path: "C:\\audio\\reuniao.mp3", name: "reuniao.mp3", size_bytes: 4_820_000 } as unknown as T;
  }
  if (cmd === "transcribe_file") {
    return {
      text: "Teste de transcrição de arquivo local dentro do aplicativo Xwhisprz.",
      segments: [
        { start: 0.0, end: 4.1, text: "Teste de transcrição de arquivo local" },
        { start: 4.1, end: 8.6, text: "dentro do aplicativo Xwhisprz." },
      ],
      latency_ms: 399,
      audio_duration_s: 8.6,
      model_id: "parakeet-tdt-0.6b-v3",
      model_name: "Parakeet v3",
      device: "cuda",
    } as unknown as T;
  }
  return undefined as unknown as T;
}

export function formatSrtTime(seconds: number): string {
  const totalMs = Math.max(0, Math.round(seconds * 1000));
  const hrs = Math.floor(totalMs / 3_600_000);
  const mins = Math.floor((totalMs % 3_600_000) / 60_000);
  const secs = Math.floor((totalMs % 60_000) / 1000);
  const ms = totalMs % 1000;
  const p2 = (n: number) => String(n).padStart(2, "0");
  return `${p2(hrs)}:${p2(mins)}:${p2(secs)},${String(ms).padStart(3, "0")}`;
}

export function formatSrt(segments: TranscriptSegment[]): string {
  return segments
    .map((seg, i) => `${i + 1}\n${formatSrtTime(seg.start)} --> ${formatSrtTime(seg.end)}\n${seg.text.trim()}\n`)
    .join("\n");
}

export async function listenEvent<T>(
  eventName: string,
  handler: (payload: T) => void,
): Promise<() => void> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  const { listen } = await import("@tauri-apps/api/event");
  return listen<T>(eventName, (event) => handler(event.payload));
}

export function formatHotkey(hotkey: string): string {
  const map: Record<string, string> = {
    rctrl: "Ctrl Direito",
    lctrl: "Ctrl Esquerdo",
    ralt: "Alt Direito",
    lalt: "Alt Esquerdo",
    rshift: "Shift Direito",
    lshift: "Shift Esquerdo",
    ctrl: "Ctrl",
    shift: "Shift",
    alt: "Alt",
    win: "Win",
    space: "Space",
    enter: "Enter",
    tab: "Tab",
    esc: "Esc",
    numpad_mul: "Num *",
    insert: "Insert",
    pause: "Pause",
  };
  return hotkey
    .split("+")
    .filter(Boolean)
    .map((p) => map[p.toLowerCase()] ?? p.toUpperCase())
    .join(" + ");
}

export type { AudioInputDevice };
