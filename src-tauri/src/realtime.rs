use crate::audio::{find_device, probe_audio};
use crate::engine::EnginePaths;
use crate::error::{AppError, AppResult};
use crate::process;
use crate::rows::{get_model, get_recording};
use crate::state::AppState;
use crate::storage::{clean_path, now_iso, safe_file_name, sha256_file};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, StreamConfig};
use parking_lot::{Condvar, Mutex};
use rtrb::{Consumer, Producer, RingBuffer};
use rubato::{FftFixedIn, Resampler};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Tamano maximo de audio convertido encolado para reproduccion (ms). Si un bloque
/// completo no cabe (o superaria este margen), se descarta el bloque entero.
const MAX_PLAYBACK_BUFFER_MS: f64 = 4000.0;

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
    /// Modo automatico de bloque/contexto (calibra y adapta con mediciones reales).
    pub auto_config: bool,
    /// VAD por energia: en silencio no se infiere y se drena la cola de crossfade.
    pub vad_enabled: bool,
    /// Recomendacion automatica de pitch (semitonos) bloqueada una vez por sesion.
    pub pitch_auto: bool,
    /// Algoritmo F0: "auto" o "astraf0" (RMVPE/FCPE no estan incluidos en el runtime).
    pub f0_method: String,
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
            auto_config: true,
            vad_enabled: true,
            pitch_auto: false,
            f0_method: "auto".into(),
        }
    }
}

#[derive(Default)]
pub struct RealtimeStats {
    pub input_rms: AtomicU32,
    pub output_rms: AtomicU32,
    pub latency_ms: AtomicU32,
    pub latency_peak_ms: AtomicU32,
    pub processing_ms: AtomicU32,
    pub queued_ms: AtomicU32,
    pub playback_ms: AtomicU32,
    pub infer_ms: AtomicU32,
    pub underruns: AtomicU64,
    pub overruns: AtomicU64,
    pub dropped: AtomicU64,
    pub dropped_input: AtomicU64,
    pub dropped_playback: AtomicU64,
    pub duplicates: AtomicU64,
    pub frames: AtomicU64,
    pub blocks_sent: AtomicU64,
    pub started: Mutex<Option<Instant>>,
    /// Ultimo mensaje `stats` agregado del worker Python (desgloses, percentiles, auto, pitch).
    pub worker_stats: Mutex<Option<Value>>,
    /// Ultima configuracion usada notificada por `reconfigured`.
    pub last_config: Mutex<Option<Value>>,
}

impl RealtimeStats {
    pub fn new() -> Self {
        let s = Self::default();
        *s.started.lock() = Some(Instant::now());
        s
    }
    pub fn set_f32(slot: &AtomicU32, value: f32) {
        slot.store(
            if value.is_finite() {
                value.max(0.0)
            } else {
                0.0
            }
            .to_bits(),
            Ordering::Relaxed,
        );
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
        let worker = self.worker_stats.lock().clone();
        let config = self.last_config.lock().clone();
        let infer_from_worker = worker
            .as_ref()
            .and_then(|w| w.get("avg_infer_ms").and_then(|v| v.as_f64()))
            .filter(|v| *v > 0.0)
            .map(|v| v as f32);
        let infer_ms = infer_from_worker.unwrap_or_else(|| Self::get_f32(&self.infer_ms));
        let mut value = json!({
            "inputRms": Self::get_f32(&self.input_rms),
            "outputRms": Self::get_f32(&self.output_rms),
            "latencyMs": Self::get_f32(&self.latency_ms),
            "latencyPeakMs": Self::get_f32(&self.latency_peak_ms),
            "processingMs": Self::get_f32(&self.processing_ms),
            "queuedMs": Self::get_f32(&self.queued_ms),
            "playbackBufferMs": Self::get_f32(&self.playback_ms),
            "inferMs": infer_ms,
            "underruns": self.underruns.load(Ordering::Relaxed),
            "overruns": self.overruns.load(Ordering::Relaxed),
            "dropped": self.dropped.load(Ordering::Relaxed),
            "droppedInput": self.dropped_input.load(Ordering::Relaxed),
            "droppedPlayback": self.dropped_playback.load(Ordering::Relaxed),
            "duplicates": self.duplicates.load(Ordering::Relaxed),
            "frames": self.frames.load(Ordering::Relaxed),
            "blocksSent": self.blocks_sent.load(Ordering::Relaxed),
            "elapsedSeconds": elapsed,
        });
        if let Some(w) = worker {
            value["worker"] = w;
        }
        if let Some(c) = config {
            value["config"] = c;
        }
        value
    }
}

/// Resultado de aceptar una salida con secuencia del worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputSeqResult {
    /// Secuencia nueva y creciente: se procesa una unica vez.
    Accepted(Instant),
    /// Secuencia repetida o antigua: se descarta y se contabiliza.
    Duplicate,
}

/// Bloque capturado pendiente de enviar al worker.
#[derive(Debug)]
pub struct PendingBlock {
    pub seq: u64,
    pub samples: Vec<f32>,
    pub created_at: Instant,
}

