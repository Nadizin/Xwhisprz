// State
let currentMode = 'file'; // 'file' or 'mic'
let selectedFile = null;
let currentTaskId = null;
let currentResult = null;

// Microphone Recording State
let mediaRecorder = null;
let audioChunks = [];
let audioContext = null;
let analyser = null;
let visualizerAnimationFrame = null;
let recordStartTime = null;
let recordTimerInterval = null;
let isRecording = false;

// Transcription Progress Timer
let transcribeTimerInterval = null;
let transcribeStartTime = null;

// DOM Elements
const tabFileBtn = document.getElementById('tabFileBtn');
const tabMicBtn = document.getElementById('tabMicBtn');
const fileModeSection = document.getElementById('fileModeSection');
const micModeSection = document.getElementById('micModeSection');

const dropZone = document.getElementById('dropZone');
const fileInput = document.getElementById('fileInput');
const filePreviewCard = document.getElementById('filePreviewCard');
const previewFileName = document.getElementById('previewFileName');
const previewFileSize = document.getElementById('previewFileSize');
const audioPreviewPlayer = document.getElementById('audioPreviewPlayer');

const btnRecord = document.getElementById('btnRecord');
const recordLabel = document.getElementById('recordLabel');
const micTimer = document.getElementById('micTimer');
const btnCancelRec = document.getElementById('btnCancelRec');
const micAudioPreview = document.getElementById('micAudioPreview');
const micRecordedPlayer = document.getElementById('micRecordedPlayer');
const visualizerOverlay = document.getElementById('visualizerOverlay');
const micCanvas = document.getElementById('micVisualizer');

const btnTranscribe = document.getElementById('btnTranscribe');
const transcribeBtnText = document.getElementById('transcribeBtnText');
const transcribingState = document.getElementById('transcribingState');
const timerElapsed = document.getElementById('timerElapsed');

const resultsSection = document.getElementById('resultsSection');
const statElapsed = document.getElementById('statElapsed');
const statWords = document.getElementById('statWords');
const statSegments = document.getElementById('statSegments');
const fullTranscriptText = document.getElementById('fullTranscriptText');
const segmentsList = document.getElementById('segmentsList');
const terminalLogs = document.getElementById('terminalLogs');

// Initialize
window.addEventListener('DOMContentLoaded', () => {
  fetchServerStatus();
  initDragAndDrop();
  initCanvasVisualizer();
});

// Fetch hardware status from backend
async function fetchServerStatus() {
  try {
    const res = await fetch('/api/status');
    const data = await res.json();
    if (data.gpu && data.gpu.available) {
      document.getElementById('gpuName').innerText = data.gpu.name;
      const memGb = (data.gpu.total_memory_mb / 1024).toFixed(0);
      document.getElementById('gpuDetails').innerText = `${memGb} GB VRAM • ${data.gpu.temperature_c}°C • CUDA Ativo`;
    } else {
      document.getElementById('gpuName').innerText = "GPU NVIDIA Não Detectada";
      document.getElementById('gpuDetails').innerText = "Modo CPU disponível";
      document.getElementById('deviceSelect').value = 'cpu';
    }

    if (data.local_models && data.local_models.length > 0) {
      const tag = document.getElementById('modelLocalTag');
      tag.innerText = `${data.local_models.join(', ')} (Local)`;
    }
  } catch (err) {
    console.warn("Não foi possível obter status do servidor:", err);
  }
}

// Switch between File and Microphone modes
function switchMode(mode) {
  currentMode = mode;
  if (mode === 'file') {
    tabFileBtn.classList.add('active');
    tabMicBtn.classList.remove('active');
    fileModeSection.classList.add('active');
    micModeSection.classList.remove('active');
    if (isRecording) cancelRecording();
  } else {
    tabMicBtn.classList.add('active');
    tabFileBtn.classList.remove('active');
    micModeSection.classList.add('active');
    fileModeSection.classList.remove('active');
  }
  updateTranscribeButtonState();
}

