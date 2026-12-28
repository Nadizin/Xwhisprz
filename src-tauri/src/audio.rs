use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use rustfft::{num_complex::Complex, FftPlanner};
use serde::Serialize;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const TARGET_SAMPLE_RATE: u32 = 16_000;
pub const NUM_BARS: usize = 24;
const FFT_SIZE: usize = 512;

#[derive(Debug, Clone, Serialize)]
pub struct AudioInputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

pub fn list_input_devices() -> Vec<AudioInputDevice> {
    let host = cpal::default_host();
    let default_name = host.default_input_device().and_then(|d| d.name().ok());
    let mut out = Vec::new();
    if let Ok(devices) = host.input_devices() {
        for dev in devices {
            if let Ok(name) = dev.name() {
                let is_default = default_name.as_deref() == Some(name.as_str());
                out.push(AudioInputDevice {
                    id: name.clone(),
                    name,
                    is_default,
                });
            }
        }
    }
    out
}

pub fn list_output_devices() -> Vec<AudioInputDevice> {
    let host = cpal::default_host();
    let mut out = Vec::new();
    #[cfg(windows)]
    {
        let default_name = host.default_output_device().and_then(|d| d.name().ok());
        if let Ok(devices) = host.output_devices() {
            for dev in devices {
                if let Ok(name) = dev.name() {
                    let is_default = default_name.as_deref() == Some(name.as_str());
                    out.push(AudioInputDevice {
                        id: name.clone(),
                        name,
                        is_default,
                    });
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(devices) = host.input_devices() {
            let mut first = true;
            for dev in devices {
                if let Ok(name) = dev.name() {
                    if name.to_lowercase().contains("monitor") {
                        out.push(AudioInputDevice {
                            id: name.clone(),
                            name,
                            is_default: first,
                        });
                        first = false;
                    }
                }
            }
        }
    }
    out
}

pub fn trim_silence(samples: &[f32]) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }
    let frame = (TARGET_SAMPLE_RATE as usize) / 50; // 20ms
    let pad = (TARGET_SAMPLE_RATE as usize * 180) / 1000;
    let n_frames = samples.len() / frame;
    if n_frames == 0 {
        return samples.to_vec();
    }
    let threshold = 0.008f32;
    let mut first: Option<usize> = None;
    let mut last: usize = 0;
    for i in 0..n_frames {
        let slice = &samples[i * frame..(i + 1) * frame];
        let sum_sq: f32 = slice.iter().map(|s| s * s).sum();
        let rms = (sum_sq / frame as f32).sqrt();
        if rms >= threshold {
            if first.is_none() {
                first = Some(i);
            }
            last = i;
        }
    }
    match first {
        None => samples.to_vec(),
        Some(f) => {
            let start = (f * frame).saturating_sub(pad);
            let end = ((last + 1) * frame + pad).min(samples.len());
            samples[start..end].to_vec()
        }
    }
}

struct CaptureBuffers {
    pcm_16k: Vec<f32>,
    max_rms: f32,
    smoothed_bars: [f32; NUM_BARS],
    window_buf: Vec<f32>,
    resample_phase: f64,
    last_emit: Instant,
}

pub struct AudioRecorder {
    stream: Option<Stream>,
    buffers: Arc<Mutex<CaptureBuffers>>,
    start_time: Instant,
}

unsafe impl Send for AudioRecorder {}

impl AudioRecorder {
    pub fn new() -> Self {
        Self {
            stream: None,
            buffers: Arc::new(Mutex::new(CaptureBuffers {
                pcm_16k: Vec::new(),
                max_rms: 0.0,
                smoothed_bars: [0.0; NUM_BARS],
                window_buf: Vec::with_capacity(FFT_SIZE * 2),
                resample_phase: 0.0,
                last_emit: Instant::now(),
            })),
            start_time: Instant::now(),
        }
    }

    pub fn is_recording(&self) -> bool {
        self.stream.is_some()
    }

    pub fn elapsed_s(&self) -> f64 {
        if self.stream.is_some() {
            self.start_time.elapsed().as_secs_f64()
        } else {
            0.0
        }
    }

    pub fn max_rms(&self) -> f32 {
        self.buffers.lock().map(|b| b.max_rms).unwrap_or(0.0)
    }

    pub fn snapshot(&self) -> Vec<f32> {
        self.buffers
            .lock()
            .map(|b| b.pcm_16k.clone())
            .unwrap_or_default()
    }

    pub fn start(
        &mut self,
        device_name: Option<&str>,
        on_levels: Arc<dyn Fn(f32, [f32; NUM_BARS], f64) + Send + Sync>,
    ) -> Result<(), String> {
        self.stop();

        let host = cpal::default_host();
        let device = if let Some(target_name) = device_name {
            host.input_devices()
                .ok()
                .and_then(|mut it| it.find(|d| d.name().ok().as_deref() == Some(target_name)))
                .or_else(|| host.default_input_device())
        } else {
            host.default_input_device()
        }
        .ok_or_else(|| "Nenhum microfone disponível.".to_string())?;

        let supported = device
            .default_input_config()
            .map_err(|e| format!("Falha ao ler configuração do microfone: {e}"))?;

        self.start_with_device(device, supported, on_levels, "Falha ao abrir fluxo do microfone")
    }

    pub fn start_system_loopback(
        &mut self,
        device_name: Option<&str>,
        on_levels: Arc<dyn Fn(f32, [f32; NUM_BARS], f64) + Send + Sync>,
    ) -> Result<(), String> {
        self.stop();

        let host = cpal::default_host();
        #[cfg(windows)]
        {
            let device = if let Some(target_name) = device_name.filter(|s| !s.is_empty()) {
                host.output_devices()
                    .ok()
                    .and_then(|mut it| it.find(|d| d.name().ok().as_deref() == Some(target_name)))
                    .or_else(|| host.default_output_device())
            } else {
                host.default_output_device()
            }
            .ok_or_else(|| "Nenhuma saída de áudio disponível para captura do sistema.".to_string())?;

            let supported = device
                .default_output_config()
                .map_err(|e| format!("Falha ao ler configuração da saída de áudio: {e}"))?;

            return self.start_with_device(
                device,
                supported,
                on_levels,
                "Falha ao abrir captura do áudio do sistema",
            );
        }
        #[cfg(not(windows))]
        {
            let target_name = device_name.filter(|s| !s.is_empty());
            let device = host
                .input_devices()
                .ok()
                .and_then(|mut it| {
                    if let Some(name) = target_name {
                        it.find(|d| d.name().ok().as_deref() == Some(name))
                    } else {
                        it.find(|d| {
                            d.name()
                                .map(|n| n.to_lowercase().contains("monitor"))
                                .unwrap_or(false)
                        })
                    }
                })
                .ok_or_else(|| {
                    "Nenhum dispositivo de monitor de áudio do sistema encontrado.".to_string()
                })?;

            let supported = device
                .default_input_config()
                .map_err(|e| format!("Falha ao ler configuração do monitor de áudio: {e}"))?;

            self.start_with_device(
                device,
                supported,
                on_levels,
                "Falha ao abrir captura do áudio do sistema",
            )
        }
    }

    fn start_with_device(
        &mut self,
        device: cpal::Device,
        supported: cpal::SupportedStreamConfig,
        on_levels: Arc<dyn Fn(f32, [f32; NUM_BARS], f64) + Send + Sync>,
        open_err_prefix: &str,
    ) -> Result<(), String> {
        let sample_rate = supported.sample_rate().0;
        let channels = supported.channels() as usize;
        let sample_format = supported.sample_format();
        let config: StreamConfig = supported.into();

        if let Ok(mut b) = self.buffers.lock() {
            b.pcm_16k.clear();
            b.max_rms = 0.0;
            b.smoothed_bars = [0.0; NUM_BARS];
            b.window_buf.clear();
            b.resample_phase = 0.0;
            b.last_emit = Instant::now() - Duration::from_millis(40);
        }

        self.start_time = Instant::now();
        let started_at = self.start_time;
        let buffers = self.buffers.clone();

        // Precompute FFT planner & Hanning window + log frequency bins
        let fft = FftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE);
        let hann: Vec<f32> = (0..FFT_SIZE)
            .map(|i| {
                0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (FFT_SIZE - 1) as f32).cos())
            })
            .collect();
        let bins = compute_log_bins(TARGET_SAMPLE_RATE, FFT_SIZE, NUM_BARS);

        let ratio = sample_rate as f64 / TARGET_SAMPLE_RATE as f64;
        let err_fn = |err| eprintln!("[audio] stream error: {err}");

        let process_mono = {
            let buffers = buffers.clone();
            let on_levels = on_levels.clone();
            move |mono: &[f32]| {
                let mut emit_data: Option<(f32, [f32; NUM_BARS], f64)> = None;
                if let Ok(mut b) = buffers.lock() {
                    // Resample chunk to 16 kHz mono using linear interpolation
                    let mut out_16k = Vec::with_capacity((mono.len() as f64 / ratio) as usize + 2);
                    if sample_rate == TARGET_SAMPLE_RATE {
                        out_16k.extend_from_slice(mono);
                    } else if !mono.is_empty() {
                        let mut pos = b.resample_phase;
                        while pos < mono.len() as f64 {
                            let i0 = pos.floor() as usize;
                            let frac = (pos - i0 as f64) as f32;
                            let s0 = mono[i0.min(mono.len() - 1)];
                            let s1 = mono[(i0 + 1).min(mono.len() - 1)];
                            out_16k.push(s0 + (s1 - s0) * frac);
                            pos += ratio;
                        }
                        b.resample_phase = pos - mono.len() as f64;
                    }

                    if !out_16k.is_empty() {
                        let sum_sq: f32 = out_16k.iter().map(|s| s * s).sum();
                        let rms = (sum_sq / out_16k.len() as f32 + 1e-12).sqrt();
                        if rms > b.max_rms {
                            b.max_rms = rms;
                        }
                        b.pcm_16k.extend_from_slice(&out_16k);
                        b.window_buf.extend_from_slice(&out_16k);
                        if b.window_buf.len() > FFT_SIZE {
                            let excess = b.window_buf.len() - FFT_SIZE;
                            b.window_buf.drain(0..excess);
                        }

                        if b.window_buf.len() == FFT_SIZE
                            && b.last_emit.elapsed() >= Duration::from_millis(32)
                        {
                            b.last_emit = Instant::now();
                            let mut fft_buf: Vec<Complex<f32>> = b
                                .window_buf
                                .iter()
                                .zip(hann.iter())
                                .map(|(&s, &w)| Complex { re: s * w, im: 0.0 })
                                .collect();
                            fft.process(&mut fft_buf);

                            let energy_boost = (rms * 11.0).clamp(0.0, 1.0);
                            for (i, &(lo, hi)) in bins.iter().enumerate() {
                                let count = (hi - lo).max(1) as f32;
                                let mag_sum: f32 = fft_buf[lo..hi]
                                    .iter()
                                    .map(|c| (c.re * c.re + c.im * c.im).sqrt())
                                    .sum();
                                let mean_mag = mag_sum / count;
                                let norm = ((mean_mag * 3.8).ln_1p() / 2.65).clamp(0.0, 1.0);
                                let center_w = 0.55
                                    + 0.45
                                        * (std::f32::consts::PI * i as f32 / (NUM_BARS - 1) as f32)
                                            .sin();
                                let raw = (norm * center_w + energy_boost * center_w * 0.25)
                                    .clamp(0.0, 1.0);
                                let alpha = if raw > b.smoothed_bars[i] { 0.58 } else { 0.24 };
                                b.smoothed_bars[i] = b.smoothed_bars[i] * (1.0 - alpha) + raw * alpha;
                            }
                            emit_data = Some((
                                (rms * 9.5).clamp(0.0, 1.0),
                                b.smoothed_bars,
                                started_at.elapsed().as_secs_f64(),
                            ));
                        }
                    }
                }
                if let Some((norm_rms, bars, elapsed)) = emit_data {
                    on_levels(norm_rms, bars, elapsed);
                }
            }
        };

        let stream = match sample_format {
            SampleFormat::F32 => device.build_input_stream(
                &config,
                move |data: &[f32], _| {
                    let mono: Vec<f32> = data
                        .chunks(channels)
                        .map(|fr| fr.iter().copied().sum::<f32>() / channels as f32)
                        .collect();
                    process_mono(&mono);
                },
                err_fn,
                None,
            ),
            SampleFormat::I16 => device.build_input_stream(
                &config,
                move |data: &[i16], _| {
                    let mono: Vec<f32> = data
                        .chunks(channels)
                        .map(|fr| {
                            fr.iter().map(|&s| s as f32 / 32768.0).sum::<f32>() / channels as f32
                        })
                        .collect();
                    process_mono(&mono);
                },
                err_fn,
                None,
            ),
            SampleFormat::I32 => device.build_input_stream(
                &config,
                move |data: &[i32], _| {
                    let mono: Vec<f32> = data
                        .chunks(channels)
                        .map(|fr| {
                            fr.iter().map(|&s| s as f32 / 2_147_483_648.0).sum::<f32>()
                                / channels as f32
                        })
                        .collect();
                    process_mono(&mono);
                },
                err_fn,
                None,
            ),
            SampleFormat::U16 => device.build_input_stream(
                &config,
                move |data: &[u16], _| {
                    let mono: Vec<f32> = data
                        .chunks(channels)
                        .map(|fr| {
                            fr.iter()
                                .map(|&s| (s as f32 - 32768.0) / 32768.0)
                                .sum::<f32>()
                                / channels as f32
                        })
                        .collect();
                    process_mono(&mono);
                },
                err_fn,
                None,
            ),
            other => return Err(format!("Formato de áudio não suportado: {other:?}")),
        }
        .map_err(|e| format!("{open_err_prefix}: {e}"))?;

        stream
            .play()
            .map_err(|e| format!("Falha ao iniciar gravação: {e}"))?;
        self.stream = Some(stream);
        Ok(())
    }

    pub fn stop(&mut self) -> Vec<f32> {
        self.stream = None;
        if let Ok(mut b) = self.buffers.lock() {
            let out = std::mem::take(&mut b.pcm_16k);
            b.window_buf.clear();
            b.smoothed_bars = [0.0; NUM_BARS];
            return out;
        }
        Vec::new()
    }
}

