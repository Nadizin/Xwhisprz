"""Faster-Whisper (CTranslate2) speech engine with XXL local model reuse."""

from __future__ import annotations

import gc
import re
from typing import Optional

import numpy as np

from app.engines.base import ProgressCallback, SpeechEngine
from app.models_catalog import get_model_spec, get_xxl_local_path

# Common Whisper hallucinations on near-silent buffers
_SILENCE_HALLUCINATIONS = {
    "obrigado.",
    "obrigado!",
    "obrigada.",
    "obrigada!",
    "legendas pela comunidade amara.org",
    "inscreva-se no canal",
    "até a próxima!",
    "thank you.",
    "thanks for watching!",
    "...",
    ".",
}


class WhisperEngine(SpeechEngine):
    def __init__(self, model_id: str, device: str = "cuda") -> None:
        super().__init__(model_id=model_id, device=device)
        self.spec = get_model_spec(model_id)
        self._model = None
        self.source_label = ""

    def load(self, progress_cb: ProgressCallback = None) -> None:
        from faster_whisper import WhisperModel

        local_path = get_xxl_local_path(self.spec)
        if local_path is not None:
            model_arg = str(local_path)
            self.source_label = "Local (XXL)"
            if progress_cb:
                progress_cb("loading", f"Carregando {self.spec.short_name} do cache local XXL...")
        else:
            model_arg = self.spec.hf_id
            self.source_label = "HuggingFace"
            if progress_cb:
                progress_cb("downloading", f"Preparando {self.spec.short_name} ({self.spec.size_label})...")

        # Blackwell RTX 5060 rule: NEVER use int8/int8_float16 on CUDA; always float16
        use_cuda = self.device == "cuda"
        if use_cuda:
            compute_type = "float16"
            device_arg = "cuda"
        else:
            compute_type = "int8"
            device_arg = "cpu"

        self.active_device = device_arg
        self.compute_type = compute_type

        if progress_cb:
            progress_cb("loading", f"Inicializando {self.spec.short_name} ({device_arg.upper()} • {compute_type})...")

        self._model = WhisperModel(
            model_arg,
            device=device_arg,
            compute_type=compute_type,
        )

        # Quick warmup on short silence to avoid first-dictation JIT stall
        silence = np.zeros(8000, dtype=np.float32)
        try:
            segs, _ = self._model.transcribe(
                silence,
                language="pt",
                beam_size=1,
                vad_filter=False,
                without_timestamps=True,
            )
            list(segs)
        except Exception:
            pass

        self.loaded = True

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

        lang: Optional[str] = None if (not language or language == "auto") else language

        if is_partial:
            beam_size = 1
            best_of = 1
            vad_filter = True
        else:
            beam_size = 5 if self.model_id == "whisper-large-v3" else 2
            best_of = beam_size
            vad_filter = True

        segments, _ = self._model.transcribe(
            audio_16k_f32,
            language=lang,
            task="transcribe",
            beam_size=beam_size,
            best_of=best_of,
            temperature=0.0,
            condition_on_previous_text=False,
            without_timestamps=True,
            vad_filter=vad_filter,
            vad_parameters={"min_silence_duration_ms": 300},
        )
        text = " ".join(seg.text.strip() for seg in segments if seg.text.strip())
        text = re.sub(r"\s+", " ", text).strip()

        if rms < 0.012 and text.lower() in _SILENCE_HALLUCINATIONS:
            return ""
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

        lang: Optional[str] = None if (not language or language == "auto") else language
        beam_size = 5 if self.model_id == "whisper-large-v3" else 2
        raw_segments, _ = self._model.transcribe(
            audio_16k_f32,
            language=lang,
            task="transcribe",
            beam_size=beam_size,
            best_of=beam_size,
            temperature=0.0,
            condition_on_previous_text=False,
            without_timestamps=False,
            vad_filter=True,
            vad_parameters={"min_silence_duration_ms": 300},
        )
        segments: list[dict[str, object]] = []
        parts: list[str] = []
        for seg in raw_segments:
            txt = re.sub(r"\s+", " ", seg.text).strip()
            if not txt:
                continue
            segments.append(
                {
                    "start": round(float(seg.start), 2),
                    "end": round(float(seg.end), 2),
                    "text": txt,
                }
            )
            parts.append(txt)
        full_text = re.sub(r"\s+", " ", " ".join(parts)).strip()
        if rms < 0.012 and full_text.lower() in _SILENCE_HALLUCINATIONS:
            return "", []
        return full_text, segments
