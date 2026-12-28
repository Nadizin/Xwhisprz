import { useEffect, useState } from "react";
import { formatHotkey, invokeCmd } from "../lib/tauri";
import type { AppConfig, AudioInputDevice, ThemeId } from "../lib/types";

interface DictationViewProps {
  config: AppConfig;
  microphones: AudioInputDevice[];
  onUpdate: (updates: Partial<AppConfig>) => void;
  onRefreshMics: () => void;
  onResetPillPosition: () => void;
}

const DEFAULT_HOTKEY = "rctrl";

// Researched non-conflicting Windows dictation hotkeys (no Alt+Space)
const HOTKEY_PRESETS = [
  { value: "rctrl", label: "Ctrl Direito" },
  { value: "ctrl+win", label: "Ctrl + Win" },
  { value: "ctrl+win+space", label: "Ctrl + Win + Space" },
  { value: "ralt", label: "Alt Direito" },
  { value: "ctrl+shift+space", label: "Ctrl + Shift + Space" },
  { value: "f9", label: "F9" },
];

const THEME_OPTIONS: Array<{
  id: ThemeId;
  label: string;
  bg: string;
  accent: string;
}> = [
  { id: "mono", label: "Mono", bg: "#1b1b1e", accent: "#f4f4f5" },
  { id: "graphite", label: "Grafite", bg: "#181a1f", accent: "#10b981" },
  { id: "light", label: "Claro", bg: "#ffffff", accent: "#059669" },
  { id: "midnight", label: "Meia-noite", bg: "#0c0c0f", accent: "#0ea5e9" },
  { id: "amber", label: "Âmbar", bg: "#201c18", accent: "#d97706" },
];

const SIDE_MODIFIER_MAP: Record<string, string> = {
  ControlRight: "rctrl",
  ControlLeft: "lctrl",
  AltRight: "ralt",
  AltLeft: "lalt",
  ShiftRight: "rshift",
  ShiftLeft: "lshift",
};

