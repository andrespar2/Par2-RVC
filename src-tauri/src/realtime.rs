use crate::audio::{find_device, probe_audio};
use crate::engine::EnginePaths;
use crate::error::{AppError, AppResult};
use crate::process;
use crate::rows::{get_model, get_recording};
use crate::state::AppState;
use crate::storage::{clean_path, now_iso, safe_file_name, sha256_file};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, StreamConfig};
use parking_lot::Mutex;
use rtrb::{Consumer, Producer, RingBuffer};
use rubato::{FftFixedIn, Resampler};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct RealtimeParams {
    pub input_device: String,
    pub output_device: String,
    pub model_id: String,
    pub pitch: i32,
    pub index_rate: f32,
    pub protect: f32,
    pub rms_mix_rate: f32,
    pub volume: f32,
    pub block_ms: u32,
    pub crossfade_ms: u32,
    pub extra_ms: u32,
    pub monitor: bool,
    pub record: bool,
}

impl Default for RealtimeParams {
    fn default() -> Self {
        Self {
            input_device: String::new(),
            output_device: String::new(),
            model_id: String::new(),
            pitch: 0,
            index_rate: 0.5,
            protect: 0.33,
            rms_mix_rate: 1.0,
            volume: 1.0,
            block_ms: 250,
            crossfade_ms: 50,
            extra_ms: 2500,
            monitor: true,
            record: false,
        }
    }
}

#[derive(Default)]
pub struct RealtimeStats {
    pub input_rms: AtomicU32,
    pub output_rms: AtomicU32,
    pub latency_ms: AtomicU32,
    pub infer_ms: AtomicU32,
    pub underruns: AtomicU64,
    pub overruns: AtomicU64,
    pub dropped: AtomicU64,
    pub frames: AtomicU64,
    pub started: Mutex<Option<Instant>>,
}

impl RealtimeStats {
    pub fn new() -> Self {
        let s = Self::default();
        *s.started.lock() = Some(Instant::now());
        s
    }
    pub fn set_f32(slot: &AtomicU32, value: f32) {
        slot.store(value.max(0.0).to_bits(), Ordering::Relaxed);
    }
    pub fn get_f32(slot: &AtomicU32) -> f32 {
        f32::from_bits(slot.load(Ordering::Relaxed))
    }
    pub fn snapshot(&self) -> Value {
        let elapsed = {
            let guard = self.started.lock();
            match &*guard {
                Some(t) => t.elapsed().as_secs_f64(),
                None => 0.0,
            }
        };
        json!({
            "inputRms": Self::get_f32(&self.input_rms),
            "outputRms": Self::get_f32(&self.output_rms),
            "latencyMs": Self::get_f32(&self.latency_ms),
            "inferMs": Self::get_f32(&self.infer_ms),
            "underruns": self.underruns.load(Ordering::Relaxed),
            "overruns": self.overruns.load(Ordering::Relaxed),
            "dropped": self.dropped.load(Ordering::Relaxed),
            "frames": self.frames.load(Ordering::Relaxed),
            "elapsedSeconds": elapsed,
        })
    }
}

pub struct RealtimeSession {
    pub stop_flag: Arc<AtomicBool>,
    pub stop_tx: Sender<()>,
    pub stop_writer: TcpStream,
    pub handles: Vec<JoinHandle<()>>,
    pub stats: Arc<RealtimeStats>,
    pub info: Value,
    pub recording_path: Option<PathBuf>,
    pub worker_pid: u32,
    pub error_flag: Arc<Mutex<Option<String>>>,
}

pub struct RealtimeManager {
    pub active: Mutex<Option<RealtimeSession>>,
    pub last_summary: Mutex<Option<Value>>,
}

impl RealtimeManager {
    pub fn new() -> Self {
        Self {
            active: Mutex::new(None),
            last_summary: Mutex::new(None),
        }
    }
    pub fn is_active(&self) -> bool {
        self.active.lock().is_some()
    }
}

struct StreamResampler {
    inner: Option<FftFixedIn<f32>>,
    chunk: usize,
    pending: Vec<f32>,
}

impl StreamResampler {
    fn new(in_sr: u32, out_sr: u32, chunk: usize) -> AppResult<Self> {
        if in_sr == out_sr {
            return Ok(Self {
                inner: None,
                chunk,
                pending: Vec::with_capacity(chunk * 2),
            });
        }
        let inner = FftFixedIn::<f32>::new(in_sr as usize, out_sr as usize, chunk.max(16), 2, 1)
            .map_err(|e| {
                AppError::Message(format!(
                    "No se pudo crear el remuestreador ({in_sr}->{out_sr} Hz): {e}"
                ))
            })?;
        Ok(Self {
            inner: Some(inner),
            chunk: chunk.max(16),
            pending: Vec::with_capacity(chunk.max(16) * 2),
        })
    }

    /// Acepta muestras arbitrarias y devuelve las muestras remuestreadas disponibles.
    fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        match self.inner.as_mut() {
            None => out.extend_from_slice(samples),
            Some(inner) => {
                self.pending.extend_from_slice(samples);
                while self.pending.len() >= self.chunk {
                    let wave = vec![self.pending[..self.chunk].to_vec()];
                    match inner.process(&wave, None) {
                        Ok(processed) => {
                            if let Some(channel) = processed.first() {
                                out.extend_from_slice(channel);
                            }
                        }
                        Err(_) => {
                            // No deberia ocurrir con el tamano correcto; evitar panico en hilo de audio.
                        }
                    }
                    self.pending.drain(..self.chunk);
                }
            }
        }
    }
}

fn rms_of(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    ((sum / samples.len() as f64).sqrt()) as f32
}

