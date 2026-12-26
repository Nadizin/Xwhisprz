"""NVIDIA Parakeet TDT 0.6B v3 speech engine via onnx-asr + ONNX Runtime."""

from __future__ import annotations

import gc
import re
from typing import List, Optional

import numpy as np

from app.engines.base import ProgressCallback, SpeechEngine
from app.models_catalog import get_model_spec

MAX_CHUNK_SECONDS = 45.0
SAMPLE_RATE = 16000


def _extract_text(result: object) -> str:
    if result is None:
        return ""
    if isinstance(result, str):
        return result
    if isinstance(result, (list, tuple)):
        parts = [_extract_text(item) for item in result]
        return " ".join(p for p in parts if p)
    text_attr = getattr(result, "text", None)
    if isinstance(text_attr, str):
        return text_attr
    return str(result)


def _split_long_audio(audio: np.ndarray, max_seconds: float = MAX_CHUNK_SECONDS) -> List[np.ndarray]:
    """Split audio longer than max_seconds at lowest-energy points to avoid context overflow."""
    max_samples = int(max_seconds * SAMPLE_RATE)
    if audio.size <= max_samples:
        return [audio]

    chunks: List[np.ndarray] = []
    pos = 0
    total = audio.size
    search_window = int(3.0 * SAMPLE_RATE)
    frame = int(0.05 * SAMPLE_RATE)

    while pos < total:
        end = pos + max_samples
        if end >= total:
            chunks.append(audio[pos:])
            break
        win_start = max(pos + int(10.0 * SAMPLE_RATE), end - search_window)
        window = audio[win_start:end]
        n_frames = window.size // frame
        if n_frames > 0:
            reshaped = window[: n_frames * frame].reshape(n_frames, frame)
            energies = np.mean(reshaped * reshaped, axis=1)
            cut_rel = int(np.argmin(energies)) * frame + frame // 2
            cut = win_start + cut_rel
        else:
            cut = end
        chunks.append(audio[pos:cut])
        pos = cut
    return chunks


class ParakeetEngine(SpeechEngine):
    def __init__(self, model_id: str = "parakeet-tdt-0.6b-v3", device: str = "cuda") -> None:
        super().__init__(model_id=model_id, device=device)
        self.spec = get_model_spec(model_id)
        self._model = None

    def load(self, progress_cb: ProgressCallback = None) -> None:
        import onnx_asr
        import onnxruntime as ort

        avail = ort.get_available_providers()
        use_cuda = self.device == "cuda" and "CUDAExecutionProvider" in avail

        if progress_cb:
            progress_cb(
                "downloading",
                f"Preparando {self.spec.short_name} ({self.spec.size_label})...",
            )

        if use_cuda:
            providers = ["CUDAExecutionProvider", "CPUExecutionProvider"]
            # Try fp32/default first (Parakeet TDT v3 ONNX repo provides fp32 + int8; fp32 flies on RTX 5060)
            candidates = [None, "int8"]
            self.active_device = "cuda"
        else:
            providers = ["CPUExecutionProvider"]
            candidates = ["int8", None]
            self.active_device = "cpu"

        last_err: Optional[Exception] = None
        for quant in candidates:
            q_label = quant or "fp32"
            if progress_cb:
                progress_cb(
                    "loading",
                    f"Inicializando {self.spec.short_name} ({self.active_device.upper()} • {q_label})...",
                )
            try:
                kwargs = {
                    "providers": providers,
                }
                if quant is not None:
                    kwargs["quantization"] = quant
                model = onnx_asr.load_model(self.spec.hf_id, **kwargs)
                # Warmup with 0.5s silence to validate kernels & avoid first-call lag
                silence = np.zeros(8000, dtype=np.float32)
                _ = model.recognize(silence, sample_rate=SAMPLE_RATE)
                self._model = model
                self.compute_type = q_label
                self.loaded = True
                return
            except Exception as exc:
                last_err = exc
                self._model = None

        # If CUDA attempts all failed, raise so EngineManager can log/fallback cleanly
        raise RuntimeError(f"Falha ao carregar {self.spec.name} ({self.device}): {last_err}") from last_err

    def unload(self) -> None:
        if self._model is not None:
            del self._model
            self._model = None
        self.loaded = False
        gc.collect()

    def transcribe(
        self,
        audio_16k_f32: np.ndarray,
        language: str = "pt",
        is_partial: bool = False,
    ) -> str:
        if self._model is None or audio_16k_f32.size < 1600:
            return ""

        rms = float(np.sqrt(np.mean(audio_16k_f32 * audio_16k_f32) + 1e-12))
        if rms < 0.004:
            return ""

        audio = np.ascontiguousarray(audio_16k_f32, dtype=np.float32)
        chunks = _split_long_audio(audio) if audio.size > int(MAX_CHUNK_SECONDS * SAMPLE_RATE) else [audio]

        parts: List[str] = []
        for chunk in chunks:
            raw = self._model.recognize(chunk, sample_rate=SAMPLE_RATE)
            txt = _extract_text(raw).strip()
            if txt:
                parts.append(txt)

        text = re.sub(r"\s+", " ", " ".join(parts)).strip()
        return text

    def transcribe_segments(
        self,
        audio_16k_f32: np.ndarray,
        language: str = "pt",
    ) -> tuple[str, list[dict[str, object]]]:
        if self._model is None or audio_16k_f32.size < 1600:
            return "", []
        rms = float(np.sqrt(np.mean(audio_16k_f32 * audio_16k_f32) + 1e-12))
        if rms < 0.004:
            return "", []

        audio = np.ascontiguousarray(audio_16k_f32, dtype=np.float32)
        chunks = _split_long_audio(audio, max_seconds=25.0)
        segments: list[dict[str, object]] = []
        parts: list[str] = []
        cursor = 0.0
        for chunk in chunks:
            dur = float(chunk.size) / float(SAMPLE_RATE)
            raw = self._model.recognize(chunk, sample_rate=SAMPLE_RATE)
            txt = re.sub(r"\s+", " ", _extract_text(raw)).strip()
            if txt:
                segments.append(
                    {
                        "start": round(cursor, 2),
                        "end": round(cursor + dur, 2),
                        "text": txt,
                    }
                )
                parts.append(txt)
            cursor += dur
        full_text = re.sub(r"\s+", " ", " ".join(parts)).strip()
        return full_text, segments
