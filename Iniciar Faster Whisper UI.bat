@echo off
title Faster-Whisper XXL Studio (NVIDIA CUDA)
color 0A
cd /d "%~dp0\webui"

echo ========================================================
echo         FASTER-WHISPER XXL STUDIO (NVIDIA CUDA)
echo ========================================================
echo.
echo Iniciando servidor local na porta 7860...
echo Abrindo navegador automaticamente...
echo.

start "" "http://localhost:7860"

python server.py
pause