#[derive(Debug)]
pub enum FlowAction {
    Send(PendingBlock),
    Stop,
}

struct FlowState {
    stopped: bool,
    next_seq: u64,
    in_flight: Option<(u64, Instant)>,
    pending: Option<PendingBlock>,
    last_output_seq: u64,
    feedback_underruns: u64,
    feedback_dropped: u64,
}

/// Control de flujo entre captura, escritura TCP y salida del worker.
///
/// - Como maximo hay un bloque en vuelo en el worker; mientras tanto solo se conserva
///   el ultimo bloque capturado (slot de ultimo-gana). Los intermedios se descartan
///   de forma controlada y contabilizada: nunca se acumula audio obsoleto.
/// - La salida solo se acepta si su secuencia es estrictamente creciente; cualquier
///   secuencia repetida o antigua se rechaza (cero audio duplicado).
pub struct FlowControl {
    state: Mutex<FlowState>,
    cv: Condvar,
}

impl FlowControl {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(FlowState {
                stopped: false,
                next_seq: 1,
                in_flight: None,
                pending: None,
                last_output_seq: 0,
                feedback_underruns: 0,
                feedback_dropped: 0,
            }),
            cv: Condvar::new(),
        }
    }

    /// Encola el ultimo bloque capturado. Nunca bloquea en red. Devuelve
    /// `(seq, reemplazo_obsoleto)`; `reemplazo_obsoleto` es true si se descarto un
    /// bloque pendiente anterior que ya no se enviara.
    pub fn submit(&self, samples: Vec<f32>) -> (u64, bool) {
        let mut st = self.state.lock();
        if st.stopped {
            return (0, false);
        }
        let seq = st.next_seq;
        st.next_seq = st.next_seq.saturating_add(1);
        let block = PendingBlock {
            seq,
            samples,
            created_at: Instant::now(),
        };
        let replaced = st.pending.replace(block).is_some();
        self.cv.notify_all();
        (seq, replaced)
    }

    /// Llamado por el hilo escritor: espera hasta que no haya bloque en vuelo y haya
    /// uno pendiente, o hasta que la sesion se detenga.
    pub fn next_action(&self, stop: &AtomicBool) -> FlowAction {
        let mut st = self.state.lock();
        loop {
            if st.stopped || stop.load(Ordering::SeqCst) {
                return FlowAction::Stop;
            }
            if st.in_flight.is_none() {
                if let Some(pending) = st.pending.take() {
                    st.in_flight = Some((pending.seq, pending.created_at));
                    return FlowAction::Send(pending);
                }
            }
            let _ = self.cv.wait_for(&mut st, Duration::from_millis(50));
        }
    }

    /// Registra una salida con secuencia. Acepta solo secuencias crecientes y libera
    /// el vuelo cuando corresponde para enviar el siguiente bloque mas reciente.
    pub fn on_output(&self, seq: u64) -> OutputSeqResult {
        let mut st = self.state.lock();
        // Solo es valida la salida del bloque que realmente esta en vuelo y con una
        // secuencia estrictamente creciente. Cualquier otra (repetida, antigua o de un
        // bloque descartado que nunca se envio) se rechaza y se contabiliza aparte.
        let Some((inflight_seq, at)) = st.in_flight else {
            return OutputSeqResult::Duplicate;
        };
        if seq <= st.last_output_seq || seq != inflight_seq {
            return OutputSeqResult::Duplicate;
        }
        st.last_output_seq = seq;
        st.in_flight = None;
        self.cv.notify_all();
        OutputSeqResult::Accepted(at)
    }

    /// Compatibilidad con workers antiguos (tipo 3 sin secuencia).
    pub fn on_legacy_output(&self) -> Instant {
        let mut st = self.state.lock();
        let (seq, at) = st.in_flight.take().unwrap_or((0, Instant::now()));
        st.last_output_seq = st.last_output_seq.max(seq).saturating_add(1);
        self.cv.notify_all();
        at
    }

    pub fn push_feedback(&self, underruns: u64, dropped: u64) {
        if underruns == 0 && dropped == 0 {
            return;
        }
        let mut st = self.state.lock();
        st.feedback_underruns = st.feedback_underruns.saturating_add(underruns);
        st.feedback_dropped = st.feedback_dropped.saturating_add(dropped);
    }

    pub fn take_feedback(&self) -> Option<(u64, u64)> {
        let mut st = self.state.lock();
        if st.feedback_underruns == 0 && st.feedback_dropped == 0 {
            return None;
        }
        let u = st.feedback_underruns;
        let d = st.feedback_dropped;
        st.feedback_underruns = 0;
        st.feedback_dropped = 0;
        Some((u, d))
    }

    pub fn begin_stop(&self) {
        let mut st = self.state.lock();
        st.stopped = true;
        st.pending = None;
        self.cv.notify_all();
    }
}

