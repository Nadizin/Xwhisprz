use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

#[cfg(not(windows))]
use crate::unix::JobGuard;
#[cfg(windows)]
use crate::win32::JobGuard;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const EMBEDDED_WORKER_FILES: &[(&str, &str)] = &[
    ("engine_worker.py", include_str!("../../engine_worker.py")),
    ("pyproject.toml", include_str!("../../pyproject.toml")),
    ("app/__init__.py", include_str!("../../app/__init__.py")),
    (
        "app/cuda_bootstrap.py",
        include_str!("../../app/cuda_bootstrap.py"),
    ),
    ("app/hardware.py", include_str!("../../app/hardware.py")),
    (
        "app/models_catalog.py",
        include_str!("../../app/models_catalog.py"),
    ),
    (
        "app/engines/__init__.py",
        include_str!("../../app/engines/__init__.py"),
    ),
    (
        "app/engines/base.py",
        include_str!("../../app/engines/base.py"),
    ),
    (
        "app/engines/manager.py",
        include_str!("../../app/engines/manager.py"),
    ),
    (
        "app/engines/parakeet_engine.py",
        include_str!("../../app/engines/parakeet_engine.py"),
    ),
    (
        "app/engines/whisper_engine.py",
        include_str!("../../app/engines/whisper_engine.py"),
    ),
];

const CORE_PIP_PACKAGES: &[&str] = &[
    "onnx-asr[hub]>=0.6.0",
    "faster-whisper>=1.1.0",
    "huggingface-hub>=0.25.0",
    "numpy>=1.26.0",
    "Pillow>=10.4.0",
];

const CPU_PIP_PACKAGES: &[&str] = &["onnxruntime>=1.20.0"];

const CUDA_PIP_PACKAGES: &[&str] = &[
    "onnxruntime-gpu>=1.20.0",
    "nvidia-cublas-cu12",
    "nvidia-cudnn-cu12",
    "nvidia-cuda-runtime-cu12",
    "nvidia-cufft-cu12",
    "nvidia-cuda-nvrtc-cu12",
    "nvidia-cublas",
    "nvidia-cuda-runtime",
    "nvidia-cufft",
    "nvidia-cudnn-cu13",
    "nvidia-cuda-nvrtc",
    "nvidia-nvjitlink",
];

fn venv_python_path(root: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        root.join(".venv").join("Scripts").join("python.exe")
    }
    #[cfg(not(windows))]
    {
        root.join(".venv").join("bin").join("python")
    }
}

fn find_workspace_worker() -> Option<(PathBuf, PathBuf)> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let mut candidates = Vec::new();
    if let Some(d) = exe_dir {
        if let Some(parent) = d.parent() {
            candidates.push(parent.to_path_buf());
        }
        candidates.insert(0, d);
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd);
    }
    for root in candidates {
        let py = venv_python_path(&root);
        let worker = root.join("engine_worker.py");
        if py.is_file() && worker.is_file() {
            return Some((py, worker));
        }
    }
    None
}

fn configure_hidden(cmd: &mut Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

#[cfg(not(windows))]
fn sanitized_ld_library_path() -> Option<String> {
    let current = std::env::var("LD_LIBRARY_PATH").ok()?;
    let appdir = std::env::var("APPDIR").unwrap_or_default();
    let kept: Vec<&str> = current
        .split(':')
        .filter(|p| {
            !p.is_empty()
                && (appdir.is_empty() || !p.starts_with(&appdir))
                && !p.contains("/.mount_")
                && !p.contains("/squashfs-root")
        })
        .collect();
    if kept.is_empty() {
        None
    } else {
        Some(kept.join(":"))
    }
}

/// Strip AppImage environment overrides on Linux so system tools and CUDA work cleanly.
fn configure_child_env(cmd: &mut Command) {
    configure_hidden(cmd);
    #[cfg(not(windows))]
    {
        match sanitized_ld_library_path() {
            Some(clean) => {
                cmd.env("LD_LIBRARY_PATH", clean);
            }
            None => {
                cmd.env_remove("LD_LIBRARY_PATH");
            }
        }
        for key in ["PYTHONHOME", "PYTHONPATH", "APPDIR", "APPIMAGE", "OWD"] {
            cmd.env_remove(key);
        }
    }
}

#[cfg(not(windows))]
fn collect_linux_nvidia_lib_dirs(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let lib_root = root.join(".venv").join("lib");
    let Ok(entries) = fs::read_dir(lib_root) else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("python") {
            continue;
        }
        let nvidia = entry.path().join("site-packages").join("nvidia");
        if !nvidia.is_dir() {
            continue;
        }
        let mut stack = vec![nvidia];
        while let Some(dir) = stack.pop() {
            let Ok(children) = fs::read_dir(&dir) else {
                continue;
            };
            let mut has_so = false;
            for ch in children.flatten() {
                let p = ch.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|s| s.contains(".so"))
                    .unwrap_or(false)
                {
                    has_so = true;
                }
            }
            let dir_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if has_so && (dir_name == "lib" || dir_name == "lib64") {
                out.push(dir);
            }
        }
    }
    out
}

