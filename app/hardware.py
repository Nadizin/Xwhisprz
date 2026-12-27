"""Hardware detection and automatic fastest real-time model selection."""

from __future__ import annotations

import ctypes
import os
import platform
import shutil
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Dict, List, Tuple


@dataclass
class HardwareProfile:
    gpu_available: bool
    gpu_name: str
    vram_total_mb: int
    vram_free_mb: int
    driver_version: str
    onnx_cuda_ready: bool
    ct2_cuda_ready: bool
    cpu_name: str
    cpu_cores: int
    cpu_threads: int
    ram_gb: float
    recommended_model_id: str
    recommended_device: str  # "cuda" | "cpu"
    recommendation_reason: str

    @property
    def vram_total_gb(self) -> float:
        return round(self.vram_total_mb / 1024.0, 1) if self.vram_total_mb > 0 else 0.0

    @property
    def cuda_summary(self) -> str:
        parts = []
        if self.onnx_cuda_ready:
            parts.append("ONNX CUDA")
        if self.ct2_cuda_ready:
            parts.append("CTranslate2 CUDA")
        return " + ".join(parts) if parts else "CPU apenas"


def _clean_subprocess_env() -> Dict[str, str]:
    """Strip AppImage library/Python overrides so system tools like nvidia-smi work cleanly."""
    env = dict(os.environ)
    if os.name != "nt":
        appdir = env.get("APPDIR", "")
        if "LD_LIBRARY_PATH" in env:
            kept: List[str] = []
            for p in env["LD_LIBRARY_PATH"].split(os.pathsep):
                if not p:
                    continue
                if appdir and p.startswith(appdir):
                    continue
                if "/.mount_" in p or "/squashfs-root" in p:
                    continue
                kept.append(p)
            if kept:
                env["LD_LIBRARY_PATH"] = os.pathsep.join(kept)
            else:
                env.pop("LD_LIBRARY_PATH", None)
        for key in ("PYTHONHOME", "PYTHONPATH", "APPDIR", "APPIMAGE", "OWD"):
            env.pop(key, None)
    return env


def _nvidia_smi_candidates() -> List[str]:
    found: List[str] = []
    which_smi = shutil.which("nvidia-smi")
    if which_smi:
        found.append(which_smi)
    if os.name != "nt":
        for p in (
            "/usr/bin/nvidia-smi",
            "/usr/local/bin/nvidia-smi",
            "/run/current-system/sw/bin/nvidia-smi",
            "/usr/lib/nvidia/nvidia-smi",
        ):
            if os.path.isfile(p) and p not in found:
                found.append(p)
    elif not found:
        found.append("nvidia-smi")
    return found


def _detect_linux_proc_nvidia() -> Tuple[bool, str]:
    """Fallback driver check on Linux when nvidia-smi is missing or blocked."""
    if os.name == "nt":
        return False, ""
    if not Path("/dev/nvidia0").exists() and not Path("/proc/driver/nvidia/version").is_file():
        return False, ""
    driver = ""
    try:
        txt = Path("/proc/driver/nvidia/version").read_text(encoding="utf-8", errors="ignore")
        for token in txt.split():
            if "." in token and token[0].isdigit():
                driver = token
                break
    except Exception:
        pass
    return True, driver


def _detect_nvidia_smi() -> Tuple[bool, str, int, int, str]:
    env = _clean_subprocess_env()
    creationflags = 0x08000000 if os.name == "nt" else 0  # CREATE_NO_WINDOW
    for smi_exe in _nvidia_smi_candidates():
        try:
            res = subprocess.run(
                [
                    smi_exe,
                    "--query-gpu=name,memory.total,memory.free,driver_version",
                    "--format=csv,noheader,nounits",
                ],
                capture_output=True,
                text=True,
                timeout=5,
                env=env,
                creationflags=creationflags,
            )
            if res.returncode == 0:
                lines = [ln.strip() for ln in res.stdout.splitlines() if ln.strip()]
                if lines:
                    parts = [p.strip() for p in lines[0].split(",")]
                    if len(parts) >= 4:
                        return (
                            True,
                            parts[0],
                            int(float(parts[1])),
                            int(float(parts[2])),
                            parts[3],
                        )
        except Exception:
            pass

    proc_ok, proc_driver = _detect_linux_proc_nvidia()
    if proc_ok:
        return True, "GPU NVIDIA detectada", 0, 0, proc_driver
    return False, "Nenhuma GPU NVIDIA detectada", 0, 0, ""


def _detect_cpu_name() -> str:
    if os.name == "nt":
        try:
            import winreg

            with winreg.OpenKey(
                winreg.HKEY_LOCAL_MACHINE,
                r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            ) as key:
                name, _ = winreg.QueryValueEx(key, "ProcessorNameString")
                if name:
                    return str(name).strip()
        except Exception:
            pass
    else:
        try:
            with open("/proc/cpuinfo", "r", encoding="utf-8", errors="ignore") as f:
                for line in f:
                    if line.startswith("model name"):
                        _, _, val = line.partition(":")
                        if val.strip():
                            return val.strip()
        except Exception:
            pass
    return platform.processor() or "CPU"


