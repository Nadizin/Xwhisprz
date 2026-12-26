"""Abstract speech recognition engine interface."""

from __future__ import annotations

from abc import ABC, abstractmethod
from typing import Callable, Dict, Optional

import numpy as np

ProgressCallback = Optional[Callable[[str, str], None]]


class SpeechEngine(ABC):
    def __init__(self, model_id: str, device: str) -> None:
        self.model_id = model_id
        self.device = device
        self.active_device = device
        self.compute_type = ""
        self.loaded = False

    @abstractmethod
    def load(self, progress_cb: ProgressCallback = None) -> None:
        """Load weights into memory/VRAM and run warmup."""

    @abstractmethod
    def unload(self) -> None:
        """Release model resources."""

    @abstractmethod
    def transcribe(
        self,
        audio_16k_f32: np.ndarray,
        language: str = "pt",
        is_partial: bool = False,
    ) -> str:
        """Transcribe 16 kHz mono float32 audio and return clean text."""

    def info(self) -> Dict[str, object]:
        return {
            "model_id": self.model_id,
            "requested_device": self.device,
            "active_device": self.active_device,
            "compute_type": self.compute_type,
            "loaded": self.loaded,
        }
