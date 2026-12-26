"""Thread-safe speech engine lifecycle and switching manager."""

from __future__ import annotations

import ctypes
import gc
import logging
import os
import threading
import time
from typing import Callable, Dict, Optional

import numpy as np

from app.engines.base import SpeechEngine
from app.engines.parakeet_engine import ParakeetEngine
from app.engines.whisper_engine import WhisperEngine
from app.hardware import HardwareProfile
from app.models_catalog import get_model_spec

logger = logging.getLogger("xwhisprzx.engine")

StatusCallback = Optional[Callable[[str, str, str], None]]  # (state, message, active_model_id)


class EngineManager:
    def __init__(self, hardware: HardwareProfile, on_status: StatusCallback = None) -> None:
        self.hardware = hardware
        self.on_status = on_status

        self._engine_lock = threading.Lock()
        self._load_gen = 0
        self._gen_lock = threading.Lock()
        self._ready_event = threading.Event()
        self._engine: Optional[SpeechEngine] = None
        self._state: str = "idle"  # idle | downloading | loading | ready | unloaded | error
        self._status_message: str = "Aguardando modelo..."
        self._active_model_id: str = ""
        self._active_device: str = ""
        self._last_error: str = ""

    @property
    def state(self) -> str:
        return self._state

    @property
    def active_model_id(self) -> str:
        return self._active_model_id

    @property
    def active_device(self) -> str:
        return self._active_device

    @property
    def last_error(self) -> str:
        return self._last_error

    @property
    def is_ready(self) -> bool:
        return self._state == "ready" and self._engine is not None and self._engine.loaded

    def info(self) -> Dict[str, object]:
        eng = self._engine
        return {
            "state": self._state,
            "message": self._status_message,
            "active_model_id": self._active_model_id,
            "active_device": self._active_device,
            "compute_type": eng.compute_type if eng else "",
            "last_error": self._last_error,
        }

    def _emit_status(self, state: str, message: str, model_id: str) -> None:
        self._state = state
        self._status_message = message
        if state in ("ready", "error"):
            self._ready_event.set()
        else:
            self._ready_event.clear()
        if self.on_status:
            try:
                self.on_status(state, message, model_id)
            except Exception:
                pass

    @staticmethod
    def _trim_process_memory() -> None:
        gc.collect()
        if os.name != "nt":
            return
        try:
            k32 = ctypes.WinDLL("kernel32", use_last_error=True)
            k32.GetCurrentProcess.restype = ctypes.c_void_p
            k32.SetProcessWorkingSetSize.argtypes = [
                ctypes.c_void_p,
                ctypes.c_size_t,
                ctypes.c_size_t,
            ]
            k32.SetProcessWorkingSetSize.restype = ctypes.c_int
            handle = k32.GetCurrentProcess()
            k32.SetProcessWorkingSetSize(handle, ctypes.c_size_t(-1), ctypes.c_size_t(-1))
        except Exception:
            pass

    def wait_until_ready(self, timeout: float = 60.0) -> bool:
        """Block until the active model finishes loading/downloading or fails."""
        if self.is_ready:
            return True
        self._ready_event.wait(timeout=timeout)
        return self.is_ready

    def unload_model(self, reason: str = "manual") -> None:
        """Release the currently loaded model from RAM/VRAM and trim working set."""
        with self._gen_lock:
            self._load_gen += 1
            my_gen = self._load_gen
        self._ready_event.clear()
        self._state = "loading"

        with self._engine_lock:
            old = self._engine
            self._engine = None
            self._active_model_id = ""
            self._active_device = ""
            if old is not None:
                try:
                    old.unload()
                except Exception:
                    pass
                del old
            self._trim_process_memory()

        with self._gen_lock:
            if my_gen != self._load_gen:
                return

        self._last_error = ""
        msg = (
            "Descarregado por inatividade (recarrega ao ditar)"
            if reason == "idle"
            else "Descarregado da memória (recarrega ao ditar)"
        )
        self._emit_status("unloaded", msg, "")

    def resolve_device(self, model_id: str, device_preference: str = "auto") -> str:
        if device_preference == "cpu":
            return "cpu"
        spec = get_model_spec(model_id)
        if spec.engine == "onnx_asr":
            if self.hardware.gpu_available and self.hardware.onnx_cuda_ready:
                return "cuda"
            return "cpu"
        if self.hardware.gpu_available and self.hardware.ct2_cuda_ready:
            return "cuda"
        return "cpu"

    def _build_engine(self, model_id: str, device: str) -> SpeechEngine:
        spec = get_model_spec(model_id)
        if spec.engine == "onnx_asr":
            return ParakeetEngine(model_id=model_id, device=device)
        return WhisperEngine(model_id=model_id, device=device)

    def load_model_async(
        self,
        model_id: str,
        device_preference: str = "auto",
        allow_fallback: bool = True,
    ) -> None:
        with self._gen_lock:
            self._load_gen += 1
            my_gen = self._load_gen
        self._ready_event.clear()
        self._state = "loading"

        def _worker() -> None:
            spec = get_model_spec(model_id)
            device = self.resolve_device(model_id, device_preference)

            # Unload previous model FIRST so VRAM on 8 GB GPUs is freed before loading the new model
            with self._engine_lock:
                if self._engine is not None:
                    old = self._engine
                    old_name = get_model_spec(self._active_model_id).short_name if self._active_model_id else "anterior"
                    self._engine = None
                    self._active_model_id = ""
                    self._active_device = ""
                    self._emit_status("loading", f"Descarregando {old_name} da memória...", model_id)
                    try:
                        old.unload()
                    except Exception:
                        pass

            with self._gen_lock:
                if my_gen != self._load_gen:
                    return

            self._emit_status("loading", f"Carregando {spec.short_name} ({device.upper()})...", model_id)

            new_engine = self._build_engine(model_id, device)
            try:
                def _prog(stage: str, msg: str) -> None:
                    with self._gen_lock:
                        if my_gen != self._load_gen:
                            return
                    self._emit_status(stage, msg, model_id)

                new_engine.load(progress_cb=_prog)
                with self._gen_lock:
                    if my_gen != self._load_gen:
                        new_engine.unload()
                        return

                with self._engine_lock:
                    self._engine = new_engine
                    self._active_model_id = model_id
                    self._active_device = new_engine.active_device
                    self._last_error = ""

                self._emit_status(
                    "ready",
                    f"{spec.short_name} pronto ({new_engine.active_device.upper()} • {new_engine.compute_type})",
                    model_id,
                )
            except Exception as exc:
                err_str = str(exc)
                logger.exception("Failed loading model %s on %s", model_id, device)
                new_engine.unload()

                with self._gen_lock:
                    if my_gen != self._load_gen:
                        return

                # Automatic fallback from Parakeet CUDA to Whisper Large v3 Turbo CUDA if available
                if (
                    allow_fallback
                    and model_id == "parakeet-tdt-0.6b-v3"
                    and self.hardware.gpu_available
                    and self.hardware.ct2_cuda_ready
                ):
                    self._last_error = f"Parakeet falhou ({err_str}). Usando fallback Large v3 Turbo."
                    self._emit_status(
                        "loading",
                        "Parakeet indisponível — alternando para Large v3 Turbo (CUDA)...",
                        "whisper-large-v3-turbo",
                    )
                    self.load_model_async("whisper-large-v3-turbo", device_preference="cuda", allow_fallback=False)
                    return

                self._last_error = err_str
                self._emit_status("error", f"Erro ao carregar {spec.short_name}: {err_str}", model_id)

        threading.Thread(target=_worker, daemon=True, name=f"engine-load-{model_id}").start()

    def transcribe(
        self,
        audio_16k_f32: np.ndarray,
        language: str = "pt",
        is_partial: bool = False,
        timeout: Optional[float] = None,
    ) -> tuple[str, int]:
        """Run inference under lock. Returns (text, latency_ms)."""
        if is_partial and not self.is_ready:
            return "", 0
        if not is_partial and self._state in ("loading", "downloading"):
            wait_limit = 60.0 if timeout is None else max(float(timeout), 60.0)
            if not self.wait_until_ready(timeout=wait_limit):
                return "", 0

        acquired = (
            self._engine_lock.acquire(blocking=False)
            if (is_partial and timeout == 0)
            else self._engine_lock.acquire(timeout=-1 if timeout is None else timeout)
        )
        if not acquired:
            return "", 0
        try:
            if self._engine is None or not self._engine.loaded:
                return "", 0
            t0 = time.perf_counter()
            text = self._engine.transcribe(audio_16k_f32, language=language, is_partial=is_partial)
            latency_ms = int(round((time.perf_counter() - t0) * 1000.0))
            return text, latency_ms
        finally:
            self._engine_lock.release()

    def transcribe_with_segments(
        self,
        audio_16k_f32: np.ndarray,
        language: str = "pt",
        timeout: float = 120.0,
    ) -> tuple[str, list[dict[str, object]], int]:
        """Run full-file transcription with timestamps. Returns (text, segments, latency_ms)."""
        if self._state in ("loading", "downloading"):
            if not self.wait_until_ready(timeout=90.0):
                raise RuntimeError("Não foi possível carregar o modelo a tempo.")
        if not self._engine_lock.acquire(timeout=timeout):
            raise RuntimeError("O motor está ocupado no momento. Tente novamente.")
        try:
            if self._engine is None or not self._engine.loaded:
                raise RuntimeError("Nenhum modelo carregado em memória.")
            t0 = time.perf_counter()
            seg_fn = getattr(self._engine, "transcribe_segments", None)
            if callable(seg_fn):
                text, segments = seg_fn(audio_16k_f32, language=language)
            else:
                text = self._engine.transcribe(audio_16k_f32, language=language, is_partial=False)
                dur = round(float(audio_16k_f32.size) / 16000.0, 2)
                segments = [{"start": 0.0, "end": dur, "text": text}] if text else []
            latency_ms = int(round((time.perf_counter() - t0) * 1000.0))
            return text, segments, latency_ms
        finally:
            self._engine_lock.release()

    def shutdown(self) -> None:
        with self._gen_lock:
            self._load_gen += 1
        self._ready_event.clear()
        with self._engine_lock:
            if self._engine is not None:
                self._engine.unload()
                self._engine = None
            self._state = "idle"
