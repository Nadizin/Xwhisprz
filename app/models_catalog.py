"""Catalog of supported speech recognition models and local cache detection."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
from typing import Dict, List, Optional

XXL_MODELS_DIR = Path(r"C:\Tools\Faster-Whisper-XXL\_models")


@dataclass(frozen=True)
class ModelSpec:
    id: str
    name: str
    short_name: str
    provider_label: str
    engine: str  # "onnx_asr" | "faster_whisper"
    hf_id: str
    local_dir_name: Optional[str]
    vram_gb: float
    size_label: str
    speed_rating: int  # 1-5
    accuracy_rating: int  # 1-5
    pt_br_note: str
    description: str
    supports_language_param: bool = True
    is_realtime_star: bool = False


MODELS: List[ModelSpec] = [
    ModelSpec(
        id="parakeet-tdt-0.6b-v3",
        name="NVIDIA Parakeet TDT 0.6B v3",
        short_name="Parakeet v3",
        provider_label="NVIDIA • FastConformer + TDT",
        engine="onnx_asr",
        hf_id="nemo-parakeet-tdt-0.6b-v3",
        local_dir_name=None,
        vram_gb=1.6,
        size_label="~1.2 GB",
        speed_rating=5,
        accuracy_rating=4,
        pt_br_note="25 idiomas europeus incl. PT (treino focado em PT-EU; teste com gírias BR)",
        description="Arquitetura feita para baixíssima latência em GPU com pontuação e maiúsculas nativas.",
        supports_language_param=False,
        is_realtime_star=True,
    ),
    ModelSpec(
        id="whisper-large-v3-turbo",
        name="Whisper Large v3 Turbo",
        short_name="Large v3 Turbo",
        provider_label="OpenAI • Faster-Whisper",
        engine="faster_whisper",
        hf_id="deepdml/faster-whisper-large-v3-turbo-ct2",
        local_dir_name="faster-whisper-large-v3-turbo",
        vram_gb=2.6,
        size_label="~1.6 GB",
        speed_rating=4,
        accuracy_rating=5,
        pt_br_note="Melhor equilíbrio entre precisão em PT-BR e velocidade na GPU",
        description="Decoder reduzido para rodar várias vezes mais rápido que o Large v3 mantendo excelente fidelidade.",
        supports_language_param=True,
    ),
    ModelSpec(
        id="whisper-large-v3",
        name="Whisper Large v3",
        short_name="Large v3",
        provider_label="OpenAI • Faster-Whisper",
        engine="faster_whisper",
        hf_id="Systran/faster-whisper-large-v3",
        local_dir_name="faster-whisper-large-v3",
        vram_gb=4.5,
        size_label="~3.1 GB",
        speed_rating=2,
        accuracy_rating=5,
        pt_br_note="Máxima precisão em PT-BR, nomes próprios e sotaques complexos",
        description="Modelo completo de referência para transcrição fiel quando velocidade máxima não é prioridade.",
        supports_language_param=True,
    ),
    ModelSpec(
        id="whisper-medium",
        name="Whisper Medium",
        short_name="Medium",
        provider_label="OpenAI • Faster-Whisper",
        engine="faster_whisper",
        hf_id="Systran/faster-whisper-medium",
        local_dir_name="faster-whisper-medium",
        vram_gb=2.5,
        size_label="~1.5 GB",
        speed_rating=3,
        accuracy_rating=4,
        pt_br_note="Bom meio-termo para PT-BR em GPUs intermediárias ou CPU forte",
        description="Equilíbrio clássico entre tamanho, velocidade e qualidade multilíngue.",
        supports_language_param=True,
    ),
    ModelSpec(
        id="whisper-small",
        name="Whisper Small",
        short_name="Small",
        provider_label="OpenAI • Faster-Whisper",
        engine="faster_whisper",
        hf_id="Systran/faster-whisper-small",
        local_dir_name="faster-whisper-small",
        vram_gb=1.0,
        size_label="~480 MB",
        speed_rating=4,
        accuracy_rating=3,
        pt_br_note="Ótimo para rodar leve em CPU em PT-BR sem travar",
        description="Compacto, rápido e bem melhor em português que Tiny/Base.",
        supports_language_param=True,
    ),
    ModelSpec(
        id="whisper-base",
        name="Whisper Base",
        short_name="Base",
        provider_label="OpenAI • Faster-Whisper",
        engine="faster_whisper",
        hf_id="Systran/faster-whisper-base",
        local_dir_name="faster-whisper-base",
        vram_gb=0.6,
        size_label="~145 MB",
        speed_rating=5,
        accuracy_rating=2,
        pt_br_note="Muito leve; pode cometer pequenos erros de acentuação em PT-BR",
        description="Ultraleve para máquinas com pouca memória ou testes instantâneos.",
        supports_language_param=True,
    ),
    ModelSpec(
        id="whisper-tiny",
        name="Whisper Tiny",
        short_name="Tiny",
        provider_label="OpenAI • Faster-Whisper",
        engine="faster_whisper",
        hf_id="Systran/faster-whisper-tiny",
        local_dir_name="faster-whisper-tiny",
        vram_gb=0.4,
        size_label="~75 MB",
        speed_rating=5,
        accuracy_rating=1,
        pt_br_note="Velocidade máxima em CPU antiga; precisão limitada em PT-BR",
        description="O menor modelo Whisper disponível para uso com recursos mínimos.",
        supports_language_param=True,
    ),
]

MODEL_MAP: Dict[str, ModelSpec] = {m.id: m for m in MODELS}


def get_model_spec(model_id: str) -> ModelSpec:
    return MODEL_MAP.get(model_id, MODELS[0])


def get_xxl_local_path(spec: ModelSpec) -> Optional[Path]:
    """Return local Faster-Whisper-XXL folder if it exists and contains model.bin."""
    if spec.engine != "faster_whisper" or not spec.local_dir_name:
        return None
    candidate = XXL_MODELS_DIR / spec.local_dir_name
    if candidate.is_dir() and (candidate / "model.bin").is_file():
        return candidate
    return None


def _is_hf_repo_cached(repo_substring: str) -> bool:
    """Check standard Hugging Face Hub cache directories without network access."""
    try:
        from huggingface_hub.constants import HF_HUB_CACHE

        cache_dir = Path(HF_HUB_CACHE)
    except Exception:
        cache_dir = Path.home() / ".cache" / "huggingface" / "hub"

    if not cache_dir.is_dir():
        return False

    needle = repo_substring.lower().replace("/", "--")
    for item in cache_dir.iterdir():
        if item.is_dir() and item.name.startswith("models--") and needle in item.name.lower():
            snapshots = item / "snapshots"
            if snapshots.is_dir():
                for snap in snapshots.iterdir():
                    if snap.is_dir() and any(snap.iterdir()):
                        return True
    return False


def get_model_status(model_id: str) -> Dict[str, object]:
    """Return cache/download availability status for a model."""
    spec = get_model_spec(model_id)
    local_path = get_xxl_local_path(spec)
    if local_path is not None:
        return {
            "available_locally": True,
            "source": "xxl",
            "path": str(local_path),
            "badge": "Local (XXL)",
        }

    if spec.engine == "onnx_asr":
        cached = _is_hf_repo_cached("parakeet-tdt-0.6b-v3")
        return {
            "available_locally": cached,
            "source": "hf_cache" if cached else "download",
            "path": None,
            "badge": "Em cache" if cached else "Baixar",
        }

    # Faster-whisper HF cache check
    short_key = spec.id.replace("whisper-", "")
    cached = _is_hf_repo_cached(f"faster-whisper-{short_key}") or _is_hf_repo_cached(spec.hf_id)
    # Distinguish incomplete XXL folder
    xxl_dir = XXL_MODELS_DIR / spec.local_dir_name if spec.local_dir_name else None
    incomplete = bool(xxl_dir and xxl_dir.is_dir() and not (xxl_dir / "model.bin").is_file())
    return {
        "available_locally": cached,
        "source": "hf_cache" if cached else "download",
        "path": None,
        "badge": "Em cache" if cached else ("Incompleto • Baixar" if incomplete else "Baixar"),
    }
