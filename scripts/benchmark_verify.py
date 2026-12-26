"""End-to-end backend verification & latency benchmark on RTX 5060."""

from __future__ import annotations

import sys
import time
import wave
from pathlib import Path

ROOT_DIR = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT_DIR))

from app.cuda_bootstrap import bootstrap_cuda_dlls

dirs = bootstrap_cuda_dlls(preload_onnxruntime=True)
print(f"[1] bootstrap_cuda_dlls registered {len(dirs)} dirs")

import numpy as np
from app.hardware import detect_hardware
from app.engines.manager import EngineManager
from app.models_catalog import get_model_status, MODELS

SAMPLE_WAV = Path(r"C:\Tools\Faster-Whisper-XXL\webui\uploads\1793947009_d4c1ad\converted_16k.wav")


def load_wav_16k_f32(path: Path) -> np.ndarray:
    with wave.open(str(path), "rb") as wf:
        assert wf.getnchannels() == 1, f"Expected mono, got {wf.getnchannels()}"
        assert wf.getframerate() == 16000, f"Expected 16kHz, got {wf.getframerate()}"
        raw = wf.readframes(wf.getnframes())
    return np.frombuffer(raw, dtype=np.int16).astype(np.float32) / 32768.0


def wait_ready(mgr: EngineManager, timeout_s: float = 300.0) -> None:
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout_s:
        if mgr.state == "ready":
            return
        if mgr.state == "error":
            raise RuntimeError(f"Engine error: {mgr.last_error}")
        time.sleep(0.25)
    raise TimeoutError("Timed out waiting for model load")


def main() -> int:
    hw = detect_hardware()
    print("[2] HardwareProfile:")
    print(f"    GPU: {hw.gpu_name} | VRAM: {hw.vram_total_mb} MB | Driver: {hw.driver_version}")
    print(f"    ONNX CUDA: {hw.onnx_cuda_ready} | CT2 CUDA: {hw.ct2_cuda_ready}")
    print(f"    CPU: {hw.cpu_name} ({hw.cpu_threads} threads) | RAM: {hw.ram_gb} GB")
    print(f"    Recommended: {hw.recommended_model_id} on {hw.recommended_device}")
    print(f"    Reason: {hw.recommendation_reason}")

    print("[3] Model cache status:")
    for spec in MODELS:
        print(f"    {spec.id:26s} -> {get_model_status(spec.id)}")

    audio = load_wav_16k_f32(SAMPLE_WAV)
    dur_s = audio.size / 16000.0
    print(f"[4] Loaded sample audio: {SAMPLE_WAV.name} ({dur_s:.2f}s, {audio.size} samples)")

    def _on_status(state: str, msg: str, mid: str) -> None:
        print(f"    [status] {state:11s} | {mid:24s} | {msg}")

    mgr = EngineManager(hardware=hw, on_status=_on_status)

    # Test 1: Parakeet TDT 0.6B v3 on CUDA
    print("\n[5] Loading & benchmarking parakeet-tdt-0.6b-v3 on CUDA...")
    t_load = time.perf_counter()
    mgr.load_model_async("parakeet-tdt-0.6b-v3", device_preference="cuda", allow_fallback=False)
    wait_ready(mgr)
    print(f"    Load time: {(time.perf_counter() - t_load):.2f}s | Info: {mgr.info()}")
    text_p, lat_p = mgr.transcribe(audio, language="pt", is_partial=False)
    print(f"    Parakeet latency: {lat_p} ms (RTF={lat_p / 1000.0 / dur_s:.4f})")
    print(f"    Parakeet text: {text_p!r}")

    # Test 2: Switch to Whisper Large v3 Turbo on CUDA float16
    print("\n[6] Switching to whisper-large-v3-turbo on CUDA float16...")
    t_load = time.perf_counter()
    mgr.load_model_async("whisper-large-v3-turbo", device_preference="cuda", allow_fallback=False)
    wait_ready(mgr)
    print(f"    Load time: {(time.perf_counter() - t_load):.2f}s | Info: {mgr.info()}")
    text_w, lat_w = mgr.transcribe(audio, language="pt", is_partial=False)
    print(f"    Whisper Turbo latency: {lat_w} ms (RTF={lat_w / 1000.0 / dur_s:.4f})")
    print(f"    Whisper Turbo text: {text_w!r}")

    mgr.shutdown()
    print("\n[7] Clean shutdown complete.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
