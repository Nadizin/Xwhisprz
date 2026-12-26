"""Bootstrap pip-installed NVIDIA CUDA 12/13 and cuDNN DLLs on Windows.

Must be called BEFORE importing onnxruntime, onnx_asr, ctranslate2, or faster_whisper.
"""

from __future__ import annotations

import os
import sys
from pathlib import Path
from typing import List

_BOOTSTRAPPED = False
_DLL_HANDLES: List[object] = []


def _find_nvidia_bin_dirs() -> List[Path]:
    found: List[Path] = []
    seen = set()
    candidate_roots: List[Path] = []

    for entry in sys.path:
        if not entry:
            continue
        p = Path(entry)
        if p.name in ("site-packages", "dist-packages") or (p / "nvidia").is_dir():
            candidate_roots.append(p)

    prefix_sp = Path(sys.prefix) / "Lib" / "site-packages"
    if prefix_sp.is_dir():
        candidate_roots.append(prefix_sp)

    for root in candidate_roots:
        nvidia_dir = root / "nvidia"
        if not nvidia_dir.is_dir():
            continue
        # Match both nvidia/*/bin, nvidia/*/lib, and nvidia/cu13/bin/x86_64
        for d in nvidia_dir.rglob("*"):
            if not d.is_dir():
                continue
            if d.name in ("bin", "lib", "x86_64") and any(d.glob("*.dll")):
                resolved = str(d.resolve())
                if resolved not in seen:
                    seen.add(resolved)
                    found.append(d.resolve())
    return found


def bootstrap_cuda_dlls(preload_onnxruntime: bool = True) -> List[str]:
    """Register NVIDIA CUDA/cuDNN DLL directories and optionally preload ONNX Runtime DLLs."""
    global _BOOTSTRAPPED
    dirs = _find_nvidia_bin_dirs()
    added_paths: List[str] = []

    if os.name == "nt":
        current_path = os.environ.get("PATH", "")
        path_parts = [p for p in current_path.split(os.pathsep) if p]
        path_lower = {p.lower() for p in path_parts}
        new_prefix: List[str] = []

        for d in dirs:
            d_str = str(d)
            added_paths.append(d_str)
            try:
                handle = os.add_dll_directory(d_str)
                _DLL_HANDLES.append(handle)
            except Exception:
                pass
            if d_str.lower() not in path_lower:
                new_prefix.append(d_str)
                path_lower.add(d_str.lower())

        if new_prefix:
            os.environ["PATH"] = os.pathsep.join(new_prefix + path_parts)

    if preload_onnxruntime and not _BOOTSTRAPPED:
        try:
            import onnxruntime as ort  # type: ignore

            if hasattr(ort, "preload_dlls"):
                ort.preload_dlls()
        except Exception:
            pass

    _BOOTSTRAPPED = True
    return added_paths