fn write_frame(stream: &mut TcpStream, kind: u8, payload: &[u8]) -> std::io::Result<()> {
    let mut header = [0u8; 5];
    header[0] = kind;
    header[1..5].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    stream.write_all(&header)?;
    stream.write_all(payload)?;
    stream.flush()
}

fn recv_exact(stream: &mut TcpStream, n: usize) -> std::io::Result<Option<Vec<u8>>> {
    let mut buf = vec![0u8; n];
    let mut read = 0usize;
    while read < n {
        match stream.read(&mut buf[read..]) {
            Ok(0) => return Ok(None),
            Ok(k) => read += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(Some(buf))
}

fn recv_frame(stream: &mut TcpStream) -> std::io::Result<Option<(u8, Vec<u8>)>> {
    let Some(header) = recv_exact(stream, 5)? else {
        return Ok(None);
    };
    let kind = header[0];
    let len = u32::from_le_bytes([header[1], header[2], header[3], header[4]]) as usize;
    if len > 64 * 1024 * 1024 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Trama demasiado grande",
        ));
    }
    let Some(payload) = recv_exact(stream, len)? else {
        return Ok(None);
    };
    Ok(Some((kind, payload)))
}

fn spawn_worker(engine: &EnginePaths, log_path: &PathBuf) -> AppResult<(u16, u32)> {
    let mut cmd = engine.python_command("realtime_worker.py");
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .current_dir(&engine.rvc_dir);
    // Proceso registrado en el gestor central (CREATE_NO_WINDOW, PID, estado y cierre).
    let (proc_id, mut child) = process::manager()
        .spawn_child("python-realtime", "Conversion en tiempo real", &mut cmd)
        .map_err(|e| {
            AppError::Message(format!("No se pudo iniciar el worker de tiempo real: {e}"))
        })?;
    let worker_pid = child.id();
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        process::kill_tree(worker_pid);
        process::finish_by_id(
            &proc_id,
            None,
            Some("No se pudieron capturar stdout/stderr del worker de tiempo real.".into()),
        );
        return Err(AppError::Message(
            "Sin stdout/stderr del worker de tiempo real".into(),
        ));
    };
    let log_path_clone = log_path.clone();
    let stderr_path = log_path.with_extension("stderr.log");
    // Hilo que lee stderr a archivo.
    std::thread::spawn(move || {
        let mut file = File::create(&stderr_path).ok();
        let mut reader = std::io::BufReader::new(stderr);
        let mut line = String::new();
        loop {
            line.clear();
            match std::io::BufRead::read_line(&mut reader, &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if let Some(f) = file.as_mut() {
                        let _ = f.write_all(line.as_bytes());
                    }
                }
            }
        }
    });
    // Hilo que espera la linea del puerto, drena stdout al log y registra la salida del proceso.
    let (tx, rx) = mpsc::channel::<Result<u16, String>>();
    let log_for_thread = log_path_clone;
    let proc_id_for_thread = proc_id.clone();
    std::thread::spawn(move || {
        use std::io::BufRead;
        let mut reader = std::io::BufReader::new(stdout);
        let mut log = File::create(&log_for_thread).ok();
        let mut port_sent = false;
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if !port_sent {
                        if let Some(port) = line.trim().strip_prefix("PAR2_TCP_PORT ") {
                            if let Ok(p) = port.trim().parse::<u16>() {
                                let _ = tx.send(Ok(p));
                                port_sent = true;
                                continue;
                            }
                        }
                    }
                    if let Some(f) = log.as_mut() {
                        let _ = f.write_all(line.as_bytes());
                    }
                }
            }
        }
        if !port_sent {
            let _ = tx.send(Err(
                "El worker de tiempo real termino antes de abrir el puerto TCP.".into(),
            ));
        }
        let status = child.wait();
        let code = status.as_ref().ok().and_then(|s| s.code());
        let ok = status.as_ref().map(|s| s.success()).unwrap_or(false);
        process::finish_by_id(
            &proc_id_for_thread,
            code,
            if ok {
                None
            } else {
                Some(format!(
                    "El worker de tiempo real termino (codigo {}).",
                    code.unwrap_or(-1)
                ))
            },
        );
    });
    let port = match rx.recv_timeout(Duration::from_secs(150)) {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => {
            process::kill_tree(worker_pid);
            return Err(AppError::Message(e));
        }
        Err(_) => {
            process::kill_tree(worker_pid);
            return Err(AppError::Message(
                "Tiempo de espera agotado iniciando el worker de tiempo real.".into(),
            ));
        }
    };
    Ok((port, worker_pid))
}

