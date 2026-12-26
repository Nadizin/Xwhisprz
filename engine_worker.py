"""Headless JSON-RPC speech inference worker controlled by Xwhisprzx.exe over stdin/stdout."""

from __future__ import annotations

import base64
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import traceback
import wave
from dataclasses import asdict
from pathlib import Path
from typing import Any, Dict

# Preserve raw stdout pipe exclusively for line-delimited JSON-RPC messages
_RPC_OUT = os.fdopen(os.dup(sys.stdout.fileno()), "w", encoding="utf-8", buffering=1)
_RPC_LOCK = threading.Lock()
# Route any stray prints/warnings from ML libraries to stderr
sys.stdout = sys.stderr

ROOT_DIR = Path(__file__).resolve().parent
if str(ROOT_DIR) not in sys.path:
    sys.path.insert(0, str(ROOT_DIR))

from app.cuda_bootstrap import bootstrap_cuda_dlls

bootstrap_cuda_dlls(preload_onnxruntime=True)

import numpy as np

from app.engines.manager import EngineManager
from app.hardware import HardwareProfile, detect_hardware
from app.models_catalog import MODELS, get_model_status


def _send(payload: Dict[str, Any]) -> None:
    line = json.dumps(payload, ensure_ascii=False)
    with _RPC_LOCK:
        _RPC_OUT.write(line + "\n")
        _RPC_OUT.flush()


def _serialize_models() -> list[Dict[str, Any]]:
    items: list[Dict[str, Any]] = []
    for spec in MODELS:
        d = asdict(spec)
        d["cache_status"] = get_model_status(spec.id)
        items.append(d)
    return items


def _serialize_hardware(hw: HardwareProfile) -> Dict[str, Any]:
    d = asdict(hw)
    d["vram_total_gb"] = hw.vram_total_gb
    d["cuda_summary"] = hw.cuda_summary
    return d


def _find_ffmpeg() -> str | None:
    xxl_ffmpeg = Path(r"C:\Tools\Faster-Whisper-XXL\ffmpeg.exe")
    if xxl_ffmpeg.is_file():
        return str(xxl_ffmpeg)
    return shutil.which("ffmpeg")


def _load_media_as_16k_f32(file_path: Path) -> np.ndarray:
    """Load any audio/video file as 16 kHz mono float32 numpy array."""
    if not file_path.is_file():
        raise FileNotFoundError(f"Arquivo não encontrado: {file_path}")

    # Fast path for standard 16 kHz mono 16-bit PCM WAV
    if file_path.suffix.lower() == ".wav":
        try:
            with wave.open(str(file_path), "rb") as wf:
                if wf.getnchannels() == 1 and wf.getframerate() == 16000 and wf.getsampwidth() == 2:
                    raw = wf.readframes(wf.getnframes())
                    return np.frombuffer(raw, dtype=np.int16).astype(np.float32) / 32768.0
        except Exception:
            pass

    ffmpeg_exe = _find_ffmpeg()
    if not ffmpeg_exe:
        raise RuntimeError("ffmpeg não encontrado para converter este formato de mídia.")

    fd, tmp_wav = tempfile.mkstemp(prefix="xwhisprzx_conv_", suffix=".wav")
    os.close(fd)
    try:
        creationflags = 0x08000000 if os.name == "nt" else 0
        cmd = [
            ffmpeg_exe,
            "-y",
            "-i",
            str(file_path),
            "-vn",
            "-ar",
            "16000",
            "-ac",
            "1",
            "-c:a",
            "pcm_s16le",
            tmp_wav,
        ]
        res = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            creationflags=creationflags,
        )
        if res.returncode != 0 or not os.path.isfile(tmp_wav):
            raise RuntimeError(f"Falha ao converter áudio com ffmpeg: {(res.stderr or '').strip()[-300:]}")
        with wave.open(tmp_wav, "rb") as wf:
            raw = wf.readframes(wf.getnframes())
            return np.frombuffer(raw, dtype=np.int16).astype(np.float32) / 32768.0
    finally:
        try:
            os.remove(tmp_wav)
        except OSError:
            pass


