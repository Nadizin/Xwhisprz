"""Bootstrap pip-installed NVIDIA CUDA 12/13 and cuDNN libraries on Windows and Linux.

Must be called BEFORE importing onnxruntime, onnx_asr, ctranslate2, or faster_whisper.
"""

from __future__ import annotations

import ctypes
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

    prefix_win = Path(sys.prefix) / "Lib" / "site-packages"
    if prefix_win.is_dir():
        candidate_roots.append(prefix_win)

    prefix_posix = (
        Path(sys.prefix)
        / "lib"
        / f"python{sys.version_info.major}.{sys.version_info.minor}"
        / "site-packages"
    )
    if prefix_posix.is_dir():
        candidate_roots.append(prefix_posix)

    target_dir_names = ("bin", "lib", "x86_64") if os.name == "nt" else ("lib", "lib64")
    globs = ("*.dll",) if os.name == "nt" else ("*.so*",)

    for root in candidate_roots:
        nvidia_dir = root / "nvidia"
        if not nvidia_dir.is_dir():
            continue
        for d in nvidia_dir.rglob("*"):
            if not d.is_dir() or d.name not in target_dir_names:
                continue
            has_lib = any(any(d.glob(pat)) for pat in globs)
            if has_lib:
                resolved = str(d.resolve())
                if resolved not in seen:
                    seen.add(resolved)
                    found.append(d.resolve())
    return found


def _preload_linux_cuda_libs(dirs: List[Path]) -> None:
    """Preload pip-installed CUDA/cuDNN .so files globally so dlopen resolves them."""
    priority_prefixes = (
        "libcudart.so",
        "libnvJitLink.so",
        "libcublasLt.so",
        "libcublas.so",
        "libcufft.so",
        "libnvrtc.so",
        "libcudnn.so",
    )
    loaded = set()
    for prefix in priority_prefixes:
        for d in dirs:
            for lib_path in sorted(d.glob(f"{prefix}*")):
                if not lib_path.is_file():
                    continue
                key = str(lib_path)
                if key in loaded:
                    continue
                try:
                    handle = ctypes.CDLL(key, mode=ctypes.RTLD_GLOBAL)
                    _DLL_HANDLES.append(handle)
                    loaded.add(key)
                except OSError:
                    pass


def bootstrap_cuda_dlls(preload_onnxruntime: bool = True) -> List[str]:
    """Register NVIDIA CUDA/cuDNN library directories and optionally preload ONNX Runtime."""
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
    else:
        current_ld = os.environ.get("LD_LIBRARY_PATH", "")
        ld_parts = [p for p in current_ld.split(os.pathsep) if p]
        ld_set = set(ld_parts)
        new_prefix = []
        for d in dirs:
            d_str = str(d)
            added_paths.append(d_str)
            if d_str not in ld_set:
                new_prefix.append(d_str)
                ld_set.add(d_str)
        if new_prefix:
            os.environ["LD_LIBRARY_PATH"] = os.pathsep.join(new_prefix + ld_parts)
        if not _BOOTSTRAPPED:
            _preload_linux_cuda_libs(dirs)

    if preload_onnxruntime and not _BOOTSTRAPPED:
        try:
            import onnxruntime as ort  # type: ignore

            if hasattr(ort, "preload_dlls"):
                ort.preload_dlls()
        except Exception:
            pass

    _BOOTSTRAPPED = True
    return added_paths