/// Latencia medida de extremo a extremo desde el inicio del bloque capturado hasta
/// que termina de reproducirse: edad del bloque + cola de reproduccion + duracion del bloque.
fn measured_latency_ms(age_ms: f64, queued_ms: f64, block_audio_ms: f64) -> f64 {
    age_ms.max(0.0) + queued_ms.max(0.0) + block_audio_ms.max(0.0)
}

/// Decide si un bloque completo cabe en el ring de reproduccion sin superar el margen.
fn playback_block_fits(
    free_slots: usize,
    capacity: usize,
    block_samples: usize,
    out_sr: u32,
    max_buffer_ms: f64,
) -> bool {
    if block_samples == 0 || free_slots < block_samples || out_sr == 0 {
        return block_samples == 0;
    }
    let occupied = capacity.saturating_sub(free_slots);
    let queued_ms = occupied as f64 / out_sr as f64 * 1000.0;
    let block_ms = block_samples as f64 / out_sr as f64 * 1000.0;
    queued_ms + block_ms <= max_buffer_ms
}

pub struct RealtimeSession {
    pub stop_flag: Arc<AtomicBool>,
    pub stop_tx: Sender<()>,
    pub flow: Arc<FlowControl>,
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
    crate::audio_tools::ensure_no_audio_job(state)?;
    // Validaciones de parametros
    if params.model_id.trim().is_empty() {
        return Err(AppError::Message(
            "Selecciona un modelo RVC para la conversion en tiempo real.".into(),
        ));
    }
    if !(100..=2000).contains(&params.block_ms) {
        return Err(AppError::Message(
            "El tamano de bloque debe estar entre 100 y 2000 ms.".into(),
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
    let f0_method = params.f0_method.trim().to_lowercase();
    if !["", "auto", "astraf0"].contains(&f0_method.as_str()) {
        return Err(AppError::Message(format!(
            "Algoritmo F0 «{}» no compatible con este motor. Algoritmos disponibles: AstraF0 (auto/astraf0). RMVPE y FCPE no estan incluidos en el runtime.",
            params.f0_method
        )));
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
        "auto_config": params.auto_config,
        "vad_enabled": params.vad_enabled,
        "pitch_auto": params.pitch_auto,
        "f0_method": if f0_method.is_empty() { "auto" } else { f0_method.as_str() },
        "protocol": 4,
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
    let configured_block_ms = ready
        .get("block_ms")
        .and_then(|v| v.as_f64())
        .unwrap_or(params.block_ms as f64);
    let configured_extra_ms = ready
        .get("extra_ms")
        .and_then(|v| v.as_f64())
        .unwrap_or(params.extra_ms as f64);
    let configured_crossfade_ms = ready
        .get("crossfade_ms")
        .and_then(|v| v.as_f64())
        .unwrap_or(params.crossfade_ms as f64);
    let ready_auto_config = ready.get("auto_config").cloned().unwrap_or(Value::Null);
    let ready_pitch = ready.get("pitch").cloned().unwrap_or(Value::Null);
    let ready_config = ready.get("config").cloned().unwrap_or(Value::Null);
    let f0_method_ready = ready
        .get("f0_method")
        .and_then(|v| v.as_str())
        .unwrap_or("astraf0")
        .to_string();
    let f0_methods_available = ready
        .get("f0_methods_available")
        .cloned()
        .unwrap_or_else(|| json!(["astraf0"]));
    let worker_version = ready
        .get("worker_version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let block_frame_16k_atomic = Arc::new(AtomicUsize::new(block_frame_16k.max(160)));
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stats = Arc::new(RealtimeStats::new());
    let flow = Arc::new(FlowControl::new());
    {
        let mut cfg = ready_config.clone();
        if let Some(obj) = cfg.as_object_mut() {
            if !obj.contains_key("auto_config") {
                obj.insert("auto_config".into(), ready_auto_config.clone());
            }
            if !obj.contains_key("pitch") {
                obj.insert("pitch".into(), ready_pitch.clone());
            }
        }
        *stats.last_config.lock() = Some(cfg);
    }
    let error_flag: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    // Canal de parada para el hilo de captura (los demas hilos usan stop_flag + cierre TCP).
    let (h_stop_tx, h_stop_rx) = mpsc::channel::<()>();

    // --- Ring buffer de captura (callback -> relay) ---
    let cap_capacity = (input_sr as usize * 2).max(8192);
    let (cap_prod, mut cap_cons) = RingBuffer::<f32>::new(cap_capacity);
    // --- Ring buffer de reproduccion (feeder -> callback) ---
    // Capacidad acotada a 6 s para admitir bloques de hasta 2000 ms + crossfade sin
    // bloquear el callback; el exceso se controla descartando bloques completos.
    let play_capacity = ((out_sr.max(48000) as usize) * 6).max(32768);
    let (mut play_prod, play_cons) = RingBuffer::<f32>::new(play_capacity);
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

    // --- Hilo escritor: envia al worker como maximo un bloque en vuelo ---
    // Posee el unico extremo de escritura del socket para que los comandos (feedback,
    // stop) y el audio nunca se entrelacen. Si el worker esta ocupado, el relay sigue
    // capturando y el bloque pendiente se sustituye por el mas reciente (ultimo-gana).
    let writer_flow = Arc::clone(&flow);
    let writer_stop_flag = Arc::clone(&stop_flag);
    let writer_stats = Arc::clone(&stats);
    let writer_error = Arc::clone(&error_flag);
    let writer_state = Arc::clone(state);
    let writer_handle = std::thread::Builder::new()
        .name("par2-worker-writer".into())
        .spawn(move || {
            let mut writer = writer;
            loop {
                match writer_flow.next_action(&writer_stop_flag) {
                    FlowAction::Stop => {
                        let _ = write_frame(&mut writer, 1, b"{\"cmd\":\"stop\"}");
                        break;
                    }
                    FlowAction::Send(block) => {
                        if let Some((u, d)) = writer_flow.take_feedback() {
                            let msg = json!({
                                "cmd": "feedback",
                                "underruns": u,
                                "dropped": d,
                            });
                            if let Err(e) = write_frame(&mut writer, 1, msg.to_string().as_bytes())
                            {
                                if !writer_stop_flag.load(Ordering::Relaxed) {
                                    let text = format!(
                                        "Se perdio la conexion con el motor de conversion: {e}"
                                    );
                                    *writer_error.lock() = Some(text.clone());
                                    writer_state.emit(
                                        "realtime://error",
                                        json!({"message": text, "fatal": true}),
                                    );
                                }
                                writer_stop_flag.store(true, Ordering::SeqCst);
                                writer_flow.begin_stop();
                                break;
                            }
                        }
                        let mut payload = Vec::with_capacity(8 + block.samples.len() * 4);
                        payload.extend_from_slice(&block.seq.to_le_bytes());
                        for s in &block.samples {
                            payload.extend_from_slice(&s.to_le_bytes());
                        }
                        if let Err(e) = write_frame(&mut writer, 4, &payload) {
                            if !writer_stop_flag.load(Ordering::Relaxed) {
                                let text = format!(
                                    "Se perdio la conexion con el motor de conversion: {e}"
                                );
                                *writer_error.lock() = Some(text.clone());
                                writer_state.emit(
                                    "realtime://error",
                                    json!({"message": text, "fatal": true}),
                                );
                            }
                            writer_stop_flag.store(true, Ordering::SeqCst);
                            writer_flow.begin_stop();
                            break;
                        }
                        writer_stats.blocks_sent.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        })
        .map_err(|e| AppError::Message(format!("No se pudo crear el hilo de envio: {e}")))?;

    // --- Hilo relay: captura -> remuestreo 16k -> bloques con secuencia (sin bloquear en red) ---
    let relay_stop_flag = Arc::clone(&stop_flag);
    let relay_stats = Arc::clone(&stats);
    let relay_error = Arc::clone(&error_flag);
    let relay_flow = Arc::clone(&flow);
    let relay_block_atomic = Arc::clone(&block_frame_16k_atomic);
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
            let mut block16k: Vec<f32> =
                Vec::with_capacity(relay_block_atomic.load(Ordering::Acquire));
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
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                resampled_scratch.clear();
                resampler.push(&raw_chunk[..got], &mut resampled_scratch);
                block16k.extend_from_slice(&resampled_scratch);
                loop {
                    // El tamano de bloque puede cambiar en caliente en modo automatico.
                    let target = relay_block_atomic.load(Ordering::Acquire).max(160);
                    if block16k.len() < target {
                        break;
                    }
                    let block: Vec<f32> = block16k.drain(..target).collect();
                    let rms = rms_of(&block);
                    RealtimeStats::set_f32(&relay_stats.input_rms, rms);
                    let (seq, replaced) = relay_flow.submit(block);
                    if seq == 0 {
                        break;
                    }
                    if replaced {
                        // Bloque capturado obsoleto reemplazado por el mas reciente.
                        relay_stats.dropped.fetch_add(1, Ordering::Relaxed);
                        relay_stats.dropped_input.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        })
        .map_err(|e| AppError::Message(format!("No se pudo crear el hilo de envio: {e}")))?;

    // --- Hilo feeder: worker -> validacion por secuencia -> remuestreo -> ring / grabacion ---
    let feed_stop_flag = Arc::clone(&stop_flag);
    let feed_stats = Arc::clone(&stats);
    let feed_error = Arc::clone(&error_flag);
    let feed_state = Arc::clone(state);
    let feed_started = Arc::clone(&playback_started);
    let feed_flow = Arc::clone(&flow);
    let feed_block_atomic = Arc::clone(&block_frame_16k_atomic);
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
            let mut frames_seen: u64 = 0;
            let mut last_err_emit = Instant::now();
            let mut last_underruns_reported: u64 = 0;
            let mut last_dropped_reported: u64 = 0;
            'outer: loop {
                if feed_stop_flag.load(Ordering::Relaxed) && rec_partial.is_none() && !monitor {
                    break;
                }
                // Enviar al worker el delta de cortes/descartes para la adaptacion automatica.
                let u_now = feed_stats.underruns.load(Ordering::Relaxed);
                let d_now = feed_stats.dropped.load(Ordering::Relaxed);
                if u_now > last_underruns_reported || d_now > last_dropped_reported {
                    feed_flow.push_feedback(
                        u_now.saturating_sub(last_underruns_reported),
                        d_now.saturating_sub(last_dropped_reported),
                    );
                    last_underruns_reported = u_now;
                    last_dropped_reported = d_now;
                }
                match recv_frame(&mut reader) {
                    Ok(Some((kind, payload))) if kind == 5 || kind == 3 => {
                        let created_at;
                        let sample_bytes: &[u8];
                        if kind == 5 {
                            if payload.len() < 8 {
                                feed_stats.duplicates.fetch_add(1, Ordering::Relaxed);
                                continue;
                            }
                            let seq = u64::from_le_bytes([
                                payload[0], payload[1], payload[2], payload[3],
                                payload[4], payload[5], payload[6], payload[7],
                            ]);
                            match feed_flow.on_output(seq) {
                                OutputSeqResult::Accepted(at) => {
                                    created_at = at;
                                    sample_bytes = &payload[8..];
                                }
                                OutputSeqResult::Duplicate => {
                                    // Secuencia repetida o antigua: no se reproduce ni graba otra vez.
                                    feed_stats.duplicates.fetch_add(1, Ordering::Relaxed);
                                    continue;
                                }
                            }
                        } else {
                            // Compatibilidad con workers antiguos (sin secuencia).
                            created_at = feed_flow.on_legacy_output();
                            sample_bytes = &payload[..];
                        }
                        let age_ms = created_at.elapsed().as_secs_f64() * 1000.0;
                        scratch.clear();
                        scratch.extend(
                            sample_bytes
                                .chunks_exact(4)
                                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])),
                        );
                        if scratch.is_empty() {
                            continue;
                        }
                        let block_audio_ms =
                            scratch.len() as f64 / tgt_sr_for_feed.max(1) as f64 * 1000.0;
                        resampled.clear();
                        resampler.push(&scratch, &mut resampled);
                        for s in resampled.iter_mut() {
                            *s = (*s * volume).clamp(-1.0, 1.0);
                        }
                        if !resampled.is_empty() {
                            let rms = rms_of(&resampled);
                            RealtimeStats::set_f32(&feed_stats.output_rms, rms);
                        }
                        let mut queued_after_ms = 0.0f64;
                        if monitor {
                            let fits = playback_block_fits(
                                play_prod.slots(),
                                play_capacity,
                                resampled.len(),
                                out_sr,
                                MAX_PLAYBACK_BUFFER_MS,
                            );
                            if fits && !resampled.is_empty() {
                                feed_started.store(true, Ordering::Relaxed);
                                let mut failed = false;
                                for &s in &resampled {
                                    if play_prod.push(s).is_err() {
                                        failed = true;
                                        break;
                                    }
                                }
                                if failed {
                                    feed_stats.dropped.fetch_add(1, Ordering::Relaxed);
                                    feed_stats.dropped_playback.fetch_add(1, Ordering::Relaxed);
                                }
                            } else if !resampled.is_empty() {
                                // No cabe entero o superaria el margen: se descarta el bloque
                                // completo; nunca se inserta medio bloque ni se bloquea el audio.
                                feed_stats.dropped.fetch_add(1, Ordering::Relaxed);
                                feed_stats.dropped_playback.fetch_add(1, Ordering::Relaxed);
                            }
                            let occupied = play_capacity.saturating_sub(play_prod.slots());
                            queued_after_ms =
                                occupied as f64 / out_sr.max(1) as f64 * 1000.0;
                            RealtimeStats::set_f32(&feed_stats.playback_ms, queued_after_ms as f32);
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
                        let total_latency = measured_latency_ms(age_ms, queued_after_ms, block_audio_ms);
                        let prev = RealtimeStats::get_f32(&feed_stats.latency_ms) as f64;
                        let smooth = if prev <= 0.0 {
                            total_latency
                        } else {
                            prev * 0.7 + total_latency * 0.3
                        };
                        RealtimeStats::set_f32(&feed_stats.latency_ms, smooth as f32);
                        RealtimeStats::set_f32(&feed_stats.processing_ms, age_ms as f32);
                        RealtimeStats::set_f32(&feed_stats.queued_ms, queued_after_ms as f32);
                        let peak_bits = (total_latency as f32).to_bits();
                        if peak_bits > feed_stats.latency_peak_ms.load(Ordering::Relaxed) {
                            feed_stats.latency_peak_ms.store(peak_bits, Ordering::Relaxed);
                        }
                    }
                    Ok(Some((1, payload))) => {
                        let msg: Value = serde_json::from_slice(&payload).unwrap_or(json!({}));
                        match msg.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                            "stats" => {
                                let infer = msg
                                    .get("avg_infer_ms")
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or_else(|| {
                                        msg.get("infer_ms").and_then(|v| v.as_f64()).unwrap_or(0.0)
                                    }) as f32;
                                RealtimeStats::set_f32(&feed_stats.infer_ms, infer);
                                *feed_stats.worker_stats.lock() = Some(msg.clone());
                            }
                            "reconfigured" => {
                                if let Some(bf) = msg.get("block_frame_16k").and_then(|v| v.as_u64()) {
                                    if bf >= 160 {
                                        feed_block_atomic.store(bf as usize, Ordering::Release);
                                    }
                                }
                                let config = json!({
                                    "kind": msg.get("kind"),
                                    "block_ms": msg.get("block_ms"),
                                    "block_ms_effective": msg.get("block_ms_effective"),
                                    "block_frame_16k": msg.get("block_frame_16k"),
                                    "extra_ms": msg.get("extra_ms"),
                                    "crossfade_ms": msg.get("crossfade_ms"),
                                    "reason": msg.get("reason"),
                                    "auto_config": msg.get("auto_config"),
                                    "pitch": msg.get("pitch"),
                                    "pitch_used": msg.get("pitch_used"),
                                    "f0_method": msg.get("f0_method"),
                                });
                                *feed_stats.last_config.lock() = Some(config);
                                let mut ws = feed_stats.worker_stats.lock();
                                if let Some(w) = ws.as_mut() {
                                    if let Some(obj) = w.as_object_mut() {
                                        if let Some(ac) = msg.get("auto_config") {
                                            obj.insert("auto_config".into(), ac.clone());
                                        }
                                        if let Some(p) = msg.get("pitch") {
                                            obj.insert("pitch".into(), p.clone());
                                        }
                                        if let Some(pu) = msg.get("pitch_used") {
                                            obj.insert("pitch_used".into(), pu.clone());
                                        }
                                    }
                                }
                            }
                            "error" => {
                                let message = msg.get("message").and_then(|v| v.as_str()).unwrap_or("Error del motor RVC").to_string();
                                *feed_error.lock() = Some(message.clone());
                                feed_state.emit("realtime://error", json!({"message": message, "fatal": true}));
                                if msg.get("fatal").and_then(|v| v.as_bool()).unwrap_or(false) {
                                    feed_stop_flag.store(true, Ordering::SeqCst);
                                    feed_flow.begin_stop();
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
        "blockMs": configured_block_ms,
        "blockMsEffective": block_ms_effective,
        "blockFrame16k": block_frame_16k,
        "extraMs": configured_extra_ms,
        "crossfadeMs": configured_crossfade_ms,
        "latencyHintMs": latency_hint_ms,
        "autoConfig": ready_auto_config,
        "config": ready_config,
        "pitch": ready_pitch,
        "pitchAuto": params.pitch_auto,
        "vadEnabled": params.vad_enabled,
        "f0Method": f0_method_ready,
        "f0MethodsAvailable": f0_methods_available,
        "workerVersion": worker_version,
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
    let mut handles = vec![
        cap_handle,
        writer_handle,
        relay_handle,
        feed_handle,
        stats_handle,
    ];
    if let Some(h) = play_handle {
        handles.push(h);
    }

    // Emitir resumen inicial y guardar la sesion.
    state.emit("realtime://started", info.clone());
    let session = RealtimeSession {
        stop_flag,
        stop_tx: h_stop_tx,
        flow,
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
    // Los underruns se cuentan como episodios (racha de callback sin datos), no como
    // muestras, para que el diagnostico no infle el contador con un solo corte.
    let mut underrun_active = false;
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let started_now = started.load(Ordering::Relaxed);
                let mut under_this_callback = false;
                for frame in data.chunks_mut(channels.max(1)) {
                    let sample = match consumer.pop() {
                        Ok(v) => v,
                        Err(_) => {
                            if started_now {
                                under_this_callback = true;
                            }
                            0.0
                        }
                    };
                    let out = T::from_sample(sample);
                    for slot in frame.iter_mut() {
                        *slot = out;
                    }
                }
                if started_now {
                    if under_this_callback {
                        if !underrun_active {
                            underrun_active = true;
                            stats.underruns.fetch_add(1, Ordering::Relaxed);
                        }
                    } else if !data.is_empty() {
                        underrun_active = false;
                    }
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
    // 1) Pedir al worker que termine y despertar hilos. El hilo escritor envia el
    // comando `stop` (unico dueno del socket de escritura) al despertarse.
    session.stop_flag.store(true, Ordering::SeqCst);
    session.flow.begin_stop();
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
    // esperamos con un limite razonable antes de forzar la salida.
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

/// Copia los parametros de la sesion a los ajustes persistidos, conservando tanto los
/// valores manuales como las preferencias de modo automatico/manual y pitch.
pub fn apply_realtime_settings(
    settings: &mut crate::models::RealtimeSettings,
    params: &RealtimeParams,
) {
    settings.input_device = params.input_device.clone();
    settings.output_device = params.output_device.clone();
    settings.model_id = params.model_id.clone();
    settings.pitch = params.pitch;
    settings.index_rate = params.index_rate;
    settings.protect = params.protect;
    settings.rms_mix_rate = params.rms_mix_rate;
    settings.volume = params.volume;
    settings.block_ms = params.block_ms;
    settings.crossfade_ms = params.crossfade_ms;
    settings.extra_ms = params.extra_ms;
    settings.monitor = params.monitor;
    settings.auto_config = params.auto_config;
    settings.vad_enabled = params.vad_enabled;
    settings.pitch_auto = params.pitch_auto;
    settings.f0_method = params.f0_method.clone();
}

pub fn update_settings_from_session(
    state: &Arc<AppState>,
    params: &RealtimeParams,
) -> AppResult<()> {
    let mut settings = state.settings();
    apply_realtime_settings(&mut settings.realtime, params);
    state.save_settings(settings)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_control_limits_in_flight_and_keeps_only_latest_pending() {
        let flow = Arc::new(FlowControl::new());
        let stop = Arc::new(AtomicBool::new(false));

        let (seq1, replaced) = flow.submit(vec![1.0, 1.0]);
        assert_eq!(seq1, 1);
        assert!(!replaced);
        let first = flow.next_action(&stop);
        match first {
            FlowAction::Send(block) => {
                assert_eq!(block.seq, 1);
                assert_eq!(block.samples.len(), 2);
            }
            FlowAction::Stop => panic!("se esperaba envio del primer bloque"),
        }

        // Mientras el primero esta en vuelo, solo se conserva el ultimo capturado.
        let (seq2, replaced2) = flow.submit(vec![2.0]);
        assert_eq!(seq2, 2);
        assert!(!replaced2);
        let (seq3, replaced3) = flow.submit(vec![3.0]);
        assert_eq!(seq3, 3);
        assert!(
            replaced3,
            "el pendiente anterior debe descartarse como obsoleto"
        );

        let flow_thread = Arc::clone(&flow);
        let stop_thread = Arc::clone(&stop);
        let (tx, rx) = mpsc::channel::<u64>();
        let handle = std::thread::spawn(move || {
            if let FlowAction::Send(block) = flow_thread.next_action(&stop_thread) {
                let _ = tx.send(block.seq);
            }
        });
        // El escritor no puede adelantar otro bloque hasta recibir la salida del primero.
        assert!(rx.recv_timeout(Duration::from_millis(80)).is_err());

        match flow.on_output(1) {
            OutputSeqResult::Accepted(_) => {}
            OutputSeqResult::Duplicate => panic!("la secuencia 1 es nueva"),
        }
        // Salida duplicada/antigua: se rechaza y se cuenta aparte (no se reproduce dos veces).
        assert_eq!(flow.on_output(1), OutputSeqResult::Duplicate);
        // Al liberar el vuelo, el siguiente enviado es el ultimo capturado (seq 3), no seq 2.
        assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap(), 3);
        handle.join().unwrap();

        // Secuencias antiguas tambien se rechazan.
        assert_eq!(flow.on_output(2), OutputSeqResult::Duplicate);
        assert!(matches!(flow.on_output(3), OutputSeqResult::Accepted(_)));

        stop.store(true, Ordering::SeqCst);
        flow.begin_stop();
        assert!(matches!(flow.next_action(&stop), FlowAction::Stop));
    }

    #[test]
    fn flow_control_no_duplicate_replay_after_ack() {
        let flow = FlowControl::new();
        let stop = AtomicBool::new(false);
        flow.submit(vec![0.5]);
        let created = match flow.next_action(&stop) {
            FlowAction::Send(block) => block.created_at,
            FlowAction::Stop => panic!("no deberia detenerse"),
        };
        let accepted = match flow.on_output(1) {
            OutputSeqResult::Accepted(at) => at,
            OutputSeqResult::Duplicate => panic!("primera salida debe aceptarse"),
        };
        assert_eq!(accepted, created);
        for _ in 0..5 {
            assert_eq!(flow.on_output(1), OutputSeqResult::Duplicate);
        }
        // No hay nada mas pendiente ni en vuelo: el escritor espera hasta stop.
        let flow = Arc::new(flow);
        let flow2 = Arc::clone(&flow);
        let (tx, rx) = mpsc::channel();
        let stop2 = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop2);
        let h = std::thread::spawn(move || {
            let action = flow2.next_action(&stop_clone);
            let _ = tx.send(matches!(action, FlowAction::Stop));
        });
        assert!(rx.recv_timeout(Duration::from_millis(80)).is_err());
        stop2.store(true, Ordering::SeqCst);
        flow.begin_stop();
        assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap(), true);
        h.join().unwrap();
    }

    #[test]
    fn feedback_accumulates_and_is_taken_once() {
        let flow = FlowControl::new();
        flow.push_feedback(1, 0);
        flow.push_feedback(2, 3);
        assert_eq!(flow.take_feedback(), Some((3, 3)));
        assert_eq!(flow.take_feedback(), None);
        flow.push_feedback(0, 0);
        assert_eq!(flow.take_feedback(), None);
    }

    #[test]
    fn latency_and_playback_buffer_policies_are_exact() {
        assert!((measured_latency_ms(120.5, 30.0, 400.0) - 550.5).abs() < 1e-9);
        assert!((measured_latency_ms(-10.0, -5.0, -1.0) - 0.0).abs() < 1e-9);

        let sr = 48000u32;
        let capacity = sr as usize * 6;
        let block_2s = sr as usize * 2;
        // Ring vacio: cabe un bloque de 2000 ms completo.
        assert!(playback_block_fits(
            capacity, capacity, block_2s, sr, 4000.0
        ));
        // Con 2.5 s ya encolados, un bloque de 2 s superaria 4 s -> se descarta entero.
        let occupied = (sr as f64 * 2.5) as usize;
        assert!(!playback_block_fits(
            capacity - occupied,
            capacity,
            block_2s,
            sr,
            4000.0
        ));
        // Sin espacio libre suficiente para el bloque completo tampoco se parte el bloque.
        assert!(!playback_block_fits(1000, capacity, block_2s, sr, 4000.0));
        // Bloque vacio no requiere espacio.
        assert!(playback_block_fits(0, capacity, 0, sr, 4000.0));
    }

    #[test]
    fn realtime_settings_default_compat_and_mode_persistence() {
        // JSON antiguo sin los campos nuevos: los defaults deben ser compatibles.
        let legacy: crate::models::RealtimeSettings = serde_json::from_str(
            r#"{"pitch": -3, "blockMs": 400, "crossfadeMs": 60, "extraMs": 700}"#,
        )
        .unwrap();
        assert_eq!(legacy.pitch, -3);
        assert_eq!(legacy.block_ms, 400);
        assert_eq!(legacy.crossfade_ms, 60);
        assert_eq!(legacy.extra_ms, 700);
        assert!(legacy.auto_config);
        assert!(legacy.vad_enabled);
        assert!(!legacy.pitch_auto);
        assert_eq!(legacy.f0_method, "auto");

        let legacy_params: RealtimeParams =
            serde_json::from_str(r#"{"modelId":"m1","blockMs":400}"#).unwrap();
        assert_eq!(legacy_params.model_id, "m1");
        assert!(legacy_params.auto_config);
        assert!(legacy_params.vad_enabled);
        assert!(!legacy_params.pitch_auto);
        assert_eq!(legacy_params.f0_method, "auto");

        // El usuario fija valores manuales y desactiva el modo automatico.
        let mut stored = legacy.clone();
        let manual = RealtimeParams {
            input_device: "mic".into(),
            output_device: "spk".into(),
            model_id: "m1".into(),
            pitch: -5,
            index_rate: 0.4,
            protect: 0.25,
            volume: 0.9,
            block_ms: 600,
            crossfade_ms: 80,
            extra_ms: 900,
            monitor: true,
            record: false,
            auto_config: false,
            vad_enabled: false,
            pitch_auto: true,
            f0_method: "astraf0".into(),
            ..RealtimeParams::default()
        };
        apply_realtime_settings(&mut stored, &manual);
        assert!(!stored.auto_config);
        assert!(!stored.vad_enabled);
        assert!(stored.pitch_auto);
        assert_eq!(stored.f0_method, "astraf0");
        assert_eq!(stored.block_ms, 600);
        assert_eq!(stored.extra_ms, 900);
        assert_eq!(stored.crossfade_ms, 80);
        assert_eq!(stored.pitch, -5);
        assert_eq!(stored.input_device, "mic");

        // Serializar y restaurar conserva modo, pitch y controles manuales.
        let json = serde_json::to_string(&stored).unwrap();
        let restored: crate::models::RealtimeSettings = serde_json::from_str(&json).unwrap();
        assert!(!restored.auto_config);
        assert_eq!(restored.pitch_auto, true);
        assert_eq!(restored.f0_method, "astraf0");
        assert_eq!(restored.block_ms, 600);
        assert_eq!(restored.pitch, -5);

        // Volver al modo automatico no borra los valores manuales guardados:
        // el worker elige su configuracion inicial y los controles manuales siguen
        // disponibles al regresar a Manual.
        let back_to_auto = RealtimeParams {
            auto_config: true,
            ..manual.clone()
        };
        apply_realtime_settings(&mut stored, &back_to_auto);
        assert!(stored.auto_config);
        assert_eq!(stored.block_ms, 600);
        assert_eq!(stored.crossfade_ms, 80);
        assert_eq!(stored.extra_ms, 900);
        // Desactivar la recomendacion automatica de pitch conserva el semitono manual.
        let mut manual_pitch = back_to_auto;
        manual_pitch.pitch_auto = false;
        manual_pitch.pitch = 7;
        apply_realtime_settings(&mut stored, &manual_pitch);
        assert!(!stored.pitch_auto);
        assert_eq!(stored.pitch, 7);
    }
}