def main() -> int:
    hw = detect_hardware()

    def _on_status(state: str, message: str, model_id: str) -> None:
        info = mgr.info()
        _send(
            {
                "event": "engine_status",
                "state": state,
                "message": message,
                "model_id": model_id,
                "device": info.get("active_device", ""),
                "compute_type": info.get("compute_type", ""),
            }
        )

    mgr = EngineManager(hardware=hw, on_status=_on_status)
    _send({"event": "worker_ready", "pid": os.getpid()})

    for raw_line in sys.stdin:
        line = raw_line.strip()
        if not line:
            continue
        req_id = None
        try:
            req = json.loads(line)
            req_id = req.get("id")
            cmd = req.get("cmd")

            if cmd == "init":
                _send(
                    {
                        "id": req_id,
                        "ok": True,
                        "hardware": _serialize_hardware(hw),
                        "models": _serialize_models(),
                        "engine": mgr.info(),
                    }
                )
            elif cmd == "redetect":
                hw = detect_hardware()
                mgr.hardware = hw
                _send(
                    {
                        "id": req_id,
                        "ok": True,
                        "hardware": _serialize_hardware(hw),
                        "models": _serialize_models(),
                    }
                )
            elif cmd == "load_model":
                model_id = str(req.get("model_id") or hw.recommended_model_id)
                device_pref = str(req.get("device_preference") or "auto")
                allow_fallback = bool(req.get("allow_fallback", True))
                mgr.load_model_async(
                    model_id=model_id,
                    device_preference=device_pref,
                    allow_fallback=allow_fallback,
                )
                _send({"id": req_id, "ok": True, "model_id": model_id})
            elif cmd == "unload_model":
                reason = str(req.get("reason") or "manual")
                mgr.unload_model(reason=reason)
                _send({"id": req_id, "ok": True, "reason": reason})
            elif cmd == "transcribe":
                pcm_b64 = req.get("pcm_b64", "")
                language = str(req.get("language") or "pt")
                is_partial = bool(req.get("is_partial", False))
                if not is_partial and mgr.state in ("unloaded", "idle"):
                    reload_model_id = str(req.get("model_id") or hw.recommended_model_id)
                    reload_device_pref = str(req.get("device_preference") or "auto")
                    mgr.load_model_async(
                        model_id=reload_model_id,
                        device_preference=reload_device_pref,
                        allow_fallback=True,
                    )
                    mgr.wait_until_ready(timeout=90.0)
                raw_bytes = base64.b64decode(pcm_b64) if pcm_b64 else b""
                audio = np.frombuffer(raw_bytes, dtype=np.float32).copy() if raw_bytes else np.zeros(0, dtype=np.float32)
                timeout = 0 if is_partial else 60.0
                text, latency_ms = mgr.transcribe(
                    audio,
                    language=language,
                    is_partial=is_partial,
                    timeout=timeout,
                )
                _send(
                    {
                        "id": req_id,
                        "ok": True,
                        "text": text,
                        "latency_ms": latency_ms,
                        "model_id": mgr.active_model_id,
                        "device": mgr.active_device,
                        "is_partial": is_partial,
                    }
                )
            elif cmd == "transcribe_file":
                file_path = Path(str(req.get("file_path") or ""))
                language = str(req.get("language") or "pt")
                if mgr.state in ("unloaded", "idle"):
                    reload_model_id = str(req.get("model_id") or hw.recommended_model_id)
                    reload_device_pref = str(req.get("device_preference") or "auto")
                    mgr.load_model_async(
                        model_id=reload_model_id,
                        device_preference=reload_device_pref,
                        allow_fallback=True,
                    )
                    mgr.wait_until_ready(timeout=90.0)
                audio = _load_media_as_16k_f32(file_path)
                audio_dur_s = round(float(audio.size) / 16000.0, 2)
                text, segments, latency_ms = mgr.transcribe_with_segments(
                    audio,
                    language=language,
                    timeout=180.0,
                )
                _send(
                    {
                        "id": req_id,
                        "ok": True,
                        "text": text,
                        "segments": segments,
                        "latency_ms": latency_ms,
                        "audio_duration_s": audio_dur_s,
                        "model_id": mgr.active_model_id,
                        "device": mgr.active_device,
                    }
                )
            elif cmd == "refresh_models":
                _send({"id": req_id, "ok": True, "models": _serialize_models()})
            elif cmd == "shutdown":
                mgr.shutdown()
                _send({"id": req_id, "ok": True})
                break
            else:
                _send({"id": req_id, "ok": False, "error": f"Unknown command: {cmd}"})
        except Exception as exc:
            traceback.print_exc(file=sys.stderr)
            _send({"id": req_id, "ok": False, "error": str(exc)})

    mgr.shutdown()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