pub fn start(state: &Arc<AppState>, params: RealtimeParams) -> AppResult<Value> {
    if state.realtime.is_active() {
        return Err(AppError::Message(
            "Ya hay una sesion de conversion en tiempo real activa. Detenla antes de iniciar otra."
                .into(),
        ));
    }
    state.check_engine_files()?;
    state.check_rvc_assets()?;
    if state.training.active_job_id().is_some() {
        return Err(AppError::Message(
            "Hay un entrenamiento en curso. Detenlo o esperalo antes de usar la conversion en tiempo real para no saturar CPU/RAM.".into(),
        ));
    }
    // Validaciones de parametros
    if params.model_id.trim().is_empty() {
        return Err(AppError::Message(
            "Selecciona un modelo RVC para la conversion en tiempo real.".into(),
        ));
    }
    if !(50..=2000).contains(&params.block_ms) {
        return Err(AppError::Message(
            "El tamano de bloque debe estar entre 50 y 2000 ms.".into(),
        ));
    }
    if !(10..=500).contains(&params.crossfade_ms) {
        return Err(AppError::Message(
            "El crossfade debe estar entre 10 y 500 ms.".into(),
        ));
    }
    if !(500..=6000).contains(&params.extra_ms) {
        return Err(AppError::Message(
            "El contexto extra debe estar entre 500 y 6000 ms.".into(),
        ));
    }
    if !(-24..=24).contains(&params.pitch) {
        return Err(AppError::Message(
            "El pitch debe estar entre -24 y +24 semitonos.".into(),
        ));
    }
    if !(0.0..=1.0).contains(&params.index_rate) {
        return Err(AppError::Message(
            "El indice de busqueda debe estar entre 0 y 1.".into(),
        ));
    }
    if !(0.0..=0.5).contains(&params.protect) {
        return Err(AppError::Message(
            "La proteccion de consonantes debe estar entre 0 y 0.5.".into(),
        ));
    }
    if !(0.0..=2.0).contains(&params.volume) {
        return Err(AppError::Message(
            "El volumen debe estar entre 0 y 2.".into(),
        ));
    }
    if !params.monitor && !params.record {
        return Err(AppError::Message(
            "La monitorizacion y la grabacion estan desactivadas: activa al menos una para iniciar la sesion.".into(),
        ));
    }
    if params.monitor && params.output_device.trim().is_empty() {
        return Err(AppError::Message(
            "Selecciona un dispositivo de salida.".into(),
        ));
    }
    if params.input_device.trim().is_empty() {
        return Err(AppError::Message(
            "Selecciona un dispositivo de entrada (microfono).".into(),
        ));
    }

    let storage = state.storage();
    let model = {
        let db = state.db();
        let conn = db.lock();
        get_model(&conn, &params.model_id)?
            .ok_or_else(|| AppError::Message("El modelo seleccionado no existe.".into()))?
    };
    let model_path = PathBuf::from(&model.file_path);
    if !model_path.is_file() {
        return Err(AppError::Message(format!(
            "No se encontro el archivo del modelo: {}",
            model.file_path
        )));
    }
    if let Some(expected) = model.sha256.as_ref().filter(|s| !s.is_empty()) {
        let actual = sha256_file(&model_path)?;
        if &actual != expected {
            return Err(AppError::Message(
                "El modelo no supera la comprobacion de integridad (SHA-256 distinto). Reimportalo o vuelve a entrenarlo.".into(),
            ));
        }
    }
    let index_path = model.index_path.clone().filter(|p| !p.is_empty());
    if params.index_rate > 0.0 {
        match index_path.as_ref() {
            Some(p) if PathBuf::from(p).is_file() => {}
            _ => {
                return Err(AppError::Message(
                    "Este modelo no tiene indice FAISS asociado y el indice de busqueda es mayor que 0. Baja el indice a 0 o importa un indice valido.".into(),
                ))
            }
        }
    }

    // Configuracion de dispositivos (se consulta antes de abrir los streams).
    let input_dev = find_device(&params.input_device, true)
        .ok_or_else(|| AppError::Message("No se encontro el dispositivo de entrada seleccionado. Actualiza la lista de dispositivos.".into()))?;
    let input_name = input_dev.name().unwrap_or_else(|_| "Entrada".into());
    let input_cfg = input_dev.default_input_config().map_err(|e| {
        AppError::Message(format!(
            "El dispositivo de entrada no ofrece una configuracion valida: {e}"
        ))
    })?;
    let input_sr = input_cfg.sample_rate().0;
    let input_channels = input_cfg.channels() as usize;
    let input_format = input_cfg.sample_format();
    let input_stream_cfg: StreamConfig = input_cfg.into();

    let mut output_name = String::new();
    let mut out_sr = 0u32;
    let mut out_channels = 2usize;
    let mut out_format = SampleFormat::F32;
    let mut output_stream_cfg = StreamConfig {
        channels: 2,
        sample_rate: cpal::SampleRate(48000),
        buffer_size: cpal::BufferSize::Default,
    };
    if params.monitor {
        let output_dev = find_device(&params.output_device, false)
            .ok_or_else(|| AppError::Message("No se encontro el dispositivo de salida seleccionado. Actualiza la lista de dispositivos.".into()))?;
        output_name = output_dev.name().unwrap_or_else(|_| "Salida".into());
        let out_cfg = output_dev.default_output_config().map_err(|e| {
            AppError::Message(format!(
                "El dispositivo de salida no ofrece una configuracion valida: {e}"
            ))
        })?;
        out_sr = out_cfg.sample_rate().0;
        out_channels = out_cfg.channels() as usize;
        out_format = out_cfg.sample_format();
        output_stream_cfg = out_cfg.into();
    }

    let device_mode = state.settings().engine_mode.to_lowercase();
    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let log_path = storage.logs_dir().join(format!("realtime-{ts}.log"));
    let (port, worker_pid) = spawn_worker(&state.engine, &log_path)?;

    let mut writer = match TcpStream::connect(("127.0.0.1", port)) {
        Ok(s) => s,
        Err(e) => {
            kill_pid(worker_pid);
            return Err(AppError::Message(format!(
                "No se pudo conectar al worker de tiempo real en el puerto {port}: {e}. Revisa {}.",
                clean_path(&log_path)
            )));
        }
    };
    let _ = writer.set_nodelay(true);
    let load = json!({
        "cmd": "load",
        "model_path": clean_path(&model_path),
        "index_path": index_path.as_ref().map(|p| clean_path(std::path::Path::new(p))).unwrap_or_default(),
        "pitch": params.pitch,
        "index_rate": params.index_rate,
        "protect": params.protect,
        "device_mode": if device_mode == "gpu" { "gpu" } else if device_mode == "cpu" { "cpu" } else { "auto" },
        "block_ms": params.block_ms,
        "crossfade_ms": params.crossfade_ms,
        "extra_ms": params.extra_ms,
        "formant": 0.0,
    });
    if let Err(e) = write_frame(&mut writer, 1, load.to_string().as_bytes()) {
        kill_pid(worker_pid);
        return Err(AppError::Message(format!(
            "No se pudo enviar la configuracion al worker: {e}"
        )));
    }
    let mut reader = writer
        .try_clone()
        .map_err(|e| AppError::Message(format!("No se pudo duplicar el socket: {e}")))?;
    let _ = reader.set_read_timeout(Some(Duration::from_secs(240)));
    let ready: Value = loop {
        match recv_frame(&mut reader) {
            Ok(Some((1, payload))) => {
                let msg: Value = serde_json::from_slice(&payload).unwrap_or(json!({}));
                match msg.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                    "ready" => break msg,
                    "error" => {
                        let message = msg
                            .get("message")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Error cargando el modelo en el worker")
                            .to_string();
                        kill_pid(worker_pid);
                        let _ = &mut writer;
                        return Err(AppError::Message(format!(
                            "El motor RVC no pudo iniciar el tiempo real: {message}"
                        )));
                    }
                    _ => {}
                }
            }
            Ok(Some(_)) => {}
            Ok(None) => {
                kill_pid(worker_pid);
                return Err(AppError::Message(format!(
                    "El worker de tiempo real se cerro durante la carga del modelo. Revisa {}.",
                    clean_path(&log_path)
                )));
            }
            Err(e) => {
                kill_pid(worker_pid);
                return Err(AppError::Message(format!(
                    "Error esperando al worker de tiempo real: {e}"
                )));
            }
        }
    };
    let _ = reader.set_read_timeout(None);
    let tgt_sr = ready
        .get("tgt_sr")
        .and_then(|v| v.as_u64())
        .unwrap_or(40000) as u32;
    let block_frame_16k = ready
        .get("block_frame_16k")
        .and_then(|v| v.as_u64())
        .unwrap_or(4000) as usize;
    let block_ms_effective = ready
        .get("block_ms_effective")
        .and_then(|v| v.as_f64())
        .unwrap_or(params.block_ms as f64);
    let latency_hint_ms = ready
        .get("latency_hint_ms")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let engine_device = ready
        .get("device")
        .and_then(|v| v.as_str())
        .unwrap_or("cpu")
        .to_string();
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stats = Arc::new(RealtimeStats::new());
    let error_flag: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    // Canal de parada para el hilo de captura (los demas hilos usan stop_flag + cierre TCP).
    let (h_stop_tx, h_stop_rx) = mpsc::channel::<()>();

    // --- Ring buffer de captura (callback -> relay) ---
    let cap_capacity = (input_sr as usize * 2).max(8192);
    let (mut cap_prod, mut cap_cons) = RingBuffer::<f32>::new(cap_capacity);
    // --- Ring buffer de reproduccion (feeder -> callback) ---
    let (mut play_prod, mut play_cons) =
        RingBuffer::<f32>::new(((out_sr.max(48000) as usize) * 2).max(16384));
    let playback_started = Arc::new(AtomicBool::new(false));

    // --- Hilo de captura ---
    let (cap_ready_tx, cap_ready_rx) = mpsc::channel::<Result<(), String>>();
    let cap_input_id = params.input_device.clone();
    let cap_stop_flag = Arc::clone(&stop_flag);
    let cap_stats = Arc::clone(&stats);
    let cap_error = Arc::clone(&error_flag);
    let cap_state = Arc::clone(state);
    let cap_handle = std::thread::Builder::new()
        .name("par2-capture".into())
        .spawn(move || {
            let Some(device) = find_device(&cap_input_id, true) else {
                let _ = cap_ready_tx.send(Err("No se encontro el dispositivo de entrada.".into()));
                return;
            };
            let err_flag = Arc::clone(&cap_error);
            let st = Arc::clone(&cap_state);
            let err_fn = move |err| {
                let msg = format!("Error en la captura de audio: {err}");
                if let Some(slot) = err_flag.lock().as_mut() {
                    *slot = msg.clone();
                }
                st.emit("realtime://error", json!({"message": msg}));
            };
            let build = match input_format {
                SampleFormat::F32 => build_input::<f32>(
                    &device,
                    &input_stream_cfg,
                    input_channels,
                    cap_prod,
                    cap_stats,
                    err_fn,
                ),
                SampleFormat::I16 => build_input::<i16>(
                    &device,
                    &input_stream_cfg,
                    input_channels,
                    cap_prod,
                    cap_stats,
                    err_fn,
                ),
                SampleFormat::U16 => build_input::<u16>(
                    &device,
                    &input_stream_cfg,
                    input_channels,
                    cap_prod,
                    cap_stats,
                    err_fn,
                ),
                other => Err(format!(
                    "Formato de muestra de entrada no soportado: {other:?}"
                )),
            };
            let stream = match build {
                Ok(s) => s,
                Err(e) => {
                    let _ = cap_ready_tx.send(Err(e));
                    return;
                }
            };
            if let Err(e) = stream.play() {
                let _ = cap_ready_tx.send(Err(format!("No se pudo iniciar la captura: {e}")));
                return;
            }
            let _ = cap_ready_tx.send(Ok(()));
            loop {
                match h_stop_rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                if cap_stop_flag.load(Ordering::Relaxed) {
                    break;
                }
            }
            drop(stream);
        })
        .map_err(|e| AppError::Message(format!("No se pudo crear el hilo de captura: {e}")))?;

    // --- Hilo de reproduccion (si monitor activo) ---
    let mut play_ready_rx: Option<Receiver<Result<(), String>>> = None;
    let mut play_handle: Option<JoinHandle<()>> = None;
    if params.monitor {
        let (ptx, prx) = mpsc::channel::<Result<(), String>>();
        play_ready_rx = Some(prx);
        let play_output_id = params.output_device.clone();
        let play_stop_flag = Arc::clone(&stop_flag);
        let play_stats = Arc::clone(&stats);
        let play_error = Arc::clone(&error_flag);
        let play_state = Arc::clone(state);
        let play_started = Arc::clone(&playback_started);
        let handle = std::thread::Builder::new()
            .name("par2-playback".into())
            .spawn(move || {
                let Some(device) = find_device(&play_output_id, false) else {
                    let _ = ptx.send(Err("No se encontro el dispositivo de salida.".into()));
                    return;
                };
                let err_flag = Arc::clone(&play_error);
                let st = Arc::clone(&play_state);
                let err_fn = move |err| {
                    let msg = format!("Error en la reproduccion de audio: {err}");
                    if let Some(slot) = err_flag.lock().as_mut() {
                        *slot = msg.clone();
                    }
                    st.emit("realtime://error", json!({"message": msg}));
                };
                let build = match out_format {
                    SampleFormat::F32 => build_output::<f32>(
                        &device,
                        &output_stream_cfg,
                        out_channels,
                        play_cons,
                        play_stats,
                        play_started,
                        err_fn,
                    ),
                    SampleFormat::I16 => build_output::<i16>(
                        &device,
                        &output_stream_cfg,
                        out_channels,
                        play_cons,
                        play_stats,
                        play_started,
                        err_fn,
                    ),
                    SampleFormat::U16 => build_output::<u16>(
                        &device,
                        &output_stream_cfg,
                        out_channels,
                        play_cons,
                        play_stats,
                        play_started,
                        err_fn,
                    ),
                    other => Err(format!(
                        "Formato de muestra de salida no soportado: {other:?}"
                    )),
                };
                let stream = match build {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = ptx.send(Err(e));
                        return;
                    }
                };
                if let Err(e) = stream.play() {
                    let _ = ptx.send(Err(format!("No se pudo iniciar la reproduccion: {e}")));
                    return;
                }
                let _ = ptx.send(Ok(()));
                while !play_stop_flag.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(60));
                }
                drop(stream);
            })
            .map_err(|e| {
                AppError::Message(format!("No se pudo crear el hilo de reproduccion: {e}"))
            })?;
        play_handle = Some(handle);
    }

    // Esperar a que los streams esten listos antes de arrancar el relay.
    let mut startup_error: Option<String> = None;
    match cap_ready_rx.recv_timeout(Duration::from_secs(8)) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => startup_error = Some(e),
        Err(_) => startup_error = Some("Tiempo de espera agotado abriendo el microfono.".into()),
    }
    if startup_error.is_none() {
        if let Some(rx) = play_ready_rx {
            match rx.recv_timeout(Duration::from_secs(8)) {
                Ok(Ok(())) => {}
                Ok(Err(e)) => startup_error = Some(e),
                Err(_) => {
                    startup_error =
                        Some("Tiempo de espera agotado abriendo la salida de audio.".into())
                }
            }
        }
    }
    if let Some(err) = startup_error {
        stop_flag.store(true, Ordering::SeqCst);
        let _ = h_stop_tx.send(());
        let _ = write_frame(&mut writer, 1, b"{\"cmd\":\"stop\"}");
        kill_pid(worker_pid);
        let _ = cap_handle.join();
        if let Some(h) = play_handle {
            let _ = h.join();
        }
        return Err(AppError::Message(format!(
            "No se pudo iniciar el audio: {err}"
        )));
    }

    // --- Hilo relay: captura -> remuestreo 16k -> worker ---
    let relay_stop_flag = Arc::clone(&stop_flag);
    let relay_stats = Arc::clone(&stats);
    let relay_error = Arc::clone(&error_flag);
    let relay_state = Arc::clone(state);
    let mut relay_writer = writer
        .try_clone()
        .map_err(|e| AppError::Message(format!("No se pudo duplicar el socket para envio: {e}")))?;
    let stop_writer = writer.try_clone().map_err(|e| {
        AppError::Message(format!("No se pudo duplicar el socket para parada: {e}"))
    })?;
    let relay_handle = std::thread::Builder::new()
        .name("par2-relay".into())
        .spawn(move || {
            let mut resampler =
                match StreamResampler::new(input_sr, 16000, (input_sr / 100).max(64) as usize) {
                    Ok(r) => r,
                    Err(e) => {
                        *relay_error.lock() = Some(e.to_string());
                        relay_stop_flag.store(true, Ordering::SeqCst);
                        return;
                    }
                };
            let mut raw_chunk = vec![0.0f32; (input_sr / 100).max(64) as usize];
            let mut resampled_scratch: Vec<f32> = Vec::with_capacity(4096);
            let mut block16k: Vec<f32> = Vec::with_capacity(block_frame_16k);
            while !relay_stop_flag.load(Ordering::Relaxed) {
                let mut got = 0usize;
                while got < raw_chunk.len() {
                    match cap_cons.pop() {
                        Ok(v) => {
                            raw_chunk[got] = v;
                            got += 1;
                        }
                        Err(_) => break,
                    }
                }
                if got == 0 {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
                resampled_scratch.clear();
                resampler.push(&raw_chunk[..got], &mut resampled_scratch);
                block16k.extend_from_slice(&resampled_scratch);
                if block16k.len() >= block_frame_16k {
                    let rms = rms_of(&block16k[..block_frame_16k]);
                    RealtimeStats::set_f32(&relay_stats.input_rms, rms);
                    let payload = &block16k[..block_frame_16k];
                    let bytes: Vec<u8> = payload.iter().flat_map(|s| s.to_le_bytes()).collect();
                    if let Err(e) = write_frame(&mut relay_writer, 2, &bytes) {
                        if !relay_stop_flag.load(Ordering::Relaxed) {
                            let msg =
                                format!("Se perdio la conexion con el motor de conversion: {e}");
                            *relay_error.lock() = Some(msg.clone());
                            relay_state.emit("realtime://error", json!({"message": msg}));
                        }
                        relay_stop_flag.store(true, Ordering::SeqCst);
                        break;
                    }
                    block16k.drain(..block_frame_16k);
                }
            }
        })
        .map_err(|e| AppError::Message(format!("No se pudo crear el hilo de envio: {e}")))?;

    // --- Hilo feeder: worker -> remuestreo salida -> volumen -> ring / grabacion ---
    let feed_stop_flag = Arc::clone(&stop_flag);
    let feed_stats = Arc::clone(&stats);
    let feed_error = Arc::clone(&error_flag);
    let feed_state = Arc::clone(state);
    let feed_started = Arc::clone(&playback_started);
    let volume = params.volume;
    let monitor = params.monitor;
    let record = params.record;
    let recording_path: Option<PathBuf> = if record {
        Some(storage.recordings_dir().join(format!(
            "microfono_{}.wav",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        )))
    } else {
        None
    };
    let recording_path_thread = recording_path.clone();
    let model_for_rec = model.clone();
    let output_sr_for_rec = if monitor { out_sr } else { tgt_sr };
    let output_device_name_for_rec = if monitor {
        output_name.clone()
    } else {
        String::new()
    };
    let tgt_sr_for_feed = tgt_sr;
    let recording_title = format!(
        "Grabacion en tiempo real · {}",
        chrono::Local::now().format("%d/%m/%Y %H:%M")
    );
    let feed_handle = std::thread::Builder::new()
        .name("par2-feeder".into())
        .spawn(move || {
            let rec_sr = output_sr_for_rec;
            let mut resampler = match StreamResampler::new(tgt_sr_for_feed, rec_sr, (tgt_sr_for_feed / 100).max(64) as usize) {
                Ok(r) => r,
                Err(e) => {
                    *feed_error.lock() = Some(e.to_string());
                    feed_stop_flag.store(true, Ordering::SeqCst);
                    return;
                }
            };
            let mut wav: Option<hound::WavWriter<BufWriter<File>>> = None;
            let mut rec_partial: Option<(PathBuf, PathBuf)> = None;
            if let Some(final_path) = recording_path_thread.as_ref() {
                let partial = final_path.with_extension("part.wav");
                let spec = hound::WavSpec {
                    channels: 1,
                    sample_rate: rec_sr,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                };
                match hound::WavWriter::create(&partial, spec) {
                    Ok(w) => {
                        wav = Some(w);
                        rec_partial = Some((partial, final_path.clone()));
                    }
                    Err(e) => {
                        *feed_error.lock() = Some(format!("No se pudo crear el archivo de grabacion: {e}"));
                    }
                }
            }
            let mut scratch: Vec<f32> = Vec::with_capacity(8192);
            let mut resampled: Vec<f32> = Vec::with_capacity(8192);
            let mut written_samples: u64 = 0;
            let mut avg_infer = 0.0f32;
            let mut frames_seen: u64 = 0;
            let mut last_err_emit = Instant::now();
            'outer: loop {
                if feed_stop_flag.load(Ordering::Relaxed) && rec_partial.is_none() && !monitor {
                    break;
                }
                match recv_frame(&mut reader) {
                    Ok(Some((3, payload))) => {
                        scratch.clear();
                        scratch.extend(payload.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
                        if scratch.is_empty() {
                            continue;
                        }
                        resampled.clear();
                        resampler.push(&scratch, &mut resampled);
                        for s in resampled.iter_mut() {
                            *s = (*s * volume).clamp(-1.0, 1.0);
                        }
                        if !resampled.is_empty() {
                            let rms = rms_of(&resampled);
                            RealtimeStats::set_f32(&feed_stats.output_rms, rms);
                        }
                        if monitor {
                            feed_started.store(true, Ordering::Relaxed);
                            for &s in &resampled {
                                if play_prod.push(s).is_err() {
                                    feed_stats.dropped.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        }
                        if let Some(w) = wav.as_mut() {
                            for &s in &resampled {
                                let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                                if w.write_sample(v).is_ok() {
                                    written_samples += 1;
                                }
                            }
                        }
                        frames_seen += 1;
                        feed_stats.frames.store(frames_seen, Ordering::Relaxed);
                        let queued_ms = if monitor {
                            let capacity = ((out_sr.max(48000) as usize) * 2).max(16384);
                            (capacity.saturating_sub(play_prod.slots())) as f32 / out_sr.max(1) as f32 * 1000.0
                        } else {
                            0.0
                        };
                        let latency = latency_hint_ms + avg_infer as f64 + queued_ms as f64;
                        RealtimeStats::set_f32(&feed_stats.latency_ms, latency as f32);
                    }
                    Ok(Some((1, payload))) => {
                        let msg: Value = serde_json::from_slice(&payload).unwrap_or(json!({}));
                        match msg.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                            "stats" => {
                                let infer_ms = msg.get("infer_ms").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                                let avg = msg.get("avg_infer_ms").and_then(|v| v.as_f64()).unwrap_or(infer_ms as f64) as f32;
                                avg_infer = avg;
                                RealtimeStats::set_f32(&feed_stats.infer_ms, avg);
                            }
                            "error" => {
                                let message = msg.get("message").and_then(|v| v.as_str()).unwrap_or("Error del motor RVC").to_string();
                                *feed_error.lock() = Some(message.clone());
                                feed_state.emit("realtime://error", json!({"message": message, "fatal": true}));
                                if msg.get("fatal").and_then(|v| v.as_bool()).unwrap_or(false) {
                                    feed_stop_flag.store(true, Ordering::SeqCst);
                                    break 'outer;
                                }
                            }
                            "log" => {
                                if msg.get("level").and_then(|v| v.as_str()) == Some("error") && last_err_emit.elapsed() > Duration::from_secs(2) {
                                    last_err_emit = Instant::now();
                                }
                            }
                            _ => {}
                        }
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    Err(e) => {
                        if !feed_stop_flag.load(Ordering::Relaxed) {
                            let msg = format!("Conexion con el motor interrumpida: {e}");
                            *feed_error.lock() = Some(msg.clone());
                            feed_state.emit("realtime://error", json!({"message": msg, "fatal": true}));
                        }
                        break;
                    }
                }
            }
            // Finalizar grabacion y registrarla en la base de datos.
            if let Some(w) = wav.take() {
                let _ = w.finalize();
            }
            if let Some((partial, final_path)) = rec_partial {
                if written_samples > 0 {
                    let _ = std::fs::rename(&partial, &final_path);
                    let duration = written_samples as f64 / rec_sr.max(1) as f64;
                    let size = std::fs::metadata(&final_path).map(|m| m.len() as i64).unwrap_or(0);
                    let rec_id = uuid::Uuid::new_v4().to_string();
                    let now = now_iso();
                    let res = {
                        let db = feed_state.db();
                        let conn = db.lock();
                        conn.execute(
                            "INSERT INTO recordings(id, title, file_path, duration, sample_rate, source, structure, character_id, model_id, ai_generated, size_bytes, tags, created_at)
                             VALUES (?1,?2,?3,?4,?5,'microphone',?6,?7,?8,1,?9,'[\"tiempo_real\",\"microfono\"]',?10)",
                            rusqlite::params![rec_id, recording_title, clean_path(&final_path), duration, rec_sr as i64, if monitor { format!("salida:{output_device_name_for_rec}") } else { "sin_salida".to_string() }, model_for_rec.character_id, model_for_rec.id, size, now],
                        )
                    };
                    if res.is_ok() {
                        feed_state.log_activity(
                            "recording",
                            "Grabacion creada",
                            &format!("{} · {:.1} s · modelo {}", recording_title, duration, model_for_rec.name),
                            "success",
                        );
                        feed_state.emit("realtime://recording", json!({"recordingId": rec_id, "path": clean_path(&final_path), "duration": duration}));
                    }
                } else {
                    let _ = std::fs::remove_file(&partial);
                }
            }
        })
        .map_err(|e| AppError::Message(format!("No se pudo crear el hilo de salida: {e}")))?;

    // --- Hilo de estadisticas: emite realtime://stats periodicamente ---
    let stats_stop = Arc::clone(&stop_flag);
    let stats_arc = Arc::clone(&stats);
    let stats_state = Arc::clone(state);
    let stats_handle = std::thread::Builder::new()
        .name("par2-realtime-stats".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_millis(100));
            let snap = stats_arc.snapshot();
            stats_state.emit("realtime://stats", snap);
            if stats_stop.load(Ordering::Relaxed) {
                break;
            }
        })
        .map_err(|e| AppError::Message(format!("No se pudo crear el hilo de estadisticas: {e}")))?;

    let info = json!({
        "active": true,
        "inputDevice": input_name,
        "outputDevice": output_name,
        "inputSampleRate": input_sr,
        "outputSampleRate": out_sr,
        "targetSampleRate": tgt_sr,
        "blockMs": params.block_ms,
        "blockMsEffective": block_ms_effective,
        "blockFrame16k": block_frame_16k,
        "latencyHintMs": latency_hint_ms,
        "engineDevice": engine_device,
        "monitor": monitor,
        "record": record,
        "recordingPath": recording_path.as_ref().map(|p| clean_path(p)),
        "modelId": model.id,
        "modelName": model.name,
        "characterId": model.character_id,
        "startedAt": now_iso(),
        "logPath": clean_path(&log_path),
    });

    let recording_path_for_session = recording_path.clone();
    let mut handles = vec![cap_handle, relay_handle, feed_handle, stats_handle];
    if let Some(h) = play_handle {
        handles.push(h);
    }

    // Emitir resumen inicial y guardar la sesion.
    state.emit("realtime://started", info.clone());
    let session = RealtimeSession {
        stop_flag,
        stop_tx: h_stop_tx,
        stop_writer,
        handles,
        stats,
        info: info.clone(),
        recording_path: recording_path_for_session,
        worker_pid,
        error_flag,
    };
    *state.realtime.active.lock() = Some(session);
    Ok(info)
}

