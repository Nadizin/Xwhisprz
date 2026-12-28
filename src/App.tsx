import { useCallback, useEffect, useLayoutEffect, useState } from "react";
import { DictationView } from "./components/DictationView";
import { HistoryView } from "./components/HistoryView";
import { MicBrandIcon } from "./components/MicBrandIcon";
import { ModelsView } from "./components/ModelsView";
import { TranscribeView } from "./components/TranscribeView";
import {
  PREVIEW_BOOTSTRAP,
  formatHotkey,
  invokeCmd,
  isPreviewMode,
  listenEvent,
} from "./lib/tauri";
import type {
  AppConfig,
  AudioInputDevice,
  BootstrapState,
  EngineStatus,
  HardwareProfile,
  HistoryEntry,
  ModelSpec,
  ThemeId,
} from "./lib/types";

type TabKey = "transcribe" | "models" | "settings" | "history";

function initialTabFromUrl(): TabKey {
  const param = new URLSearchParams(window.location.search).get("tab");
  if (param === "models") return "models";
  if (param === "settings" || param === "dictation") return "settings";
  if (param === "history") return "history";
  return "transcribe";
}

function initialThemeFromUrl(): ThemeId {
  const param = new URLSearchParams(window.location.search).get("theme");
  if (param === "graphite" || param === "light" || param === "midnight" || param === "amber") {
    return param;
  }
  return "mono";
}

