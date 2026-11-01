import os
import sys
import json
import time
import uuid
import shutil
import subprocess
from pathlib import Path
from typing import Optional

from fastapi import FastAPI, UploadFile, File, Form, HTTPException
from fastapi.staticfiles import StaticFiles
from fastapi.responses import FileResponse, JSONResponse
from fastapi.middleware.cors import CORSMiddleware

BASE_DIR = Path("C:/Tools/Faster-Whisper-XXL").resolve()
XXL_EXE = BASE_DIR / "faster-whisper-xxl.exe"
FFMPEG_EXE = BASE_DIR / "ffmpeg.exe"
MODELS_DIR = BASE_DIR / "_models"
WEBUI_DIR = BASE_DIR / "webui"
UPLOADS_DIR = WEBUI_DIR / "uploads"
OUTPUTS_DIR = WEBUI_DIR / "outputs"
STATIC_DIR = WEBUI_DIR / "static"

UPLOADS_DIR.mkdir(parents=True, exist_ok=True)
OUTPUTS_DIR.mkdir(parents=True, exist_ok=True)
STATIC_DIR.mkdir(parents=True, exist_ok=True)

app = FastAPI(title="Faster-Whisper XXL Studio")

app.add_middleware(
    CORSMiddleware,
    allow_origins=["*"],
    allow_credentials=True,
    allow_methods=["*"],
    allow_headers=["*"],
)

def get_gpu_info():
    """Detects NVIDIA GPU details using nvidia-smi."""
    try:
        cmd = [
            "nvidia-smi",
            "--query-gpu=name,memory.total,memory.free,temperature.gpu",
            "--format=csv,noheader,nounits"
        ]
        res = subprocess.run(cmd, capture_output=True, text=True, check=True)
        lines = [line.strip() for line in res.stdout.strip().split("\n") if line.strip()]
        if lines:
            parts = [p.strip() for p in lines[0].split(",")]
            if len(parts) >= 4:
                return {
                    "available": True,
                    "name": parts[0],
                    "total_memory_mb": int(parts[1]),
                    "free_memory_mb": int(parts[2]),
                    "temperature_c": int(parts[3])
                }
    except Exception:
        pass
    return {"available": False, "name": "Nenhum detectado", "total_memory_mb": 0, "free_memory_mb": 0, "temperature_c": 0}

def get_local_models():
    """Finds which models are stored in _models directory."""
    models = []
    if MODELS_DIR.exists():
        for item in MODELS_DIR.iterdir():
            if item.is_dir():
                clean_name = item.name.replace("faster-whisper-", "")
                models.append(clean_name)
    return models

@app.get("/api/status")
async def api_status():
    gpu = get_gpu_info()
    models = get_local_models()
    return {
        "status": "ready",
        "gpu": gpu,
        "local_models": models,
        "executable_exists": XXL_EXE.exists(),
        "ffmpeg_exists": FFMPEG_EXE.exists()
    }