def _detect_ram_gb() -> float:
    if os.name == "nt":
        class MEMORYSTATUSEX(ctypes.Structure):
            _fields_ = [
                ("dwLength", ctypes.c_ulong),
                ("dwMemoryLoad", ctypes.c_ulong),
                ("ullTotalPhys", ctypes.c_ulonglong),
                ("ullAvailPhys", ctypes.c_ulonglong),
                ("ullTotalPageFile", ctypes.c_ulonglong),
                ("ullAvailPageFile", ctypes.c_ulonglong),
                ("ullTotalVirtual", ctypes.c_ulonglong),
                ("ullAvailVirtual", ctypes.c_ulonglong),
                ("sullAvailExtendedVirtual", ctypes.c_ulonglong),
            ]

        try:
            stat = MEMORYSTATUSEX()
            stat.dwLength = ctypes.sizeof(MEMORYSTATUSEX)
            if ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(stat)):
                return round(stat.ullTotalPhys / (1024 ** 3), 1)
        except Exception:
            pass
    else:
        try:
            with open("/proc/meminfo", "r", encoding="utf-8", errors="ignore") as f:
                for line in f:
                    if line.startswith("MemTotal:"):
                        parts = line.split()
                        if len(parts) >= 2:
                            kb = float(parts[1])
                            return round(kb / (1024.0 * 1024.0), 1)
        except Exception:
            pass
    return 0.0


def _check_onnx_cuda() -> bool:
    try:
        import onnxruntime as ort

        return "CUDAExecutionProvider" in ort.get_available_providers()
    except Exception:
        return False


def _check_ct2_cuda() -> bool:
    try:
        import ctranslate2

        return ctranslate2.get_cuda_device_count() > 0
    except Exception:
        return False


def _choose_fastest_model(
    gpu_available: bool,
    gpu_name: str,
    vram_total_mb: int,
    onnx_cuda_ready: bool,
    ct2_cuda_ready: bool,
    cpu_threads: int,
    ram_gb: float,
) -> Tuple[str, str, str]:
    if gpu_available and (onnx_cuda_ready or ct2_cuda_ready):
        vram_gb = vram_total_mb / 1024.0
        if onnx_cuda_ready and vram_total_mb >= 4000:
            return (
                "parakeet-tdt-0.6b-v3",
                "cuda",
                f"{gpu_name} ({vram_gb:.1f} GB VRAM) com CUDA ativo — Parakeet TDT 0.6B v3 é o mais rápido em tempo real com pontuação nativa.",
            )
        if ct2_cuda_ready and vram_total_mb >= 4000:
            return (
                "whisper-large-v3-turbo",
                "cuda",
                f"{gpu_name} ({vram_gb:.1f} GB VRAM) com CTranslate2 CUDA — Large v3 Turbo oferece máxima velocidade e fidelidade em PT-BR.",
            )
        if onnx_cuda_ready and vram_total_mb >= 2000:
            return (
                "parakeet-tdt-0.6b-v3",
                "cuda",
                f"{gpu_name} ({vram_gb:.1f} GB VRAM) — Parakeet TDT 0.6B v3 cabe confortavelmente e responde em tempo real.",
            )
        if ct2_cuda_ready and vram_total_mb >= 2000:
            return (
                "whisper-small",
                "cuda",
                f"{gpu_name} ({vram_gb:.1f} GB VRAM) — Whisper Small na GPU entrega baixa latência com baixo consumo de VRAM.",
            )

    # CPU fallback
    onnx_available = False
    try:
        import onnx_asr  # noqa: F401

        onnx_available = True
    except Exception:
        pass

    if cpu_threads >= 8 and ram_gb >= 8.0:
        if onnx_available:
            return (
                "parakeet-tdt-0.6b-v3",
                "cpu",
                f"Modo CPU ({cpu_threads} threads, {ram_gb:.0f} GB RAM) — Parakeet v3 INT8 é leve e rápido para ditado local.",
            )
        return (
            "whisper-small",
            "cpu",
            f"Modo CPU ({cpu_threads} threads, {ram_gb:.0f} GB RAM) — Whisper Small INT8 entrega bom equilíbrio em PT-BR.",
        )

    return (
        "whisper-tiny",
        "cpu",
        f"Modo CPU econômico ({cpu_threads} threads, {ram_gb:.0f} GB RAM) — Whisper Tiny INT8 prioriza resposta instantânea.",
    )


def detect_hardware() -> HardwareProfile:
    gpu_available, gpu_name, vram_total_mb, vram_free_mb, driver_version = _detect_nvidia_smi()
    onnx_cuda_ready = _check_onnx_cuda() if gpu_available else False
    ct2_cuda_ready = _check_ct2_cuda() if gpu_available else False
    cpu_threads = os.cpu_count() or 4
    cpu_cores = max(1, cpu_threads // 2)
    cpu_name = _detect_cpu_name()
    ram_gb = _detect_ram_gb()

    rec_model, rec_device, reason = _choose_fastest_model(
        gpu_available=gpu_available,
        gpu_name=gpu_name,
        vram_total_mb=vram_total_mb,
        onnx_cuda_ready=onnx_cuda_ready,
        ct2_cuda_ready=ct2_cuda_ready,
        cpu_threads=cpu_threads,
        ram_gb=ram_gb,
    )

    return HardwareProfile(
        gpu_available=gpu_available,
        gpu_name=gpu_name,
        vram_total_mb=vram_total_mb,
        vram_free_mb=vram_free_mb,
        driver_version=driver_version,
        onnx_cuda_ready=onnx_cuda_ready,
        ct2_cuda_ready=ct2_cuda_ready,
        cpu_name=cpu_name,
        cpu_cores=cpu_cores,
        cpu_threads=cpu_threads,
        ram_gb=ram_gb,
        recommended_model_id=rec_model,
        recommended_device=rec_device,
        recommendation_reason=reason,
    )
