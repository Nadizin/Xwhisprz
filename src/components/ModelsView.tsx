import type { EngineStatus, HardwareProfile, ModelSpec } from "../lib/types";

interface ModelsViewProps {
  hardware: HardwareProfile | null;
  models: ModelSpec[];
  savedAutoFastest: boolean;
  savedSelectedModel: string;
  pendingAutoFastest: boolean;
  pendingModelId: string;
  engineStatus: EngineStatus;
  applyError: string;
  onPendingToggleAuto: (checked: boolean) => void;
  onPendingSelectModel: (modelId: string) => void;
  onApplyModel: () => void;
  onCancelPending: () => void;
  onRedetect: () => void;
  onRetry: () => void;
  onUnloadModel: () => void;
  onLoadModel: () => void;
}

export function ModelsView({
  hardware,
  models,
  savedAutoFastest,
  savedSelectedModel,
  pendingAutoFastest,
  pendingModelId,
  engineStatus,
  applyError,
  onPendingToggleAuto,
  onPendingSelectModel,
  onApplyModel,
  onCancelPending,
  onRedetect,
  onRetry,
  onUnloadModel,
  onLoadModel,
}: ModelsViewProps) {
  const recommendedId = hardware?.recommended_model_id ?? "parakeet-tdt-0.6b-v3";
  const loadedModelId = engineStatus.state === "ready" ? engineStatus.model_id : "";
  const effectivePendingId = pendingAutoFastest
    ? recommendedId
    : pendingModelId || savedSelectedModel || recommendedId;
  const effectiveSavedId = savedAutoFastest
    ? recommendedId
    : savedSelectedModel || recommendedId;

  const hasPendingChanges =
    pendingAutoFastest !== savedAutoFastest ||
    effectivePendingId !== effectiveSavedId ||
    (engineStatus.state === "ready" && effectivePendingId !== loadedModelId);

  const isBusy = engineStatus.state === "loading" || engineStatus.state === "downloading";
  const isUnloaded = engineStatus.state === "unloaded" || engineStatus.state === "idle";
  const pendingSpec = models.find((m) => m.id === effectivePendingId);
  const loadedSpec = models.find((m) => m.id === loadedModelId);

  return (
    <section aria-labelledby="models-heading">
      <div className="view-header">
        <div>
          <h2 id="models-heading" className="view-title">Modelos e hardware</h2>
          <p className="view-note">
            Escolha um modelo abaixo e clique em Aplicar modelo para descarregar o anterior da memória.
          </p>
        </div>
        <div className="view-header-actions">
          {engineStatus.state === "ready" && (
            <button type="button" className="btn-secondary" onClick={onUnloadModel}>
              Descarregar modelo
            </button>
          )}
          {isUnloaded && (
            <button type="button" className="btn-secondary" onClick={onLoadModel}>
              Carregar modelo
            </button>
          )}
          <button type="button" className="btn-secondary" onClick={onRedetect}>
            Detectar novamente
          </button>
        </div>
      </div>

      <div className="hw-strip" aria-label="Hardware detectado">
        <div className="hw-cell">
          <span className="hw-label">GPU</span>
          <span className="hw-value" title={hardware?.gpu_name ?? "Detectando"}>
            {hardware ? (hardware.gpu_available ? hardware.gpu_name : "Não detectada") : "Detectando"}
          </span>
          <span className="hw-sub">
            {hardware && hardware.gpu_available
              ? `${hardware.vram_total_gb.toFixed(1)} GB VRAM`
              : "Modo CPU"}
          </span>
        </div>
        <div className="hw-cell">
          <span className="hw-label">Aceleração</span>
          <span className="hw-value" title={hardware?.cuda_summary ?? ""}>
            {hardware?.cuda_summary
              ? hardware.cuda_summary.replace("ONNX CUDA + CTranslate2 CUDA", "ONNX + CTranslate2 CUDA")
              : "Verificando"}
          </span>
          <span className="hw-sub">
            {hardware?.driver_version ? `Driver ${hardware.driver_version}` : "Sem driver NVIDIA"}
          </span>
        </div>
        <div className="hw-cell">
          <span className="hw-label">Em memória</span>
          <span className="hw-value" title={loadedSpec?.name ?? engineStatus.model_label}>
            {loadedSpec?.short_name || (isBusy ? "Trocando..." : isUnloaded ? "Descarregado" : "Nenhum")}
          </span>
          <span className="hw-sub">
            {engineStatus.device
              ? `${engineStatus.device.toUpperCase()} ${engineStatus.compute_type}`
              : isUnloaded
                ? "Recarrega ao ditar"
                : hardware
                  ? `${hardware.cpu_threads} threads  ${hardware.ram_gb.toFixed(0)} GB`
                  : ""}
          </span>
        </div>
      </div>

      <div className="toggle-row">
        <label htmlFor="auto-fastest">
          <input
            id="auto-fastest"
            type="checkbox"
            checked={pendingAutoFastest}
            onChange={(e) => onPendingToggleAuto(e.target.checked)}
          />
          Selecionar automaticamente o modelo mais rápido para este computador
        </label>
      </div>

      {hasPendingChanges && (
        <div className="apply-bar" role="region" aria-label="Alteração de modelo pendente">
          <div className="apply-bar-text">
            <span className="apply-bar-label">Pronto para aplicar</span>
            <span className="apply-bar-name">
              {pendingAutoFastest
                ? `Automático (${pendingSpec?.short_name ?? recommendedId})`
                : pendingSpec?.name ?? effectivePendingId}
            </span>
          </div>
          <div className="apply-bar-actions">
            <button type="button" className="btn-secondary" onClick={onCancelPending} disabled={isBusy}>
              Cancelar
            </button>
            <button type="button" className="btn-primary" onClick={onApplyModel} disabled={isBusy}>
              {isBusy ? "Aplicando..." : "Aplicar modelo"}
            </button>
          </div>
        </div>
      )}

      {(isBusy || engineStatus.state === "error" || Boolean(applyError)) && (
        <div
          className={`progress-banner${engineStatus.state === "error" || applyError ? " is-error" : ""}`}
          role={engineStatus.state === "error" || applyError ? "alert" : "status"}
        >
          <span>{applyError || engineStatus.message}</span>
          {isBusy ? (
            <div className="progress-bar-track" aria-hidden="true">
              <div className="progress-bar-indeterminate" />
            </div>
          ) : (
            <button type="button" className="btn-secondary" onClick={onRetry}>
              Tentar novamente
            </button>
          )}
        </div>
      )}

      <div className="model-list" role="radiogroup" aria-label="Modelos disponíveis">
        {models.map((model) => {
          const isSelected = model.id === effectivePendingId;
          const isLoaded = model.id === loadedModelId;
          const isRec = model.id === recommendedId;
          const cacheBadge = model.cache_status.badge;
          const cacheClass = model.cache_status.available_locally
            ? "model-cache is-local"
            : cacheBadge.toLowerCase().includes("incompleto")
              ? "model-cache is-warn"
              : "model-cache";

          return (
            <button
              key={model.id}
              type="button"
              role="radio"
              aria-checked={isSelected}
              className="model-row"
              onClick={() => onPendingSelectModel(model.id)}
            >
              <span className="radio-ring" aria-hidden="true">
                {isSelected && <span className="radio-dot" />}
              </span>
              <span className="model-main">
                <span className="model-title-line">
                  <span className="model-name">{model.name}</span>
                  {isLoaded && <span className="model-mem-tag">Em memória</span>}
                  {isSelected && !isLoaded && hasPendingChanges && (
                    <span className="model-pending-tag">Pendente</span>
                  )}
                  {isRec && <span className="model-rec-tag">Recomendado</span>}
                </span>
                <span className="model-desc">{model.description}</span>
                <span className="model-note">{model.pt_br_note}</span>
              </span>
              <span className={cacheClass}>{cacheBadge}</span>
              <span className="model-metrics">{model.size_label}</span>
            </button>
          );
        })}
      </div>
    </section>
  );
}
