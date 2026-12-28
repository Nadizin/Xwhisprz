import { useEffect, useRef, useState } from "react";
import { formatSrt, invokeCmd, isPreviewMode, listenEvent } from "../lib/tauri";
import type {
  AudioInputDevice,
  EngineStatus,
  PillLevelsPayload,
  SelectedFileInfo,
  TranscribeResult,
  TranscriptSegment,
} from "../lib/types";
import { WaveformCanvas } from "./WaveformCanvas";

interface TranscribeViewProps {
  engineStatus: EngineStatus;
  language: string;
  theme: string;
  outputDevices: AudioInputDevice[];
  onRefreshOutputs: () => void;
  onOpenModels: () => void;
}

type StudioMode = "mic" | "system" | "file";
type OutputView = "text" | "segments";

function formatClock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const m = Math.floor(s / 60);
  return `${m}:${String(s % 60).padStart(2, "0")}`;
}

function formatBytes(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

function formatSegStamp(sec: number): string {
  const m = Math.floor(sec / 60);
  const s = (sec % 60).toFixed(1).padStart(4, "0");
  return `${String(m).padStart(2, "0")}:${s}`;
}

const PREVIEW_WAVE = Array.from({ length: 24 }, (_, i) => {
  const w = Math.abs(Math.sin(i * 0.45));
  const e = Math.sin((i / 23) * Math.PI);
  return Math.max(0.1, Math.min(0.92, 0.14 + w * e * 0.78));
});

export function TranscribeView({
  engineStatus,
  language,
  theme,
  outputDevices,
  onRefreshOutputs,
  onOpenModels,
}: TranscribeViewProps) {
  const preview = isPreviewMode();
  const initialMode = ((): StudioMode => {
    const m = new URLSearchParams(window.location.search).get("mode");
    if (m === "file") return "file";
    if (m === "system") return "system";
    return "mic";
  })();

  const [mode, setMode] = useState<StudioMode>(initialMode);
  const [selectedOutput, setSelectedOutput] = useState<string>("");
  const [studioPhase, setStudioPhase] = useState<"idle" | "recording" | "transcribing" | "error">("idle");
  const [studioError, setStudioError] = useState("");
  const [bars, setBars] = useState<number[]>(() =>
    preview ? PREVIEW_WAVE : new Array(24).fill(0.08),
  );
  const [elapsed, setElapsed] = useState(0);
  const recordStartMsRef = useRef<number>(0);
  const lastLevelMsRef = useRef<number>(0);
  const [selectedFile, setSelectedFile] = useState<SelectedFileInfo | null>(() =>
    preview && initialMode === "file"
      ? { path: "C:\\audio\\reuniao.mp3", name: "reuniao.mp3", size_bytes: 4_820_000 }
      : null,
  );
  const [isDragging, setIsDragging] = useState(false);
  const [fileBusy, setFileBusy] = useState(false);

  const [outputText, setOutputText] = useState<string>(() =>
    preview
      ? "Transcrição local rodando na GPU com pontuação automática."
      : "",
  );
  const [segments, setSegments] = useState<TranscriptSegment[]>(() =>
    preview
      ? [
          { start: 0.0, end: 4.1, text: "Transcrição local rodando na GPU" },
          { start: 4.1, end: 8.6, text: "com pontuação automática." },
        ]
      : [],
  );
  const [metaLine, setMetaLine] = useState<string>(() =>
    preview ? "Parakeet v3  CUDA  8.6 s  186 ms" : "",
  );
  const [outputView, setOutputView] = useState<OutputView>("text");
  const [copied, setCopied] = useState(false);
  const [saveNotice, setSaveNotice] = useState("");

  useEffect(() => {
    if (preview) return;
    let mounted = true;
    const unlisteners: Array<() => void> = [];

    (async () => {
      unlisteners.push(
        await listenEvent<{ phase: string; message?: string }>("studio:state", (p) => {
          if (!mounted) return;
          if (p.phase === "recording") {
            recordStartMsRef.current = Date.now();
            lastLevelMsRef.current = Date.now();
            setStudioPhase("recording");
            setStudioError("");
            setElapsed(0);
            setBars(new Array(24).fill(0.08));
          } else if (p.phase === "transcribing") {
            setStudioPhase("transcribing");
          } else if (p.phase === "error") {
            setStudioPhase("error");
            setStudioError(p.message || "Falha na transcrição.");
          } else {
            setStudioPhase("idle");
          }
        }),
      );
      unlisteners.push(
        await listenEvent<PillLevelsPayload>("studio:levels", (p) => {
          if (!mounted) return;
          lastLevelMsRef.current = Date.now();
          setBars(p.bars);
          setElapsed(p.elapsed_s);
        }),
      );
      unlisteners.push(
        await listenEvent<{ text: string }>("studio:partial", (p) => {
          if (!mounted) return;
          if (p.text) setOutputText(p.text);
        }),
      );
      unlisteners.push(
        await listenEvent<TranscribeResult>("studio:result", (res) => {
          if (!mounted) return;
          setOutputText(res.text || "");
          setSegments(res.segments || []);
          setOutputView("text");
          setMetaLine(
            `${res.model_name || res.model_id}  ${(res.device || "").toUpperCase()}  ${res.audio_duration_s.toFixed(1)} s  ${res.latency_ms} ms`,
          );
          setSaveNotice("");
        }),
      );

      // Tauri drag-and-drop for audio/video files
      try {
        const { getCurrentWebview } = await import("@tauri-apps/api/webview");
        const unDrag = await getCurrentWebview().onDragDropEvent((event) => {
          if (!mounted) return;
          if (event.payload.type === "over" || event.payload.type === "enter") {
            setIsDragging(true);
          } else if (event.payload.type === "leave") {
            setIsDragging(false);
          } else if (event.payload.type === "drop") {
            setIsDragging(false);
            const firstPath = event.payload.paths?.[0];
            if (firstPath) {
              setMode("file");
              setStudioError("");
              void invokeCmd<SelectedFileInfo>("inspect_media_file", { path: firstPath })
                .then((info) => {
                  if (mounted && info) setSelectedFile(info);
                })
                .catch((err) => {
                  if (mounted) setStudioError(String(err));
                });
            }
          }
        });
        unlisteners.push(unDrag);
      } catch {
        // Ignore outside Tauri
      }
    })();

    return () => {
      mounted = false;
      for (const fn of unlisteners) fn();
    };
  }, [preview]);

  useEffect(() => {
    if (studioPhase !== "recording" || preview) return;
    const id = window.setInterval(() => {
      const now = Date.now();
      if (recordStartMsRef.current > 0) {
        setElapsed((now - recordStartMsRef.current) / 1000);
      }
      if (now - lastLevelMsRef.current > 350) {
        setBars((prev) => prev.map((v) => 0.08 + (v - 0.08) * 0.7));
      }
    }, 200);
    return () => window.clearInterval(id);
  }, [studioPhase, preview]);

  const modelReady = engineStatus.state === "ready";
  const modelUnloaded = engineStatus.state === "unloaded" || engineStatus.state === "idle";
  const canTranscribeNow =
    modelReady || modelUnloaded || engineStatus.state === "loading";
  const isRecording = studioPhase === "recording";
  const isBusy = studioPhase === "transcribing" || fileBusy;
  const lockModeSwitch = isRecording || studioPhase === "transcribing";

  const handleToggleCapture = async (source: "mic" | "system") => {
    setStudioError("");
    setSaveNotice("");
    if (isRecording) {
      try {
        await invokeCmd("stop_studio_recording");
      } catch (err) {
        setStudioPhase("error");
        setStudioError(String(err));
      }
      return;
    }
    try {
      await invokeCmd(
        "start_studio_recording",
        source === "system"
          ? { source: "system", device: selectedOutput || null }
          : { source: "mic" },
      );
    } catch (err) {
      setStudioPhase("error");
      setStudioError(String(err));
    }
  };

  const handlePickFile = async () => {
    setStudioError("");
    try {
      const info = await invokeCmd<SelectedFileInfo | null>("pick_media_file");
      if (info) setSelectedFile(info);
    } catch (err) {
      setStudioError(String(err));
    }
  };

  const handleTranscribeFile = async () => {
    if (!selectedFile || !canTranscribeNow || fileBusy) return;
    setStudioError("");
    setSaveNotice("");
    setFileBusy(true);
    try {
      const res = await invokeCmd<TranscribeResult>("transcribe_file", {
        file_path: selectedFile.path,
        language,
      });
      setOutputText(res.text || "");
      setSegments(res.segments || []);
      setOutputView("text");
      setMetaLine(
        `${res.model_name || res.model_id}  ${(res.device || "").toUpperCase()}  ${res.audio_duration_s.toFixed(1)} s  ${res.latency_ms} ms`,
      );
    } catch (err) {
      setStudioError(String(err));
    } finally {
      setFileBusy(false);
    }
  };

  const handleCopy = async () => {
    if (!outputText.trim()) return;
    await invokeCmd("copy_text", { text: outputText });
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1400);
  };

  const handleSave = async (ext: "txt" | "srt") => {
    const content = ext === "srt" ? formatSrt(segments) : outputText;
    if (!content.trim()) return;
    const baseName = selectedFile
      ? selectedFile.name.replace(/\.[^.]+$/, "")
      : "transcricao";
    try {
      const savedPath = await invokeCmd<string | null>("save_text_file", {
        content,
        default_name: `${baseName}.${ext}`,
        ext,
      });
      if (savedPath) setSaveNotice(`Salvo em ${savedPath}`);
    } catch (err) {
      setStudioError(String(err));
    }
  };

  return (
    <section aria-labelledby="transcribe-heading">
      <div className="view-header">
        <div>
          <h2 id="transcribe-heading" className="view-title">Transcrever</h2>
          <p className="view-note">
            {modelUnloaded ? (
              "Modelo em espera (recarrega ao transcrever)"
            ) : (
              <>
                Modelo em memória: <span className="mono">{engineStatus.model_label || "nenhum"}</span>
                {engineStatus.device ? ` (${engineStatus.device.toUpperCase()} ${engineStatus.compute_type})` : ""}
              </>
            )}
          </p>
        </div>
        <button type="button" className="btn-secondary" onClick={onOpenModels}>
          Trocar modelo
        </button>
      </div>

      <div className="mode-tabs" role="tablist" aria-label="Fonte de áudio">
        <button
          type="button"
          role="tab"
          aria-selected={mode === "mic"}
          disabled={lockModeSwitch && mode !== "mic"}
          className="mode-tab-btn"
          onClick={() => setMode("mic")}
        >
          Microfone
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={mode === "system"}
          disabled={lockModeSwitch && mode !== "system"}
          className="mode-tab-btn"
          onClick={() => setMode("system")}
        >
          Áudio do sistema
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={mode === "file"}
          disabled={lockModeSwitch && mode !== "file"}
          className="mode-tab-btn"
          onClick={() => setMode("file")}
        >
          Arquivo de áudio ou vídeo
        </button>
      </div>

      {mode === "mic" ? (
        <div className="studio-panel" role="tabpanel" aria-label="Gravar do microfone">
          <div className="studio-wave-row">
            <div className="studio-wave-box">
              <WaveformCanvas bars={bars} active={isRecording || preview} themeKey={theme} barCount={24} heightPx={32} />
            </div>
            <span className="studio-timer mono">{formatClock(elapsed)}</span>
          </div>
          <div className="studio-controls">
            <button
              type="button"
              className="btn-primary"
              disabled={(!canTranscribeNow && !isRecording) || fileBusy || studioPhase === "transcribing"}
              onClick={() => void handleToggleCapture("mic")}
            >
              {isRecording
                ? "Parar e transcrever"
                : studioPhase === "transcribing"
                  ? "Transcrevendo..."
                  : "Iniciar gravação"}
            </button>
            {isRecording && (
              <button
                type="button"
                className="btn-secondary"
                onClick={() => void invokeCmd("cancel_studio_recording")}
              >
                Cancelar
              </button>
            )}
            <span className="studio-hint">
              Grava sem colar em outras janelas. A prévia aparece abaixo.
            </span>
          </div>
        </div>
      ) : mode === "system" ? (
        <div className="studio-panel" role="tabpanel" aria-label="Gravar áudio do sistema">
          <div className="studio-device-row">
            <label className="field-label" htmlFor="system-output-select">Saída de áudio</label>
            <select
              id="system-output-select"
              className="select-input"
              value={selectedOutput}
              disabled={lockModeSwitch}
              onChange={(e) => setSelectedOutput(e.target.value)}
            >
              <option value="">Padrão do sistema</option>
              {outputDevices.map((d) => (
                <option key={d.id} value={d.id}>
                  {d.name}{d.is_default ? " (padrão)" : ""}
                </option>
              ))}
            </select>
            <button
              type="button"
              className="btn-secondary"
              disabled={lockModeSwitch}
              onClick={onRefreshOutputs}
            >
              Atualizar
            </button>
          </div>
          <div className="studio-wave-row">
            <div className="studio-wave-box">
              <WaveformCanvas bars={bars} active={isRecording || preview} themeKey={theme} barCount={24} heightPx={32} />
            </div>
            <span className="studio-timer mono">{formatClock(elapsed)}</span>
          </div>
          <div className="studio-controls">
            <button
              type="button"
              className="btn-primary"
              disabled={(!canTranscribeNow && !isRecording) || fileBusy || studioPhase === "transcribing"}
              onClick={() => void handleToggleCapture("system")}
            >
              {isRecording
                ? "Parar e transcrever"
                : studioPhase === "transcribing"
                  ? "Transcrevendo..."
                  : "Gravar áudio do sistema"}
            </button>
            {isRecording && (
              <button
                type="button"
                className="btn-secondary"
                onClick={() => void invokeCmd("cancel_studio_recording")}
              >
                Cancelar
              </button>
            )}
            <span className="studio-hint">
              Captura o áudio reproduzido no PC (vídeos, chamadas, navegador) sem usar o microfone.
            </span>
          </div>
        </div>
      ) : (
        <div className="studio-panel" role="tabpanel" aria-label="Transcrever arquivo">
          {!selectedFile ? (
            <div className={`dropzone${isDragging ? " is-dragging" : ""}`}>
              <p className="dropzone-title">Arraste um arquivo de áudio ou vídeo para esta janela</p>
              <p className="dropzone-sub">MP3, WAV, M4A, AAC, FLAC, OGG, MP4, MKV, MOV ou WEBM</p>
              <button type="button" className="btn-secondary" onClick={() => void handlePickFile()}>
                Selecionar arquivo
              </button>
            </div>
          ) : (
            <div className="file-selected-row">
              <div className="file-selected-meta">
                <span className="file-selected-name">{selectedFile.name}</span>
                <span className="file-selected-size mono">{formatBytes(selectedFile.size_bytes)}</span>
              </div>
              <div className="file-selected-actions">
                <button
                  type="button"
                  className="btn-quiet"
                  disabled={fileBusy}
                  onClick={() => setSelectedFile(null)}
                >
                  Remover
                </button>
                <button
                  type="button"
                  className="btn-secondary"
                  disabled={fileBusy}
                  onClick={() => void handlePickFile()}
                >
                  Trocar
                </button>
                <button
                  type="button"
                  className="btn-primary"
                  disabled={!canTranscribeNow || fileBusy || isRecording}
                  onClick={() => void handleTranscribeFile()}
                >
                  {fileBusy ? "Transcrevendo..." : "Transcrever arquivo"}
                </button>
              </div>
            </div>
          )}
        </div>
      )}

      {(isBusy || Boolean(studioError)) && (
        <div
          className={`progress-banner${studioError ? " is-error" : ""}`}
          role={studioError ? "alert" : "status"}
        >
          <span>{studioError || "Processando áudio localmente..."}</span>
          {isBusy && !studioError && (
            <div className="progress-bar-track" aria-hidden="true">
              <div className="progress-bar-indeterminate" />
            </div>
          )}
        </div>
      )}

      <div className="transcript-section">
        <div className="transcript-header">
          <div className="transcript-meta-group">
            <label htmlFor="transcript-output" className="group-heading" style={{ margin: 0 }}>
              Resultado
            </label>
            {metaLine && <span className="transcript-meta mono">{metaLine}</span>}
          </div>
          {segments.length > 0 && (
            <div className="output-view-switch" role="group" aria-label="Formato de visualização">
              <button
                type="button"
                className="preset-btn"
                aria-pressed={outputView === "text"}
                onClick={() => setOutputView("text")}
              >
                Texto
              </button>
              <button
                type="button"
                className="preset-btn"
                aria-pressed={outputView === "segments"}
                onClick={() => setOutputView("segments")}
              >
                Segmentos ({segments.length})
              </button>
            </div>
          )}
        </div>

        {outputView === "text" ? (
          <textarea
            id="transcript-output"
            className="transcript-textarea"
            value={outputText}
            onChange={(e) => setOutputText(e.target.value)}
            placeholder="O texto transcrito aparecerá aqui. Você pode editar antes de copiar ou salvar."
            rows={7}
          />
        ) : (
          <div className="segments-list">
            {segments.map((seg, i) => (
              <div key={`${seg.start}-${i}`} className="segment-row">
                <span className="segment-time mono">
                  {formatSegStamp(seg.start)} - {formatSegStamp(seg.end)}
                </span>
                <span className="segment-text">{seg.text}</span>
              </div>
            ))}
          </div>
        )}

        <div className="transcript-actions">
          <button
            type="button"
            className="btn-primary"
            disabled={!outputText.trim()}
            onClick={() => void handleCopy()}
          >
            {copied ? "Copiado" : "Copiar texto"}
          </button>
          <button
            type="button"
            className="btn-secondary"
            disabled={!outputText.trim()}
            onClick={() => void handleSave("txt")}
          >
            Salvar .txt
          </button>
          <button
            type="button"
            className="btn-secondary"
            disabled={segments.length === 0}
            onClick={() => void handleSave("srt")}
          >
            Salvar .srt
          </button>
          <button
            type="button"
            className="btn-quiet"
            disabled={!outputText && segments.length === 0}
            onClick={() => {
              setOutputText("");
              setSegments([]);
              setMetaLine("");
              setSaveNotice("");
            }}
          >
            Limpar
          </button>
          {saveNotice && <span className="save-notice mono">{saveNotice}</span>}
        </div>
      </div>
    </section>
  );
}