export function DictationView({
  config,
  microphones,
  onUpdate,
  onRefreshMics,
  onResetPillPosition,
}: DictationViewProps) {
  const [capturing, setCapturing] = useState(false);

  useEffect(() => {
    void invokeCmd("set_hotkey_capture_mode", { active: capturing });
    if (!capturing) return;

    let soloModCode: string | null = null;
    let comboPressed = false;

    const onKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        setCapturing(false);
        return;
      }
      if (e.code in SIDE_MODIFIER_MAP) {
        if (!comboPressed) {
          soloModCode = e.code;
        }
        return;
      }
      if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) {
        return;
      }

      comboPressed = true;
      soloModCode = null;
      const parts: string[] = [];
      if (e.ctrlKey) parts.push("ctrl");
      if (e.shiftKey) parts.push("shift");
      if (e.altKey) parts.push("alt");
      if (e.metaKey) parts.push("win");

      let keyName = e.key === " " ? "space" : e.key.toLowerCase();
      if (e.code === "NumpadMultiply") keyName = "numpad_mul";
      parts.push(keyName);
      onUpdate({ hotkey: parts.join("+") });
      setCapturing(false);
    };

    const onKeyUp = (e: KeyboardEvent) => {
      if (!comboPressed && soloModCode && e.code === soloModCode) {
        e.preventDefault();
        e.stopPropagation();
        const mapped = SIDE_MODIFIER_MAP[soloModCode];
        soloModCode = null;
        if (mapped) {
          onUpdate({ hotkey: mapped });
          setCapturing(false);
        }
      }
    };

    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("keyup", onKeyUp, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("keyup", onKeyUp, true);
      void invokeCmd("set_hotkey_capture_mode", { active: false });
    };
  }, [capturing, onUpdate]);

  return (
    <section aria-labelledby="settings-heading">
      <div className="view-header">
        <div>
          <h2 id="settings-heading" className="view-title">Configurações</h2>
          <p className="view-note">
            Atalho global, aparência da interface, microfone e comportamento da pílula.
          </p>
        </div>
      </div>

      <div className="settings-group">
        <h3 className="group-heading">Atalho global</h3>

        <div className={`hotkey-recorder${capturing ? " is-capturing" : ""}`}>
          <div className="hotkey-current-wrap">
            <span className="hotkey-current-label">
              {capturing ? "Gravando novo atalho (Esc cancela)" : "Atalho atual"}
            </span>
            <span className="hotkey-current-value">
              {capturing ? "Pressione uma tecla ou combinação" : formatHotkey(config.hotkey)}
            </span>
          </div>
          <div className="hotkey-actions">
            {config.hotkey !== DEFAULT_HOTKEY && !capturing && (
              <button
                type="button"
                className="btn-quiet"
                onClick={() => onUpdate({ hotkey: DEFAULT_HOTKEY })}
              >
                Restaurar padrão
              </button>
            )}
            <button
              type="button"
              className={capturing ? "btn-secondary" : "btn-primary"}
              onClick={() => setCapturing((prev) => !prev)}
            >
              {capturing ? "Cancelar" : "Alterar atalho"}
            </button>
          </div>
        </div>

        <div className="preset-row" aria-label="Atalhos comuns em apps de ditado">
          {HOTKEY_PRESETS.map((preset) => (
            <button
              key={preset.value}
              type="button"
              className="preset-btn"
              aria-pressed={config.hotkey === preset.value}
              onClick={() => {
                setCapturing(false);
                onUpdate({ hotkey: preset.value });
              }}
            >
              {preset.label}
            </button>
          ))}
        </div>

        <div className="field-row" style={{ marginTop: "8px" }}>
          <label className="field-label" htmlFor="mode-select">Modo de ativação</label>
          <div className="field-control">
            <select
              id="mode-select"
              className="select-input"
              value={config.hotkey_mode}
              onChange={(e) =>
                onUpdate({ hotkey_mode: e.target.value === "hold" ? "hold" : "toggle" })
              }
            >
              <option value="toggle">Alternar (pressiona para iniciar e parar)</option>
              <option value="hold">Segurar para falar (solta para transcrever)</option>
            </select>
          </div>
        </div>
        <p className="field-hint">
          O padrão do Windows é Win + H; apps como Wispr Flow usam Ctrl + Win e Ctrl + Win + Space. Pressione Esc para cancelar a gravação.
        </p>
      </div>

      <div className="settings-group">
        <h3 className="group-heading">Aparência e tema</h3>
        <div className="theme-grid" role="radiogroup" aria-label="Tema da interface">
          {THEME_OPTIONS.map((theme) => {
            const active = (config.theme || "mono") === theme.id;
            return (
              <button
                key={theme.id}
                type="button"
                role="radio"
                aria-checked={active}
                className="theme-option"
                onClick={() => onUpdate({ theme: theme.id })}
              >
                <span
                  className="theme-swatch"
                  style={{ backgroundColor: theme.bg }}
                  aria-hidden="true"
                >
                  <span
                    className="theme-swatch-accent"
                    style={{ backgroundColor: theme.accent }}
                  />
                </span>
                <span className="theme-name">{theme.label}</span>
              </button>
            );
          })}
        </div>
        <p className="field-hint">O tema selecionado também é aplicado à pílula flutuante.</p>
      </div>

      <div className="settings-group">
        <h3 className="group-heading">Entrada e processamento</h3>

        <div className="field-row">
          <label className="field-label" htmlFor="lang-select">Idioma</label>
          <div className="field-control">
            <select
              id="lang-select"
              className="select-input"
              value={config.language}
              onChange={(e) => onUpdate({ language: e.target.value })}
            >
              <option value="pt">Português (PT-BR e PT)</option>
              <option value="auto">Automático</option>
              <option value="en">Inglês</option>
              <option value="es">Espanhol</option>
              <option value="fr">Francês</option>
              <option value="de">Alemão</option>
            </select>
          </div>
        </div>

        <div className="field-row">
          <label className="field-label" htmlFor="device-select">Processamento</label>
          <div className="field-control">
            <select
              id="device-select"
              className="select-input"
              value={config.device_preference}
              onChange={(e) =>
                onUpdate({
                  device_preference: e.target.value as "auto" | "cuda" | "cpu",
                })
              }
            >
              <option value="auto">Automático (GPU se disponível)</option>
              <option value="cuda">Forçar GPU NVIDIA CUDA</option>
              <option value="cpu">Forçar CPU</option>
            </select>
          </div>
        </div>

        <div className="field-row">
          <label className="field-label" htmlFor="mic-select">Microfone</label>
          <div className="field-control">
            <select
              id="mic-select"
              className="select-input"
              value={config.input_device ?? ""}
              onChange={(e) =>
                onUpdate({ input_device: e.target.value ? e.target.value : null })
              }
            >
              <option value="">Padrão do sistema</option>
              {microphones.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.name}{m.is_default ? " (padrão)" : ""}
                </option>
              ))}
            </select>
            <button type="button" className="btn-secondary" onClick={onRefreshMics}>
              Atualizar
            </button>
          </div>
        </div>

        <div className="field-row">
          <label className="field-label" htmlFor="idle-unload-select">
            Descarregar por inatividade
          </label>
          <div className="field-control">
            <select
              id="idle-unload-select"
              className="select-input"
              value={String(config.idle_unload_minutes ?? 3)}
              onChange={(e) =>
                onUpdate({ idle_unload_minutes: Number(e.target.value) })
              }
            >
              <option value="1">Após 1 minuto</option>
              <option value="3">Após 3 minutos (padrão)</option>
              <option value="5">Após 5 minutos</option>
              <option value="10">Após 10 minutos</option>
              <option value="30">Após 30 minutos</option>
              <option value="0">Nunca descarregar automaticamente</option>
            </select>
          </div>
        </div>
        <p className="field-hint">
          Libera RAM e VRAM quando ficar parado. Ao ditar ou transcrever de novo, o modelo recarrega sozinho.
        </p>
      </div>

      <div className="settings-group">
        <h3 className="group-heading">Pílula e inserção</h3>
        <div className="checkbox-list">
          <label className="checkbox-row" htmlFor="chk-stream">
            <input
              id="chk-stream"
              type="checkbox"
              checked={config.live_streaming_preview}
              onChange={(e) => onUpdate({ live_streaming_preview: e.target.checked })}
            />
            Mostrar prévia de texto em tempo real dentro da pílula
          </label>
          <label className="checkbox-row" htmlFor="chk-paste">
            <input
              id="chk-paste"
              type="checkbox"
              checked={config.auto_paste}
              onChange={(e) => onUpdate({ auto_paste: e.target.checked })}
            />
            Colar automaticamente no cursor ao terminar
          </label>
          <label className="checkbox-row" htmlFor="chk-restore">
            <input
              id="chk-restore"
              type="checkbox"
              checked={config.restore_clipboard}
              onChange={(e) => onUpdate({ restore_clipboard: e.target.checked })}
            />
            Restaurar área de transferência após colar
          </label>
          <label className="checkbox-row" htmlFor="chk-sound">
            <input
              id="chk-sound"
              type="checkbox"
              checked={config.sound_feedback}
              onChange={(e) => onUpdate({ sound_feedback: e.target.checked })}
            />
            Emitir som discreto ao iniciar e parar
          </label>
        </div>
        <div style={{ marginTop: "12px" }}>
          <button type="button" className="btn-secondary" onClick={onResetPillPosition}>
            Centralizar pílula flutuante
          </button>
        </div>
      </div>

      <div className="settings-group">
        <h3 className="group-heading">Sistema e bandeja</h3>
        <div className="checkbox-list">
          <label className="checkbox-row" htmlFor="chk-launch-startup">
            <input
              id="chk-launch-startup"
              type="checkbox"
              checked={config.launch_at_startup ?? false}
              onChange={(e) => onUpdate({ launch_at_startup: e.target.checked })}
            />
            Iniciar automaticamente com o sistema (minimizado na bandeja)
          </label>
          <label className="checkbox-row" htmlFor="chk-minimize-tray">
            <input
              id="chk-minimize-tray"
              type="checkbox"
              checked={config.minimize_to_tray ?? true}
              onChange={(e) => onUpdate({ minimize_to_tray: e.target.checked })}
            />
            Minimizar para a bandeja ao fechar a janela
          </label>
        </div>
        <p className="field-hint">
          Ao iniciar com o sistema, o aplicativo abre direto na bandeja do relógio. Quando minimizar para a bandeja está desativado, fechar a janela encerra o aplicativo por completo e descarrega os modelos da memória.
        </p>
      </div>
    </section>
  );
}