fn command_exists(program: &str) -> bool {
    let mut cmd = Command::new(program);
    cmd.arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    configure_child_env(&mut cmd);
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

fn has_nvidia_gpu() -> bool {
    let candidates: &[&str] = if cfg!(windows) {
        &["nvidia-smi"]
    } else {
        &[
            "nvidia-smi",
            "/usr/bin/nvidia-smi",
            "/usr/local/bin/nvidia-smi",
            "/run/current-system/sw/bin/nvidia-smi",
            "/usr/lib/nvidia/nvidia-smi",
        ]
    };

    for smi in candidates {
        let mut cmd = Command::new(smi);
        cmd.args(["--query-gpu=name", "--format=csv,noheader"])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        configure_child_env(&mut cmd);
        if cmd.status().map(|s| s.success()).unwrap_or(false) {
            return true;
        }
    }

    #[cfg(not(windows))]
    {
        if Path::new("/dev/nvidia0").exists() || Path::new("/proc/driver/nvidia/version").is_file() {
            return true;
        }
    }
    false
}

fn locate_or_install_uv(worker_dir: &Path) -> Option<PathBuf> {
    if command_exists("uv") {
        return Some(PathBuf::from("uv"));
    }

    // Check common standalone uv installation paths before downloading
    let mut known_paths: Vec<PathBuf> = Vec::new();
    #[cfg(windows)]
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let base = PathBuf::from(profile);
        known_paths.push(base.join(".local").join("bin").join("uv.exe"));
        known_paths.push(base.join(".cargo").join("bin").join("uv.exe"));
    }
    #[cfg(not(windows))]
    if let Some(home) = std::env::var_os("HOME") {
        let base = PathBuf::from(home);
        known_paths.push(base.join(".local").join("bin").join("uv"));
        known_paths.push(base.join(".cargo").join("bin").join("uv"));
    }
    let bin_dir = worker_dir.join("bin");
    #[cfg(windows)]
    let local_uv = bin_dir.join("uv.exe");
    #[cfg(not(windows))]
    let local_uv = bin_dir.join("uv");
    known_paths.push(local_uv.clone());

    for candidate in known_paths {
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    let _ = fs::create_dir_all(&bin_dir);
    #[cfg(windows)]
    {
        let mut cmd = Command::new("powershell");
        cmd.args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "irm https://astral.sh/uv/install.ps1 | iex",
        ])
        .env("UV_UNMANAGED_INSTALL", &bin_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
        configure_child_env(&mut cmd);
        let _ = cmd.status();
    }
    #[cfg(not(windows))]
    {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "curl -LsSf https://astral.sh/uv/install.sh | sh"])
            .env("UV_UNMANAGED_INSTALL", &bin_dir)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        configure_child_env(&mut cmd);
        let _ = cmd.status();
    }

    if local_uv.is_file() {
        Some(local_uv)
    } else {
        None
    }
}

fn materialize_worker_files(worker_dir: &Path) -> Result<(), String> {
    let version = env!("CARGO_PKG_VERSION");
    let stamp = worker_dir.join(".worker_version");
    let up_to_date = fs::read_to_string(&stamp)
        .map(|s| s.trim() == version)
        .unwrap_or(false);
    if up_to_date && worker_dir.join("engine_worker.py").is_file() {
        return Ok(());
    }

    // Remove stale lockfile so uv resolves cleanly against the updated pyproject.toml
    let stale_lock = worker_dir.join("uv.lock");
    if stale_lock.is_file() {
        let _ = fs::remove_file(stale_lock);
    }

    for (rel, content) in EMBEDDED_WORKER_FILES {
        let target = worker_dir.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Falha ao criar pasta {rel}: {e}"))?;
        }
        fs::write(&target, content).map_err(|e| format!("Falha ao extrair {rel}: {e}"))?;
    }
    let _ = fs::write(&stamp, version);
    Ok(())
}