// Drag & Drop Handlers
function initDragAndDrop() {
  ['dragenter', 'dragover', 'dragleave', 'drop'].forEach(eventName => {
    dropZone.addEventListener(eventName, preventDefaults, false);
    document.body.addEventListener(eventName, preventDefaults, false);
  });

  function preventDefaults(e) {
    e.preventDefault();
    e.stopPropagation();
  }

  ['dragenter', 'dragover'].forEach(eventName => {
    dropZone.addEventListener(eventName, () => dropZone.classList.add('dragover'), false);
  });

  ['dragleave', 'drop'].forEach(eventName => {
    dropZone.addEventListener(eventName, () => dropZone.classList.remove('dragover'), false);
  });

  dropZone.addEventListener('drop', (e) => {
    const dt = e.dataTransfer;
    const files = dt.files;
    if (files.length > 0) {
      handleSelectedFile(files[0]);
    }
  });

  fileInput.addEventListener('change', (e) => {
    if (e.target.files.length > 0) {
      handleSelectedFile(e.target.files[0]);
    }
  });
}

function handleSelectedFile(file) {
  selectedFile = file;
  previewFileName.innerText = file.name;
  previewFileSize.innerText = formatFileSize(file.size);

  const fileUrl = URL.createObjectURL(file);
  audioPreviewPlayer.src = fileUrl;

  dropZone.style.display = 'none';
  filePreviewCard.style.display = 'flex';
  updateTranscribeButtonState();
}

function clearSelectedFile() {
  selectedFile = null;
  fileInput.value = '';
  audioPreviewPlayer.src = '';
  filePreviewCard.style.display = 'none';
  dropZone.style.display = 'block';
  updateTranscribeButtonState();
}

function formatFileSize(bytes) {
  if (bytes === 0) return '0 B';
  const k = 1024;
  const sizes = ['B', 'KB', 'MB', 'GB'];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return parseFloat((bytes / Math.pow(k, i)).toFixed(2)) + ' ' + sizes[i];
}

// Microphone Recording & Real-time Visualizer
function initCanvasVisualizer() {
  const ctx = micCanvas.getContext('2d');
  ctx.fillStyle = '#090d16';
  ctx.fillRect(0, 0, micCanvas.width, micCanvas.height);
}

async function toggleRecording() {
  if (!isRecording) {
    await startMicrophoneRecording();
  } else {
    stopMicrophoneRecording();
  }
}

async function startMicrophoneRecording() {
  try {
    const stream = await navigator.mediaDevices.getUserMedia({ audio: true, video: false });
    
    // Set up Web Audio API analyser
    audioContext = new (window.AudioContext || window.webkitAudioContext)();
    const source = audioContext.createMediaStreamSource(stream);
    analyser = audioContext.createAnalyser();
    analyser.fftSize = 128;
    source.connect(analyser);

    // Set up MediaRecorder
    audioChunks = [];
    let options = { mimeType: 'audio/webm;codecs=opus' };
    if (!MediaRecorder.isTypeSupported(options.mimeType)) {
      options = { mimeType: 'audio/ogg;codecs=opus' };
      if (!MediaRecorder.isTypeSupported(options.mimeType)) {
        options = {};
      }
    }

    mediaRecorder = new MediaRecorder(stream, options);
    mediaRecorder.ondataavailable = (e) => {
      if (e.data && e.data.size > 0) {
        audioChunks.push(e.data);
      }
    };

    mediaRecorder.onstop = () => {
      const audioBlob = new Blob(audioChunks, { type: mediaRecorder.mimeType || 'audio/webm' });
      const recFile = new File([audioBlob], `gravacao_${Date.now()}.webm`, { type: audioBlob.type });
      selectedFile = recFile;

      const audioUrl = URL.createObjectURL(audioBlob);
      micRecordedPlayer.src = audioUrl;
      micAudioPreview.style.display = 'block';

      // Clean stream tracks
      stream.getTracks().forEach(track => track.stop());
      if (audioContext && audioContext.state !== 'closed') {
        audioContext.close();
      }

      updateTranscribeButtonState();
    };

    mediaRecorder.start(250);
    isRecording = true;

    btnRecord.classList.add('recording');
    recordLabel.innerText = "Parar Gravação";
    btnCancelRec.style.display = 'inline-block';
    visualizerOverlay.style.opacity = '0';
    micAudioPreview.style.display = 'none';

    // Start timer
    recordStartTime = Date.now();
    micTimer.innerText = "00:00";
    recordTimerInterval = setInterval(() => {
      const elapsed = Math.floor((Date.now() - recordStartTime) / 1000);
      const mins = String(Math.floor(elapsed / 60)).padStart(2, '0');
      const secs = String(elapsed % 60).padStart(2, '0');
      micTimer.innerText = `${mins}:${secs}`;
    }, 500);

    drawVisualizer();

  } catch (err) {
    alert("Erro ao acessar microfone: " + (err.message || err));
  }
}