/// Termina el arbol del worker sin invocar `taskkill.exe` ni interpretes de comandos.
fn kill_pid(pid: u32) {
    let _ = process::kill_tree(pid);
}

fn build_input<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    channels: usize,
    mut producer: Producer<f32>,
    stats: Arc<RealtimeStats>,
    err_fn: impl FnMut(cpal::StreamError) + Send + 'static,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + Sample,
    f32: FromSample<T>,
{
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                for frame in data.chunks(channels.max(1)) {
                    let mut sum = 0.0f32;
                    for s in frame {
                        sum += f32::from_sample(*s);
                    }
                    let mono = sum / frame.len().max(1) as f32;
                    if producer.push(mono).is_err() {
                        stats.overruns.fetch_add(1, Ordering::Relaxed);
                    }
                }
            },
            err_fn,
            None,
        )
        .map_err(|e| format!("No se pudo abrir el microfono: {e}"))
}

fn build_output<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    channels: usize,
    mut consumer: Consumer<f32>,
    stats: Arc<RealtimeStats>,
    started: Arc<AtomicBool>,
    err_fn: impl FnMut(cpal::StreamError) + Send + 'static,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let started_now = started.load(Ordering::Relaxed);
                let mut under = 0u64;
                for frame in data.chunks_mut(channels.max(1)) {
                    let sample = match consumer.pop() {
                        Ok(v) => v,
                        Err(_) => {
                            if started_now {
                                under += 1;
                            }
                            0.0
                        }
                    };
                    let out = T::from_sample(sample);
                    for slot in frame.iter_mut() {
                        *slot = out;
                    }
                }
                if under > 0 {
                    stats.underruns.fetch_add(under, Ordering::Relaxed);
                }
            },
            err_fn,
            None,
        )
        .map_err(|e| format!("No se pudo abrir la salida de audio: {e}"))
}