fn emit_downloading(on_event: &Arc<dyn Fn(Value) + Send + Sync>, message: impl Into<String>) {
    on_event(json!({
        "event": "engine_status",
        "state": "downloading",
        "message": message.into(),
        "model_id": "",
        "device": "",
        "compute_type": "",
    }));
}

fn run_uv_sync_streaming(
    uv_bin: &Path,
    worker_dir: &Path,
    extra: &str,
    on_event: &Arc<dyn Fn(Value) + Send + Sync>,
) -> Result<(), String> {
    let mut cmd = Command::new(uv_bin);
    cmd.args(["sync", "--python", "3.12", "--extra", extra])
        .current_dir(worker_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    configure_child_env(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Falha ao executar uv sync: {e}"))?;

    let mut recent_lines: Vec<String> = Vec::new();
    if let Some(stderr) = child.stderr.take() {
        let reader = BufReader::new(stderr);
        for line in reader.lines().map_while(Result::ok) {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            eprintln!("[uv] {trimmed}");
            recent_lines.push(trimmed.to_string());
            if recent_lines.len() > 8 {
                recent_lines.remove(0);
            }
            if trimmed.starts_with("Downloading ")
                || trimmed.starts_with("Installed ")
                || trimmed.starts_with("Resolved ")
                || trimmed.starts_with("Prepared ")
                || trimmed.starts_with("Using ")
            {
                let short: String = trimmed.chars().take(72).collect();
                emit_downloading(on_event, format!("Ambiente Python ({extra}): {short}"));
            }
        }
    }

    let status = child
        .wait()
        .map_err(|e| format!("Falha ao aguardar uv sync: {e}"))?;
    if status.success() {
        return Ok(());
    }
    let tail = recent_lines
        .iter()
        .rev()
        .take(4)
        .rev()
        .cloned()
        .collect::<Vec<_>>()
        .join(" | ");
    Err(if tail.is_empty() {
        format!("uv sync retornou código {:?}", status.code())
    } else {
        tail
    })
}

fn bootstrap_python_venv(
    worker_dir: &Path,
    on_event: &Arc<dyn Fn(Value) + Send + Sync>,
) -> Result<PathBuf, String> {
    let py = venv_python_path(worker_dir);
    let ready_stamp = worker_dir.join(".venv_ready");
    let current_version = env!("CARGO_PKG_VERSION");
    let extra = if has_nvidia_gpu() { "cuda" } else { "cpu" };
    let expected_stamp = format!("{current_version}:{extra}");

    let stamped_ok = fs::read_to_string(&ready_stamp)
        .map(|s| s.trim() == expected_stamp)
        .unwrap_or(false);
    if stamped_ok && py.is_file() {
        return Ok(py);
    }

    let label = if extra == "cuda" {
        "GPU NVIDIA detectada — preparando ambiente CUDA..."
    } else {
        "Preparando ambiente Python (modo CPU)..."
    };
    emit_downloading(on_event, label);

    let mut uv_error: Option<String> = None;
    if let Some(uv_bin) = locate_or_install_uv(worker_dir) {
        emit_downloading(
            on_event,
            format!("Instalando dependências ({extra}) via uv..."),
        );
        match run_uv_sync_streaming(&uv_bin, worker_dir, extra, on_event) {
            Ok(()) if py.is_file() => {
                let _ = fs::write(&ready_stamp, &expected_stamp);
                return Ok(py);
            }
            Ok(()) => {
                uv_error = Some("uv concluiu, mas o executável Python do .venv não foi encontrado.".to_string());
            }
            Err(err) => {
                eprintln!("[bootstrap] uv sync failed: {err}");
                uv_error = Some(err);
            }
        }
    }

    // Fallback to system python/python3 with a clean venv (so pip is always present)
    let sys_py = if command_exists("python3") {
        Some("python3")
    } else if command_exists("python") {
        Some("python")
    } else {
        None
    }
    .ok_or_else(|| {
        if let Some(err) = &uv_error {
            format!("Falha ao instalar dependências Python via uv ({err}). Instale o Python 3.12 ou uv e tente novamente.")
        } else {
            "Não foi possível preparar o ambiente Python automaticamente. Instale o Python 3.12 ou uv e abra o aplicativo novamente.".to_string()
        }
    })?;

    // Check if existing .venv has pip; if not (e.g. created by uv), recreate it cleanly
    let mut check_pip = Command::new(&py);
    check_pip
        .args(["-m", "pip", "--version"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    configure_child_env(&mut check_pip);
    let venv_has_pip = py.is_file() && check_pip.status().map(|s| s.success()).unwrap_or(false);

    if !venv_has_pip {
        if py.is_file() {
            let mut ensure_cmd = Command::new(&py);
            ensure_cmd
                .args(["-m", "ensurepip", "--upgrade"])
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            configure_child_env(&mut ensure_cmd);
            let _ = ensure_cmd.status();
        }
        let mut check_pip2 = Command::new(&py);
        check_pip2
            .args(["-m", "pip", "--version"])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        configure_child_env(&mut check_pip2);
        let ready_pip = py.is_file() && check_pip2.status().map(|s| s.success()).unwrap_or(false);
        if !ready_pip {
            let _ = fs::remove_dir_all(worker_dir.join(".venv"));
            let mut venv_cmd = Command::new(sys_py);
            venv_cmd
                .args(["-m", "venv", ".venv"])
                .current_dir(worker_dir)
                .stdout(Stdio::null())
                .stderr(Stdio::piped());
            configure_child_env(&mut venv_cmd);
            let out = venv_cmd
                .output()
                .map_err(|e| format!("Falha ao criar .venv: {e}"))?;
            if !out.status.success() {
                return Err("Falha ao criar ambiente virtual Python (.venv).".to_string());
            }
        }
    }

    emit_downloading(
        on_event,
        format!("Instalando dependências ({extra}) via pip..."),
    );
    let mut pip_up = Command::new(&py);
    pip_up
        .args(["-m", "pip", "install", "--upgrade", "pip"])
        .current_dir(worker_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    configure_child_env(&mut pip_up);
    let _ = pip_up.status();

    let mut install_args: Vec<&str> = vec!["-m", "pip", "install"];
    install_args.extend_from_slice(CORE_PIP_PACKAGES);
    if extra == "cuda" {
        install_args.extend_from_slice(CUDA_PIP_PACKAGES);
    } else {
        install_args.extend_from_slice(CPU_PIP_PACKAGES);
    }

    let mut install_cmd = Command::new(&py);
    install_cmd
        .args(&install_args)
        .current_dir(worker_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_child_env(&mut install_cmd);
    let out = install_cmd
        .output()
        .map_err(|e| format!("Falha ao executar pip install: {e}"))?;
    if !out.status.success() {
        let err_tail = String::from_utf8_lossy(&out.stderr);
        let tail = err_tail
            .lines()
            .rev()
            .take(3)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        let detail = if let Some(uv_err) = uv_error {
            format!("uv: {uv_err} || pip: {tail}")
        } else {
            tail
        };
        return Err(format!("Falha ao instalar dependências Python: {detail}"));
    }

    let _ = fs::write(&ready_stamp, &expected_stamp);
    Ok(py)
}

pub fn resolve_worker_paths(
    base_dir: &Path,
    on_event: &Arc<dyn Fn(Value) + Send + Sync>,
) -> Result<(PathBuf, PathBuf), String> {
    if let Some(found) = find_workspace_worker() {
        return Ok(found);
    }

    let worker_dir = base_dir.join("worker");
    fs::create_dir_all(&worker_dir)
        .map_err(|e| format!("Falha ao criar pasta do worker: {e}"))?;
    materialize_worker_files(&worker_dir)?;
    let py = bootstrap_python_venv(&worker_dir, on_event)?;
    Ok((py, worker_dir.join("engine_worker.py")))
}

pub struct EngineBridge {
    stdin: Arc<Mutex<ChildStdin>>,
    pending: Arc<Mutex<HashMap<u64, mpsc::Sender<Value>>>>,
    next_id: AtomicU64,
    _job: Option<JobGuard>,
    _child: Mutex<Option<Child>>,
}

impl EngineBridge {
    pub fn spawn(
        base_dir: &Path,
        on_event: Arc<dyn Fn(Value) + Send + Sync>,
    ) -> Result<Self, String> {
        let (python_exe, worker_py) = resolve_worker_paths(base_dir, &on_event)?;
        let work_dir = worker_py
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| base_dir.to_path_buf());

        let mut cmd = Command::new(&python_exe);
        cmd.arg("-u")
            .arg(&worker_py)
            .current_dir(&work_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        configure_child_env(&mut cmd);

        // Prepend pip-installed NVIDIA CUDA .so directories on Linux before spawning Python
        #[cfg(not(windows))]
        {
            let nvidia_libs = collect_linux_nvidia_lib_dirs(&work_dir);
            if !nvidia_libs.is_empty() {
                let mut parts: Vec<String> = nvidia_libs
                    .into_iter()
                    .map(|p| p.to_string_lossy().to_string())
                    .collect();
                if let Some(clean) = sanitized_ld_library_path() {
                    parts.push(clean);
                }
                cmd.env("LD_LIBRARY_PATH", parts.join(":"));
            }
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Falha ao iniciar motor de transcrição: {e}"))?;

        let job = JobGuard::new();
        if let Some(ref j) = job {
            j.assign_pid(child.id());
        }

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "Falha ao abrir stdin do worker.".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Falha ao abrir stdout do worker.".to_string())?;
        let stderr = child.stderr.take();

        if let Some(err_stream) = stderr {
            thread::spawn(move || {
                let reader = BufReader::new(err_stream);
                for line in reader.lines().map_while(Result::ok) {
                    eprintln!("[engine_worker] {line}");
                }
            });
        }

        let pending: Arc<Mutex<HashMap<u64, mpsc::Sender<Value>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let pending_reader = pending.clone();
        let on_event_reader = on_event.clone();

        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                    continue;
                };
                if val.get("event").is_some() {
                    on_event_reader(val);
                    continue;
                }
                if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                    if let Ok(mut map) = pending_reader.lock() {
                        if let Some(tx) = map.remove(&id) {
                            let _ = tx.send(val);
                        }
                    }
                }
            }
        });

        Ok(Self {
            stdin: Arc::new(Mutex::new(stdin)),
            pending,
            next_id: AtomicU64::new(1),
            _job: job,
            _child: Mutex::new(Some(child)),
        })
    }

    pub fn call(&self, mut payload: Value, timeout: Duration) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("id".into(), json!(id));
        }
        {
            let mut map = self
                .pending
                .lock()
                .map_err(|_| "Worker lock error".to_string())?;
            map.insert(id, tx);
        }
        let serialized = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
        {
            let mut stdin = self
                .stdin
                .lock()
                .map_err(|_| "Worker stdin lock error".to_string())?;
            if let Err(e) = writeln!(stdin, "{serialized}").and_then(|_| stdin.flush()) {
                if let Ok(mut map) = self.pending.lock() {
                    map.remove(&id);
                }
                return Err(format!("Falha de comunicação com o motor: {e}"));
            }
        }
        rx.recv_timeout(timeout).map_err(|_| {
            if let Ok(mut map) = self.pending.lock() {
                map.remove(&id);
            }
            "Tempo esgotado aguardando resposta do motor.".to_string()
        })
    }

    pub fn init(&self) -> Result<Value, String> {
        self.call(json!({ "cmd": "init" }), Duration::from_secs(25))
    }

    pub fn redetect(&self) -> Result<Value, String> {
        self.call(json!({ "cmd": "redetect" }), Duration::from_secs(20))
    }

    pub fn refresh_models(&self) -> Result<Value, String> {
        self.call(json!({ "cmd": "refresh_models" }), Duration::from_secs(10))
    }

    pub fn load_model(&self, model_id: &str, device_preference: &str, allow_fallback: bool) -> Result<Value, String> {
        self.call(
            json!({
                "cmd": "load_model",
                "model_id": model_id,
                "device_preference": device_preference,
                "allow_fallback": allow_fallback,
            }),
            Duration::from_secs(15),
        )
    }

    pub fn unload_model(&self, reason: &str) -> Result<Value, String> {
        self.call(
            json!({
                "cmd": "unload_model",
                "reason": reason,
            }),
            Duration::from_secs(15),
        )
    }

    pub fn transcribe(
        &self,
        pcm_16k: &[f32],
        language: &str,
        is_partial: bool,
    ) -> Result<Value, String> {
        let byte_slice = unsafe {
            std::slice::from_raw_parts(pcm_16k.as_ptr() as *const u8, pcm_16k.len() * 4)
        };
        let b64 = B64.encode(byte_slice);
        let timeout = if is_partial {
            Duration::from_secs(3)
        } else {
            Duration::from_secs(65)
        };
        self.call(
            json!({
                "cmd": "transcribe",
                "pcm_b64": b64,
                "language": language,
                "is_partial": is_partial,
            }),
            timeout,
        )
    }

    pub fn transcribe_file(&self, file_path: &str, language: &str) -> Result<Value, String> {
        self.call(
            json!({
                "cmd": "transcribe_file",
                "file_path": file_path,
                "language": language,
            }),
            Duration::from_secs(600),
        )
    }

    pub fn shutdown(&self) {
        let _ = self.call(json!({ "cmd": "shutdown" }), Duration::from_secs(3));
        if let Ok(mut guard) = self._child.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}
