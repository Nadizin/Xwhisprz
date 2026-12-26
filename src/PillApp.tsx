import { useEffect, useLayoutEffect, useState } from "react";
import { MicBrandIcon } from "./components/MicBrandIcon";
import { WaveformCanvas } from "./components/WaveformCanvas";
import { invokeCmd, isPreviewMode, listenEvent } from "./lib/tauri";
import type {
  AppConfig,
  BootstrapState,
  PillLevelsPayload,
  PillStatePayload,
  ThemeId,
} from "./lib/types";

function formatElapsed(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const m = Math.floor(s / 60);
  const rem = s % 60;
  return `${m}:${String(rem).padStart(2, "0")}`;
}

function previewStateFromUrl(): PillStatePayload {
  const mode = new URLSearchParams(window.location.search).get("state");
  if (mode === "streaming") {
    return {
      phase: "listening",
      model_label: "Parakeet v3",
      partial: "Testando ditado compacto no Windows.",
      elapsed_s: 6,
    };
  }
  if (mode === "done") {
    return {
      phase: "done",
      model_label: "Parakeet v3",
      text: "Testando ditado compacto.",
      latency_ms: 186,
    };
  }
  if (mode === "transcribing") {
    return {
      phase: "transcribing",
      model_label: "Parakeet v3",
    };
  }
  return {
    phase: "listening",
    model_label: "Parakeet v3",
    partial: "",
    elapsed_s: 4,
  };
}

function initialThemeFromUrl(): ThemeId {
  const param = new URLSearchParams(window.location.search).get("theme");
  if (param === "graphite" || param === "light" || param === "midnight" || param === "amber") {
    return param;
  }
  return "mono";
}

const PREVIEW_BARS = Array.from({ length: 24 }, (_, i) => {
  const wave = Math.abs(Math.sin(i * 0.45));
  const env = Math.sin((i / 23) * Math.PI);
  return Math.max(0.14, Math.min(0.95, 0.14 + wave * env * 0.84));
});