function stopMicrophoneRecording() {
  if (mediaRecorder && isRecording) {
    mediaRecorder.stop();
    isRecording = false;
    clearInterval(recordTimerInterval);
    cancelAnimationFrame(visualizerAnimationFrame);
    btnRecord.classList.remove('recording');
    recordLabel.innerText = "Gravar Novamente";
    btnCancelRec.style.display = 'none';
    visualizerOverlay.style.opacity = '1';
    visualizerOverlay.innerHTML = "<span>Gravação finalizada! Pronto para transcrever.</span>";
  }
}

function cancelRecording() {
  if (mediaRecorder && isRecording) {
    mediaRecorder.onstop = null;
    mediaRecorder.stop();
    mediaRecorder.stream.getTracks().forEach(track => track.stop());
  }
  isRecording = false;
  clearInterval(recordTimerInterval);
  cancelAnimationFrame(visualizerAnimationFrame);
  btnRecord.classList.remove('recording');
  recordLabel.innerText = "Falar no Microfone";
  btnCancelRec.style.display = 'none';
  micTimer.innerText = "00:00";
  visualizerOverlay.style.opacity = '1';
  visualizerOverlay.innerHTML = "<span>Gravação cancelada.</span>";
  micAudioPreview.style.display = 'none';
  selectedFile = null;
  updateTranscribeButtonState();
}

function drawVisualizer() {
  if (!isRecording || !analyser) return;

  const canvas = micCanvas;
  const ctx = canvas.getContext('2d');
  const bufferLength = analyser.frequencyBinCount;
  const dataArray = new Uint8Array(bufferLength);
  analyser.getByteFrequencyData(dataArray);

  ctx.fillStyle = '#090d16';
  ctx.fillRect(0, 0, canvas.width, canvas.height);

  const barWidth = (canvas.width / bufferLength) * 2.2;
  let barHeight;
  let x = 0;

  for (let i = 0; i < bufferLength; i++) {
    barHeight = (dataArray[i] / 255) * canvas.height * 0.9;

    const grad = ctx.createLinearGradient(0, canvas.height, 0, 0);
    grad.addColorStop(0, '#059669');
    grad.addColorStop(0.6, '#10b981');
    grad.addColorStop(1, '#34d399');

    ctx.fillStyle = grad;
    ctx.shadowBlur = 8;
    ctx.shadowColor = '#10b981';
    ctx.fillRect(x, canvas.height - barHeight, barWidth - 2, barHeight);

    x += barWidth;
  }

  visualizerAnimationFrame = requestAnimationFrame(drawVisualizer);
}

// Button state check
function updateTranscribeButtonState() {
  if (selectedFile) {
    btnTranscribe.disabled = false;
    btnTranscribe.title = "";
  } else {
    btnTranscribe.disabled = true;
    btnTranscribe.title = "Selecione um arquivo ou grave no microfone primeiro";
  }
}

// Start Transcription
async function startTranscription() {
  if (!selectedFile) return;

  // UI state: loading
  btnTranscribe.disabled = true;
  transcribingState.style.display = 'flex';
  resultsSection.style.display = 'none';

  transcribeStartTime = Date.now();
  timerElapsed.innerText = '0s';
  transcribeTimerInterval = setInterval(() => {
    const s = Math.floor((Date.now() - transcribeStartTime) / 1000);
    timerElapsed.innerText = `${s}s`;
  }, 1000);

  // Prepare FormData
  const formData = new FormData();
  formData.append('file', selectedFile);
  formData.append('model', document.getElementById('modelSelect').value);
  formData.append('language', document.getElementById('langSelect').value);
  formData.append('task', document.getElementById('taskSelect').value);
  formData.append('device', document.getElementById('deviceSelect').value);
  formData.append('compute_type', 'float16');
  formData.append('word_timestamps', document.getElementById('wordTimestamps').checked ? 'true' : 'false');
  formData.append('vad_filter', document.getElementById('vadFilter').checked ? 'true' : 'false');

  try {
    const response = await fetch('/api/transcribe', {
      method: 'POST',
      body: formData
    });

    const result = await response.json();
    clearInterval(transcribeTimerInterval);
    transcribingState.style.display = 'none';
    btnTranscribe.disabled = false;

    if (!response.ok || !result.success) {
      alert("Erro na transcrição:\n" + (result.error || "Falha desconhecida") + "\n\nLogs:\n" + (result.logs || ""));
      return;
    }

    // Success! Render results
    currentTaskId = result.task_id;
    currentResult = result;
    displayResults(result);

  } catch (err) {
    clearInterval(transcribeTimerInterval);
    transcribingState.style.display = 'none';
    btnTranscribe.disabled = false;
    alert("Erro na conexão com o servidor: " + err.message);
  }
}