pub fn stop(state: &Arc<AppState>) -> AppResult<Value> {
    let Some(mut session) = state.realtime.active.lock().take() else {
        return Err(AppError::Message(
            "No hay ninguna sesion de tiempo real activa.".into(),
        ));
    };
    // 1) Pedir al worker que termine y despertar hilos.
    let _ = write_frame(&mut session.stop_writer, 1, b"{\"cmd\":\"stop\"}");
    session.stop_flag.store(true, Ordering::SeqCst);
    let _ = session.stop_tx.send(());
    // 2) Esperar a que el worker cierre; si no, terminar su arbol de procesos.
    let wait_until = Instant::now() + Duration::from_secs(6);
    loop {
        // El worker ha terminado si el feeder ya salio (JoinHandle terminado). Sondeamos de forma indirecta:
        // si todos los hilos terminaron, salimos; si no, seguimos esperando hasta el limite.
        if session.handles.iter().all(|h| h.is_finished()) {
            break;
        }
        if Instant::now() >= wait_until {
            kill_pid(session.worker_pid);
            break;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    // 3) Unir hilos (con el worker muerto, el feeder recibe EOF y sale).
    let stats_snapshot = session.stats.snapshot();
    let info = session.info.clone();
    let recording_path = session.recording_path.clone();
    let error = session.error_flag.lock().clone();
    let worker_pid = session.worker_pid;
    // Si el worker no cierra el socket tras matarlo, el join del feeder podria bloquearse;
    // para evitarlo, cerramos la conexion de parada y esperamos con un limite razonable.
    drop(session.stop_writer);
    let join_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let all_done = session.handles.iter().all(|h| h.is_finished());
        if all_done || Instant::now() >= join_deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if !session.handles.iter().all(|h| h.is_finished()) {
        kill_pid(worker_pid);
        std::thread::sleep(Duration::from_millis(300));
    }
    let mut unfinished = 0usize;
    for handle in session.handles.drain(..) {
        if handle.is_finished() {
            let _ = handle.join();
        } else {
            // Ultimo recurso: no bloquear la interfaz; el hilo terminara al morir el worker.
            unfinished += 1;
        }
    }
    // 4) Recuperar la grabacion registrada (si la hay).
    let recorded = recording_path.as_ref().and_then(|p| {
        let db = state.db();
        let conn = db.lock();
        let id: Option<String> = conn
            .query_row(
                "SELECT id FROM recordings WHERE file_path = ?1 ORDER BY created_at DESC LIMIT 1",
                rusqlite::params![clean_path(p)],
                |r| r.get(0),
            )
            .ok();
        match id {
            Some(id) => {
                let _ = probe_audio(&state.engine, p);
                get_recording(&conn, &id).ok().flatten()
            }
            None => None,
        }
    });
    let summary = json!({
        "active": false,
        "info": info,
        "stats": stats_snapshot,
        "recorded": recorded,
        "error": error,
        "unfinishedThreads": unfinished,
        "stoppedAt": now_iso(),
    });
    *state.realtime.last_summary.lock() = Some(summary.clone());
    state.emit("realtime://stopped", summary.clone());
    state.log_activity(
        "realtime",
        "Sesion en tiempo real finalizada",
        &format!(
            "{} · {:.1} s · {} frames · {} underruns{}",
            info.get("outputDevice")
                .and_then(|v| v.as_str())
                .unwrap_or("sin salida"),
            stats_snapshot
                .get("elapsedSeconds")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0),
            stats_snapshot
                .get("frames")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            stats_snapshot
                .get("underruns")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            if recorded.is_some() {
                " · grabacion guardada"
            } else {
                ""
            }
        ),
        if error.is_some() { "warning" } else { "info" },
    );
    Ok(summary)
}

pub fn status(state: &AppState) -> Value {
    let active = state.realtime.active.lock();
    match active.as_ref() {
        Some(session) => json!({
            "active": true,
            "info": session.info,
            "stats": session.stats.snapshot(),
        }),
        None => json!({
            "active": false,
            "lastSummary": state.realtime.last_summary.lock().clone(),
        }),
    }
}

pub fn update_settings_from_session(
    state: &Arc<AppState>,
    params: &RealtimeParams,
) -> AppResult<()> {
    let mut settings = state.settings();
    settings.realtime.input_device = params.input_device.clone();
    settings.realtime.output_device = params.output_device.clone();
    settings.realtime.model_id = params.model_id.clone();
    settings.realtime.pitch = params.pitch;
    settings.realtime.index_rate = params.index_rate;
    settings.realtime.protect = params.protect;
    settings.realtime.rms_mix_rate = params.rms_mix_rate;
    settings.realtime.volume = params.volume;
    settings.realtime.block_ms = params.block_ms;
    settings.realtime.crossfade_ms = params.crossfade_ms;
    settings.realtime.extra_ms = params.extra_ms;
    settings.realtime.monitor = params.monitor;
    state.save_settings(settings)?;
    Ok(())
}
