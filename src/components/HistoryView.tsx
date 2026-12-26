import { useState } from "react";
import { formatHotkey } from "../lib/tauri";
import type { HistoryEntry } from "../lib/types";

interface HistoryViewProps {
  entries: HistoryEntry[];
  hotkey: string;
  undoCount: number;
  onCopy: (text: string) => void;
  onClear: () => void;
  onUndoClear: () => void;
}

function formatDateTime(tsSeconds: number): string {
  const d = new Date(tsSeconds * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getDate())}/${pad(d.getMonth() + 1)} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export function HistoryView({
  entries,
  hotkey,
  undoCount,
  onCopy,
  onClear,
  onUndoClear,
}: HistoryViewProps) {
  const [copiedIdx, setCopiedIdx] = useState<number | null>(null);

  const handleCopy = (idx: number, text: string) => {
    onCopy(text);
    setCopiedIdx(idx);
    window.setTimeout(() => setCopiedIdx((cur) => (cur === idx ? null : cur)), 1400);
  };

  return (
    <section aria-labelledby="history-heading">
      <div className="view-header">
        <div>
          <h2 id="history-heading" className="view-title">Histórico</h2>
          <p className="view-note">Últimas 50 transcrições salvas localmente.</p>
        </div>
        <button
          type="button"
          className="btn-danger-quiet"
          disabled={entries.length === 0}
          onClick={onClear}
        >
          Limpar histórico
        </button>
      </div>

      {undoCount > 0 && (
        <div className="undo-bar" role="status">
          <span>{undoCount} transcrições removidas.</span>
          <button type="button" className="btn-secondary" onClick={onUndoClear}>
            Desfazer
          </button>
        </div>
      )}

      {entries.length === 0 ? (
        <p className="empty-state">
          Nenhuma transcrição ainda. Pressione{" "}
          <span className="mono">{formatHotkey(hotkey)}</span> em qualquer janela e fale.
        </p>
      ) : (
        <div className="history-list">
          {entries.map((entry, idx) => (
            <article key={`${entry.timestamp}-${idx}`} className="history-row">
              <div className="history-meta">
                <span>
                  {formatDateTime(entry.timestamp)}  {entry.model_name || entry.model_id}  {entry.latency_ms} ms ({entry.device.toUpperCase()})
                </span>
                <button
                  type="button"
                  className="btn-quiet"
                  onClick={() => handleCopy(idx, entry.text)}
                >
                  {copiedIdx === idx ? "Copiado" : "Copiar"}
                </button>
              </div>
              <p className="history-text">{entry.text}</p>
            </article>
          ))}
        </div>
      )}
    </section>
  );
}