// Display results in UI
function displayResults(result) {
  statElapsed.innerText = `⏱️ ${result.elapsed}s`;
  
  const text = result.text || '';
  const wordCount = text.trim() ? text.trim().split(/\s+/).length : 0;
  statWords.innerText = `📝 ${wordCount} palavras`;

  const segments = result.segments || [];
  statSegments.innerText = `🎯 ${segments.length} trechos`;

  fullTranscriptText.innerText = text;
  terminalLogs.innerText = result.logs || 'Sem logs.';

  // Build segments cards
  segmentsList.innerHTML = '';
  if (segments.length === 0) {
    segmentsList.innerHTML = '<p style="color: var(--text-dim); padding: 1rem;">Nenhum segmento detalhado retornado.</p>';
  } else {
    segments.forEach(seg => {
      const item = document.createElement('div');
      item.className = 'segment-item';
      
      const startTime = formatTimestamp(seg.start);
      const endTime = formatTimestamp(seg.end);

      item.innerHTML = `
        <span class="segment-timestamp" title="Clique para ouvir">[${startTime} ➔ ${endTime}]</span>
        <span class="segment-text">${escapeHtml(seg.text)}</span>
      `;

      item.addEventListener('click', () => {
        seekAudioTo(seg.start);
      });

      segmentsList.appendChild(item);
    });
  }

  resultsSection.style.display = 'block';
  resultsSection.scrollIntoView({ behavior: 'smooth', block: 'start' });
}

function seekAudioTo(seconds) {
  let activePlayer = currentMode === 'file' ? audioPreviewPlayer : micRecordedPlayer;
  if (activePlayer && !isNaN(activePlayer.duration)) {
    activePlayer.currentTime = seconds;
    activePlayer.play();
  }
}

function formatTimestamp(seconds) {
  if (seconds == null || isNaN(seconds)) return '00:00';
  const mins = Math.floor(seconds / 60);
  const secs = (seconds % 60).toFixed(1);
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(4, '0')}`;
}

function escapeHtml(text) {
  const div = document.createElement('div');
  div.innerText = text;
  return div.innerHTML;
}

// Tab Switching inside Results
function switchResultTab(tab) {
  ['text', 'segments', 'logs'].forEach(t => {
    document.getElementById(`tabRes${capitalize(t)}`).classList.toggle('active', t === tab);
    document.getElementById(`panelRes${capitalize(t)}`).classList.toggle('active', t === tab);
  });
}

function capitalize(s) {
  return s.charAt(0).toUpperCase() + s.slice(1);
}

// Copy full text action
async function copyFullText() {
  const text = fullTranscriptText.innerText;
  try {
    await navigator.clipboard.writeText(text);
    const label = document.getElementById('copyBtnLabel');
    const old = label.innerText;
    label.innerText = 'Copiado!';
    setTimeout(() => { label.innerText = old; }, 2000);
  } catch (err) {
    alert("Falha ao copiar: " + err.message);
  }
}

// Download file format
function downloadFormat(fmt) {
  if (!currentTaskId) return;
  window.open(`/api/download/${currentTaskId}/${fmt}`, '_blank');
}

// Open output folder in Windows Explorer
async function openOutputFolder() {
  try {
    const formData = new FormData();
    if (currentTaskId) formData.append('task_id', currentTaskId);
    await fetch('/api/open-folder', {
      method: 'POST',
      body: formData
    });
  } catch (err) {
    console.error(err);
  }
}