export function PillApp() {
  const preview = isPreviewMode();
  const [theme, setTheme] = useState<ThemeId>(() => (preview ? initialThemeFromUrl() : "mono"));
  const [state, setState] = useState<PillStatePayload>(() =>
    preview ? previewStateFromUrl() : { phase: "hidden", model_label: "Parakeet v3" },
  );
  const [bars, setBars] = useState<number[]>(() =>
    preview ? PREVIEW_BARS : new Array(24).fill(0.1),
  );
  const [elapsed, setElapsed] = useState<number>(() =>
    preview ? (previewStateFromUrl().elapsed_s ?? 0) : 0,
  );
  const [hovered, setHovered] = useState(false);

  useLayoutEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);

  useEffect(() => {
    if (preview) return;
    let mounted = true;
    const unlisteners: Array<() => void> = [];

    (async () => {
      try {
        const boot = await invokeCmd<BootstrapState>("get_bootstrap_state");
        if (mounted && boot?.config?.theme) {
          setTheme(boot.config.theme);
        }
      } catch {
        // Keep default monochrome theme
      }

      unlisteners.push(
        await listenEvent<AppConfig>("config:updated", (payload) => {
          if (mounted && payload?.theme) setTheme(payload.theme);
        }),
      );
      unlisteners.push(
        await listenEvent<PillStatePayload>("pill:state", (payload) => {
          if (!mounted) return;
          setState((prev) => ({
            ...prev,
            ...payload,
            partial:
              payload.phase === "listening" && payload.partial === ""
                ? ""
                : payload.partial ?? prev.partial,
          }));
          if (payload.phase === "listening") {
            setElapsed(payload.elapsed_s ?? 0);
            setBars(new Array(24).fill(0.1));
          }
        }),
      );
      unlisteners.push(
        await listenEvent<{ text: string }>("pill:partial", (payload) => {
          if (!mounted) return;
          setState((prev) => (prev.phase === "listening" ? { ...prev, partial: payload.text } : prev));
        }),
      );
      unlisteners.push(
        await listenEvent<PillLevelsPayload>("pill:levels", (payload) => {
          if (!mounted) return;
          setBars(payload.bars);
          setElapsed(payload.elapsed_s);
        }),
      );
    })();

    return () => {
      mounted = false;
      for (const fn of unlisteners) fn();
    };
  }, [preview]);

  const transcript =
    state.phase === "listening"
      ? state.partial || ""
      : state.phase === "done"
        ? state.text || ""
        : "";
  const isExpanded = Boolean(transcript);

  const shellClass = [
    "pill-shell",
    isExpanded ? "is-expanded" : "",
    state.phase === "listening" ? "is-listening" : "",
    state.phase === "done" ? "is-done" : "",
    state.phase === "error" ? "is-error" : "",
  ]
    .filter(Boolean)
    .join(" ");

  const handleDragStart = async (e: React.MouseEvent) => {
    if (preview || (e.target as HTMLElement).closest("button")) return;
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      const win = getCurrentWindow();
      await win.startDragging();
      const pos = await win.outerPosition();
      await invokeCmd("save_pill_position", { x: pos.x, y: pos.y });
    } catch {
      // Ignore drag errors outside Tauri
    }
  };

  return (
    <div className="pill-stage">
      <div
        className={shellClass}
        role="status"
        aria-live="polite"
        title={state.model_label || undefined}
        onMouseEnter={() => setHovered(true)}
        onMouseLeave={() => setHovered(false)}
        onMouseDown={handleDragStart}
      >
        <div className="pill-top">
          <div className={`pill-icon-slot${state.phase === "error" ? " is-error" : ""}`}>
            {state.phase === "done" ? (
              <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <path
                  d="M3.2 8.4L6.4 11.6L12.8 4.4"
                  stroke="currentColor"
                  strokeWidth="2.1"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
            ) : state.phase === "error" ? (
              <svg width="12" height="12" viewBox="0 0 14 14" fill="none" aria-hidden="true">
                <path
                  d="M3 3L11 11M11 3L3 11"
                  stroke="currentColor"
                  strokeWidth="2"
                  strokeLinecap="round"
                />
              </svg>
            ) : state.phase === "loading" || state.phase === "transcribing" ? (
              <span className="pill-spinner" aria-hidden="true" />
            ) : (
              <MicBrandIcon size={15} />
            )}
          </div>

          <div className="pill-center">
            {state.phase === "listening" && (
              <WaveformCanvas bars={bars} active themeKey={theme} barCount={16} heightPx={18} />
            )}
            {state.phase === "transcribing" && (
              <div className="pill-shimmer" aria-label="Transcrevendo">
                <div className="pill-shimmer-bar" />
              </div>
            )}
            {state.phase === "loading" && (
              <span className="pill-status-text">{state.message || "Carregando..."}</span>
            )}
            {state.phase === "done" && (
              <span className="pill-status-text is-done">
                {state.latency_ms ? `${state.latency_ms} ms` : "Inserido"}
              </span>
            )}
            {state.phase === "error" && (
              <span className="pill-status-text is-error">
                {state.message || "Erro"}
              </span>
            )}
          </div>

          {hovered && state.phase === "listening" ? (
            <div className="pill-actions">
              <button
                type="button"
                className="pill-icon-btn is-cancel"
                aria-label="Cancelar ditado"
                onClick={() => void invokeCmd("cancel_dictation")}
              >
                <svg width="9" height="9" viewBox="0 0 12 12" fill="none" aria-hidden="true">
                  <path d="M2.5 2.5L9.5 9.5M9.5 2.5L2.5 9.5" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" />
                </svg>
              </button>
              <button
                type="button"
                className="pill-icon-btn is-confirm"
                aria-label="Finalizar e inserir texto"
                onClick={() => void invokeCmd("stop_dictation")}
              >
                <svg width="10" height="10" viewBox="0 0 14 14" fill="none" aria-hidden="true">
                  <path d="M2.5 7.2L5.5 10.2L11.5 3.8" stroke="currentColor" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round" />
                </svg>
              </button>
            </div>
          ) : state.phase === "listening" ? (
            <div className="pill-right">
              <span className="pill-timer">{formatElapsed(elapsed)}</span>
            </div>
          ) : null}
        </div>

        {transcript && <div className="pill-transcript">{transcript}</div>}
      </div>
    </div>
  );
}