export function App() {
  const preview = isPreviewMode();
  const [tab, setTab] = useState<TabKey>(initialTabFromUrl);
  const [config, setConfig] = useState<AppConfig>(() => ({
    ...PREVIEW_BOOTSTRAP.config,
    theme: preview ? initialThemeFromUrl() : "mono",
  }));
  const [hardware, setHardware] = useState<HardwareProfile | null>(
    preview ? PREVIEW_BOOTSTRAP.hardware : null,
  );
  const [models, setModels] = useState<ModelSpec[]>(preview ? PREVIEW_BOOTSTRAP.models : []);
  const [history, setHistory] = useState<HistoryEntry[]>(
    preview ? PREVIEW_BOOTSTRAP.history : [],
  );
  const [microphones, setMicrophones] = useState<AudioInputDevice[]>(
    preview ? PREVIEW_BOOTSTRAP.microphones : [],
  );
  const [outputDevices, setOutputDevices] = useState<AudioInputDevice[]>(
    preview ? PREVIEW_BOOTSTRAP.output_devices : [],
  );
  const [engineStatus, setEngineStatus] = useState<EngineStatus>(
    preview
      ? PREVIEW_BOOTSTRAP.engine_status
      : {
          state: "loading",
          message: "Inicializando motor local.",
          model_id: "",
          device: "",
          compute_type: "",
          model_label: "Carregando",
        },
  );
  const [isRecording, setIsRecording] = useState(false);
  const [undoCount, setUndoCount] = useState(0);

  // Separate pending model choice from the currently loaded model in memory
  const [pendingAuto, setPendingAuto] = useState<boolean>(() =>
    preview ? false : PREVIEW_BOOTSTRAP.config.auto_select_fastest,
  );
  const [pendingModelId, setPendingModelId] = useState<string>(() =>
    preview ? "whisper-large-v3-turbo" : "",
  );
  const [applyError, setApplyError] = useState("");

  useLayoutEffect(() => {
    document.documentElement.dataset.theme = config.theme || "mono";
  }, [config.theme]);

  useEffect(() => {
    if (preview) return;
    let mounted = true;
    const unlisteners: Array<() => void> = [];

    (async () => {
      try {
        const boot = await invokeCmd<BootstrapState>("get_bootstrap_state");
        if (!mounted || !boot) return;
        setConfig(boot.config);
        setPendingAuto(boot.config.auto_select_fastest);
        setPendingModelId(boot.config.selected_model || boot.hardware?.recommended_model_id || "");
        setHistory(boot.history ?? []);
        if (boot.hardware) setHardware(boot.hardware);
        if (boot.models?.length) setModels(boot.models);
        if (boot.engine_status) setEngineStatus(boot.engine_status);
        setIsRecording(Boolean(boot.is_recording));
        if (boot.microphones) setMicrophones(boot.microphones);
        if (boot.output_devices) setOutputDevices(boot.output_devices);
      } catch (err) {
        if (mounted) {
          setEngineStatus({
            state: "error",
            message: `Falha ao ler estado inicial: ${String(err)}`,
            model_id: "",
            device: "",
            compute_type: "",
            model_label: "Erro",
          });
        }
      }

      unlisteners.push(
        await listenEvent<EngineStatus>("engine:status", (payload) => {
          if (!mounted) return;
          setEngineStatus(payload);
          if (payload.state === "ready") {
            setApplyError("");
          }
        }),
      );
      unlisteners.push(
        await listenEvent<HardwareProfile>("hardware:updated", (payload) => {
          if (mounted) setHardware(payload);
        }),
      );
      unlisteners.push(
        await listenEvent<ModelSpec[]>("models:updated", (payload) => {
          if (mounted) setModels(payload);
        }),
      );
      unlisteners.push(
        await listenEvent<AppConfig>("config:updated", (payload) => {
          if (!mounted) return;
          setConfig(payload);
          setPendingAuto(payload.auto_select_fastest);
          setPendingModelId(payload.selected_model || "");
        }),
      );
      unlisteners.push(
        await listenEvent<HistoryEntry[]>("history:updated", (payload) => {
          if (mounted) setHistory(payload);
        }),
      );
      unlisteners.push(
        await listenEvent<{ is_recording: boolean }>("recording:state", (payload) => {
          if (mounted) setIsRecording(Boolean(payload.is_recording));
        }),
      );
      unlisteners.push(
        await listenEvent<{ tab: string }>("ui:navigate", (payload) => {
          if (!mounted) return;
          if (payload.tab === "settings") setTab("settings");
          else if (payload.tab === "history") setTab("history");
          else if (payload.tab === "transcribe") setTab("transcribe");
          else setTab("models");
        }),
      );
    })();

    return () => {
      mounted = false;
      for (const fn of unlisteners) fn();
    };
  }, [preview]);

  const handlePendingToggleAuto = useCallback(
    (checked: boolean) => {
      setApplyError("");
      setPendingAuto(checked);
      if (checked) {
        setPendingModelId(hardware?.recommended_model_id ?? "parakeet-tdt-0.6b-v3");
      } else if (!pendingModelId) {
        setPendingModelId(config.selected_model || hardware?.recommended_model_id || "parakeet-tdt-0.6b-v3");
      }
    },
    [hardware, pendingModelId, config.selected_model],
  );

  const handlePendingSelectModel = useCallback((modelId: string) => {
    setApplyError("");
    setPendingAuto(false);
    setPendingModelId(modelId);
  }, []);

  const handleCancelPending = useCallback(() => {
    setApplyError("");
    setPendingAuto(config.auto_select_fastest);
    setPendingModelId(config.selected_model || hardware?.recommended_model_id || "");
  }, [config.auto_select_fastest, config.selected_model, hardware]);

  const handleApplyModel = useCallback(async () => {
    setApplyError("");
    const targetId = pendingAuto
      ? ""
      : pendingModelId || hardware?.recommended_model_id || "parakeet-tdt-0.6b-v3";
    try {
      await invokeCmd("select_model", {
        model_id: targetId,
        auto_fastest: pendingAuto,
      });
    } catch (err) {
      setApplyError(`Não foi possível trocar de modelo: ${String(err)}`);
    }
  }, [pendingAuto, pendingModelId, hardware]);

  const handleUnloadModel = useCallback(async () => {
    setApplyError("");
    try {
      await invokeCmd("unload_model");
      if (preview) {
        setEngineStatus({
          state: "unloaded",
          message: "Descarregado da memória (recarrega ao ditar)",
          model_id: "",
          device: "",
          compute_type: "",
          model_label: "",
        });
      }
    } catch (err) {
      setApplyError(String(err));
    }
  }, [preview]);

  const handleLoadModel = useCallback(async () => {
    setApplyError("");
    try {
      await invokeCmd("load_active_model");
      if (preview) {
        setEngineStatus(PREVIEW_BOOTSTRAP.engine_status);
      }
    } catch (err) {
      setApplyError(String(err));
    }
  }, [preview]);

  const handleUpdateConfig = useCallback(async (updates: Partial<AppConfig>) => {
    setConfig((prev) => ({ ...prev, ...updates }));
    const saved = await invokeCmd<AppConfig>("update_config", { updates });
    if (saved) setConfig(saved);
  }, []);

  const handleRefreshMics = useCallback(async () => {
    const list = await invokeCmd<AudioInputDevice[]>("list_microphones");
    if (list) setMicrophones(list);
  }, []);

  const handleRefreshOutputs = useCallback(async () => {
    const list = await invokeCmd<AudioInputDevice[]>("list_output_devices");
    if (list) setOutputDevices(list);
  }, []);

  const handleClearHistory = useCallback(async () => {
    const removed = await invokeCmd<number>("clear_history");
    setHistory([]);
    setUndoCount(removed || 0);
  }, []);

  const handleUndoClear = useCallback(async () => {
    await invokeCmd("restore_history");
    setUndoCount(0);
    if (preview) setHistory(PREVIEW_BOOTSTRAP.history);
  }, [preview]);

  const statusTagClass =
    engineStatus.state === "ready"
      ? "status-mark is-ready"
      : engineStatus.state === "error"
        ? "status-mark is-error"
        : engineStatus.state === "unloaded" || engineStatus.state === "idle"
          ? "status-mark is-standby"
          : "status-mark is-busy";

  const statusTagLabel =
    engineStatus.state === "ready"
      ? "PRONTO"
      : engineStatus.state === "error"
        ? "ERRO"
        : engineStatus.state === "unloaded" || engineStatus.state === "idle"
          ? "EM ESPERA"
          : "CARREGANDO";

  const canDictate =
    isRecording ||
    engineStatus.state === "ready" ||
    engineStatus.state === "unloaded" ||
    engineStatus.state === "idle" ||
    engineStatus.state === "loading";

  return (
    <div className="app-shell">
      <aside className="sidebar" aria-label="Navegação principal">
        <div className="brand-row">
          <span style={{ color: "var(--accent-text)", display: "flex" }}>
            <MicBrandIcon size={22} />
          </span>
          <h1 className="brand-name">Xwhisprz</h1>
        </div>

        <nav className="nav-list">
          <button
            type="button"
            className="nav-item"
            aria-current={tab === "transcribe" ? "page" : undefined}
            onClick={() => setTab("transcribe")}
          >
            <span>Transcrever</span>
          </button>
          <button
            type="button"
            className="nav-item"
            aria-current={tab === "models" ? "page" : undefined}
            onClick={() => setTab("models")}
          >
            <span>Modelos</span>
          </button>
          <button
            type="button"
            className="nav-item"
            aria-current={tab === "settings" ? "page" : undefined}
            onClick={() => setTab("settings")}
          >
            <span>Configurações</span>
          </button>
          <button
            type="button"
            className="nav-item"
            aria-current={tab === "history" ? "page" : undefined}
            onClick={() => setTab("history")}
          >
            <span>Histórico</span>
            <span className="nav-count">{history.length}</span>
          </button>
        </nav>

        <div className="sidebar-spacer" />

        <button
          type="button"
          className="shortcut-btn"
          onClick={() => setTab("settings")}
          title="Abrir configuração de atalho"
        >
          <span className="shortcut-label">Atalho global</span>
          <span className="shortcut-key">{formatHotkey(config.hotkey)}</span>
        </button>
      </aside>

      <main className="main-pane">
        {tab === "transcribe" && (
          <TranscribeView
            engineStatus={engineStatus}
            language={config.language}
            theme={config.theme || "mono"}
            outputDevices={outputDevices}
            onRefreshOutputs={handleRefreshOutputs}
            onOpenModels={() => setTab("models")}
          />
        )}
        {tab === "models" && (
          <ModelsView
            hardware={hardware}
            models={models}
            savedAutoFastest={config.auto_select_fastest}
            savedSelectedModel={config.selected_model}
            pendingAutoFastest={pendingAuto}
            pendingModelId={pendingModelId}
            engineStatus={engineStatus}
            applyError={applyError}
            onPendingToggleAuto={handlePendingToggleAuto}
            onPendingSelectModel={handlePendingSelectModel}
            onApplyModel={() => void handleApplyModel()}
            onCancelPending={handleCancelPending}
            onRedetect={() => void invokeCmd("redetect_hardware")}
            onRetry={() => void invokeCmd("retry_load_model")}
            onUnloadModel={() => void handleUnloadModel()}
            onLoadModel={() => void handleLoadModel()}
          />
        )}
        {tab === "settings" && (
          <DictationView
            config={config}
            microphones={microphones}
            onUpdate={handleUpdateConfig}
            onRefreshMics={handleRefreshMics}
            onResetPillPosition={() => void invokeCmd("reset_pill_position")}
          />
        )}
        {tab === "history" && (
          <HistoryView
            entries={history}
            hotkey={config.hotkey}
            undoCount={undoCount}
            onCopy={(text) => void invokeCmd("copy_text", { text })}
            onClear={handleClearHistory}
            onUndoClear={handleUndoClear}
          />
        )}
      </main>

      <footer className="footer-bar">
        <div className="footer-status" role="status">
          <span className={statusTagClass}>{statusTagLabel}</span>
          <span>{engineStatus.message}</span>
        </div>
        <button
          type="button"
          className="btn-primary"
          disabled={!canDictate}
          onClick={() => void invokeCmd("toggle_dictation")}
        >
          {isRecording ? "Parar ditado" : "Ditar com pílula"}
        </button>
      </footer>
    </div>
  );
}