@app.post("/api/transcribe")
async def api_transcribe(
    file: UploadFile = File(...),
    model: str = Form("large-v3"),
    language: str = Form("pt"),
    task: str = Form("transcribe"),
    device: str = Form("cuda"),
    compute_type: str = Form("float16"),
    word_timestamps: str = Form("true"),
    vad_filter: str = Form("true"),
):
    if not XXL_EXE.exists():
        raise HTTPException(status_code=500, detail=f"Executável não encontrado em {XXL_EXE}")

    task_id = f"{int(time.time())}_{uuid.uuid4().hex[:6]}"
    task_upload_dir = UPLOADS_DIR / task_id
    task_output_dir = OUTPUTS_DIR / task_id
    task_upload_dir.mkdir(parents=True, exist_ok=True)
    task_output_dir.mkdir(parents=True, exist_ok=True)

    # Save original uploaded file
    orig_filename = file.filename or "audio.wav"
    input_path = task_upload_dir / orig_filename
    with open(input_path, "wb") as buffer:
        shutil.copyfileobj(file.file, buffer)

    # If the file is a webm/ogg or mic recording, standardize to wav 16kHz mono via ffmpeg
    processed_audio_path = input_path
    ext = input_path.suffix.lower()
    needs_conversion = ext in [".webm", ".ogg", ".opus"] or "blob" in orig_filename.lower()
    
    if needs_conversion and FFMPEG_EXE.exists():
        wav_path = task_upload_dir / "converted_16k.wav"
        conv_cmd = [
            str(FFMPEG_EXE),
            "-y",
            "-i", str(input_path),
            "-ar", "16000",
            "-ac", "1",
            "-c:a", "pcm_s16le",
            str(wav_path)
        ]
        conv_res = subprocess.run(conv_cmd, capture_output=True, text=True)
        if conv_res.returncode == 0 and wav_path.exists():
            processed_audio_path = wav_path

    # Build Faster-Whisper-XXL command
    cmd = [
        str(XXL_EXE),
        str(processed_audio_path),
        "--model", model,
        "--model_dir", str(MODELS_DIR),
        "--device", device,
        "--compute_type", compute_type if device == "cuda" else "default",
        "--task", task,
        "--output_format", "json", "srt", "txt", "vtt",
        "--output_dir", str(task_output_dir)
    ]

    if language and language.lower() not in ["auto", "automático", "automatic"]:
        cmd.extend(["--language", language])

    if word_timestamps.lower() == "true":
        cmd.extend(["--word_timestamps", "True"])

    if vad_filter.lower() == "true":
        cmd.extend(["--vad_filter", "True"])

    start_time = time.time()
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    except Exception as e:
        raise HTTPException(status_code=500, detail=f"Erro ao executar Faster-Whisper: {str(e)}")
    
    elapsed_seconds = round(time.time() - start_time, 2)
    logs = proc.stdout + ("\n" + proc.stderr if proc.stderr else "")

    if proc.returncode != 0:
        return JSONResponse(
            status_code=500,
            content={
                "error": "Falha na transcrição",
                "logs": logs,
                "elapsed": elapsed_seconds
            }
        )

    # Find the output files
    base_stem = processed_audio_path.stem
    json_candidates = list(task_output_dir.glob("*.json"))
    txt_candidates = list(task_output_dir.glob("*.txt"))
    srt_candidates = list(task_output_dir.glob("*.srt"))
    vtt_candidates = list(task_output_dir.glob("*.vtt"))

    transcript_text = ""
    segments = []
    
    if json_candidates:
        try:
            with open(json_candidates[0], "r", encoding="utf-8") as jf:
                data = json.load(jf)
                transcript_text = data.get("text", "")
                segments = data.get("segments", [])
        except Exception:
            pass

    if not transcript_text and txt_candidates:
        try:
            with open(txt_candidates[0], "r", encoding="utf-8") as tf:
                transcript_text = tf.read().strip()
        except Exception:
            pass

    return {
        "success": True,
        "task_id": task_id,
        "elapsed": elapsed_seconds,
        "text": transcript_text.strip(),
        "segments": segments,
        "logs": logs.strip(),
        "files": {
            "has_txt": len(txt_candidates) > 0,
            "has_srt": len(srt_candidates) > 0,
            "has_vtt": len(vtt_candidates) > 0,
            "has_json": len(json_candidates) > 0,
        },
        "output_dir": str(task_output_dir)
    }

@app.get("/api/download/{task_id}/{file_type}")
async def api_download(task_id: str, file_type: str):
    task_output_dir = OUTPUTS_DIR / task_id
    if not task_output_dir.exists():
        raise HTTPException(status_code=404, detail="Tarefa não encontrada")
    
    matched = list(task_output_dir.glob(f"*.{file_type}"))
    if not matched:
        raise HTTPException(status_code=404, detail=f"Arquivo .{file_type} não encontrado")
    
    return FileResponse(
        path=matched[0],
        filename=matched[0].name,
        media_type="application/octet-stream"
    )

@app.post("/api/open-folder")
async def api_open_folder(task_id: Optional[str] = Form(None)):
    target_dir = OUTPUTS_DIR / task_id if task_id else OUTPUTS_DIR
    if target_dir.exists():
        os.startfile(str(target_dir))
        return {"opened": True, "path": str(target_dir)}
    return {"opened": False, "error": "Pasta não existe"}

# Serve static frontend files
app.mount("/", StaticFiles(directory=str(STATIC_DIR), html=True), name="static")

if __name__ == "__main__":
    import uvicorn
    print("\n" + "="*60)
    print("  Faster-Whisper XXL Studio Iniciado!")
    print("  Acesse no seu navegador: http://localhost:7860")
    print("="*60 + "\n")
    uvicorn.run(app, host="127.0.0.1", port=7860, log_level="info")