fn compute_log_bins(sample_rate: u32, fft_size: usize, num_bars: usize) -> Vec<(usize, usize)> {
    let n_bins = fft_size / 2 + 1;
    let freq_per_bin = sample_rate as f32 / fft_size as f32;
    let min_bin = (80.0 / freq_per_bin).max(1.0);
    let max_bin = (6800.0 / freq_per_bin).min((n_bins - 1) as f32).max(min_bin + 2.0);
    let log_min = min_bin.ln();
    let log_max = max_bin.ln();
    let mut out = Vec::with_capacity(num_bars);
    for i in 0..num_bars {
        let f0 = (log_min + (log_max - log_min) * (i as f32 / num_bars as f32)).exp();
        let f1 = (log_min + (log_max - log_min) * ((i + 1) as f32 / num_bars as f32)).exp();
        let lo = (f0.round() as usize).clamp(1, n_bins - 2);
        let hi = (f1.round() as usize).max(lo + 1).min(n_bins - 1);
        out.push((lo, hi));
    }
    out
}

pub fn play_chime(kind: &'static str) {
    let notes: &[(f32, f32)] = match kind {
        "start" => &[(587.33, 0.05), (880.0, 0.085)],
        "stop" => &[(783.99, 0.045), (523.25, 0.075)],
        _ => &[(311.13, 0.07), (246.94, 0.11)],
    };
    let notes_vec = notes.to_vec();
    thread::spawn(move || {
        let host = cpal::default_host();
        let Some(dev) = host.default_output_device() else {
            return;
        };
        let Ok(cfg) = dev.default_output_config() else {
            return;
        };
        let sr = cfg.sample_rate().0 as f32;
        let ch = cfg.channels() as usize;
        let fmt = cfg.sample_format();
        let stream_cfg: StreamConfig = cfg.into();

        let mut samples = Vec::<f32>::new();
        for (freq, dur) in notes_vec {
            let n = (sr * dur) as usize;
            let attack = (sr * 0.008).max(1.0) as usize;
            for i in 0..n {
                let t = i as f32 / sr;
                let mut env = (-5.0 * t / dur.max(0.001)).exp();
                if i < attack {
                    env *= i as f32 / attack as f32;
                }
                let s = (2.0 * std::f32::consts::PI * freq * t).sin() * env * 0.06;
                samples.push(s);
            }
        }
        let total_ms = ((samples.len() as f32 / sr) * 1000.0) as u64 + 60;
        let pos = Arc::new(Mutex::new(0usize));
        let samples = Arc::new(samples);

        let stream = match fmt {
            SampleFormat::F32 => {
                let p = pos.clone();
                let s = samples.clone();
                dev.build_output_stream(
                    &stream_cfg,
                    move |data: &mut [f32], _| {
                        let mut idx = p.lock().unwrap_or_else(|e| e.into_inner());
                        for fr in data.chunks_mut(ch) {
                            let val = s.get(*idx).copied().unwrap_or(0.0);
                            *idx += 1;
                            for c in fr.iter_mut() {
                                *c = val;
                            }
                        }
                    },
                    |_| {},
                    None,
                )
            }
            SampleFormat::I16 => {
                let p = pos.clone();
                let s = samples.clone();
                dev.build_output_stream(
                    &stream_cfg,
                    move |data: &mut [i16], _| {
                        let mut idx = p.lock().unwrap_or_else(|e| e.into_inner());
                        for fr in data.chunks_mut(ch) {
                            let val = (s.get(*idx).copied().unwrap_or(0.0) * 32767.0) as i16;
                            *idx += 1;
                            for c in fr.iter_mut() {
                                *c = val;
                            }
                        }
                    },
                    |_| {},
                    None,
                )
            }
            _ => return,
        };
        if let Ok(st) = stream {
            if st.play().is_ok() {
                thread::sleep(Duration::from_millis(total_ms));
            }
        }
    });
}
