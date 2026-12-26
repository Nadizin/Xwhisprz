use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::win32::JobGuard;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn resolve_worker_paths(base_dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    let candidates = [
        base_dir.to_path_buf(),
        base_dir.parent().map(|p| p.to_path_buf()).unwrap_or_default(),
        std::env::current_dir().unwrap_or_default(),
    ];
    for root in candidates {
        let py = root.join(".venv").join("Scripts").join("python.exe");
        let worker = root.join("engine_worker.py");
        if py.is_file() && worker.is_file() {
            return Ok((py, worker));
        }
    }
    Err("Ambiente .venv ou engine_worker.py não encontrados.".to_string())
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
        let (python_exe, worker_py) = resolve_worker_paths(base_dir)?;
        let work_dir = worker_py
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| base_dir.to_path_buf());

        let mut child = Command::new(&python_exe)
            .arg("-u")
            .arg(&worker_py)
            .current_dir(&work_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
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

        // Drain stderr so worker never blocks on pipe buffer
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
