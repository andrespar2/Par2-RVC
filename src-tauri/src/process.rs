//! Gestor centralizado de procesos secundarios.
//!
//! Registra cada proceso lanzado por la aplicación (nombre, función, PID, estado,
//! fechas, código de salida y error), aplica tiempos de espera, captura stdout/stderr
//! y termina árboles de procesos sin invocar `taskkill.exe` ni intérpretes de comandos.

use crate::error::{AppError, AppResult};
use chrono::{SecondsFormat, Utc};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessesToUpdate, System};

const MAX_RECORDS: usize = 120;
const POLL_INTERVAL: Duration = Duration::from_millis(25);

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProcessRecord {
    pub id: String,
    pub name: String,
    pub purpose: String,
    /// pending | starting | running | paused | finishing | finished | error
    pub state: String,
    pub pid: Option<u32>,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
}

#[derive(Debug, Default)]
pub struct ProcessOutput {
    pub success: bool,
    pub status_code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
    pub duration_ms: u64,
}

struct Inner {
    records: VecDeque<ProcessRecord>,
    seq: AtomicU64,
}

pub struct ProcessManager {
    inner: Mutex<Inner>,
}

static MANAGER: OnceLock<ProcessManager> = OnceLock::new();

pub fn manager() -> &'static ProcessManager {
    MANAGER.get_or_init(ProcessManager::new)
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

impl ProcessManager {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                records: VecDeque::new(),
                seq: AtomicU64::new(1),
            }),
        }
    }

    fn push_record(
        &self,
        name: &str,
        purpose: &str,
        pid: Option<u32>,
        state: &str,
        error: Option<String>,
    ) -> String {
        let mut inner = self.inner.lock();
        let seq = inner.seq.fetch_add(1, Ordering::Relaxed);
        let id = format!("p{seq}");
        while inner.records.len() >= MAX_RECORDS {
            // No descartar procesos aún activos: se eliminan primero los finalizados más antiguos.
            if let Some(pos) = inner
                .records
                .iter()
                .position(|r| r.state == "finished" || r.state == "error")
            {
                inner.records.remove(pos);
            } else {
                break;
            }
        }
        inner.records.push_back(ProcessRecord {
            id: id.clone(),
            name: name.to_string(),
            purpose: purpose.to_string(),
            state: state.to_string(),
            pid,
            started_at: now_iso(),
            finished_at: if state == "error" {
                Some(now_iso())
            } else {
                None
            },
            exit_code: None,
            error,
        });
        id
    }

    pub fn register_failure(&self, name: &str, purpose: &str, error: &str) -> String {
        self.push_record(name, purpose, None, "error", Some(error.to_string()))
    }

    pub fn register_pid(&self, name: &str, purpose: &str, pid: u32) -> String {
        self.push_record(name, purpose, Some(pid), "running", None)
    }

    pub fn set_state(&self, id: &str, state: &str) {
        let mut inner = self.inner.lock();
        if let Some(rec) = inner.records.iter_mut().rev().find(|r| r.id == id) {
            rec.state = state.to_string();
            if state == "error" {
                rec.finished_at = Some(now_iso());
            }
        }
    }

    pub fn finish(&self, id: &str, exit_code: Option<i32>, error: Option<String>) {
        let mut inner = self.inner.lock();
        if let Some(rec) = inner.records.iter_mut().rev().find(|r| r.id == id) {
            let failed = error.is_some() || exit_code.map(|c| c != 0).unwrap_or(false);
            rec.state = if failed {
                "error".to_string()
            } else {
                "finished".to_string()
            };
            rec.exit_code = exit_code;
            rec.error = error;
            rec.finished_at = Some(now_iso());
        }
    }

    pub fn records(&self) -> Vec<ProcessRecord> {
        let inner = self.inner.lock();
        inner.records.iter().rev().cloned().collect()
    }

    pub fn active_count(&self) -> usize {
        let inner = self.inner.lock();
        inner
            .records
            .iter()
            .filter(|r| {
                matches!(
                    r.state.as_str(),
                    "pending" | "starting" | "running" | "paused" | "finishing"
                )
            })
            .count()
    }

    /// Lanza un proceso de larga duración con stdout/stderr configurados por el llamador.
    /// El llamador debe llamar a `finish_process` cuando termine.
    pub fn spawn_child(
        &self,
        name: &str,
        purpose: &str,
        cmd: &mut Command,
    ) -> std::io::Result<(String, Child)> {
        hide_console(cmd);
        let child = cmd.spawn()?;
        let id = self.register_pid(name, purpose, child.id());
        Ok((id, child))
    }

    /// Ejecuta un proceso con captura de salidas, timeout y registro central.
    /// Si `stdin_data` no es None se envía por stdin y se cierra.
    pub fn run_command(
        &self,
        name: &str,
        purpose: &str,
        cmd: &mut Command,
        stdin_data: Option<&[u8]>,
        timeout: Duration,
    ) -> std::io::Result<ProcessOutput> {
        hide_console(cmd);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        if stdin_data.is_some() {
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }
        let started = Instant::now();
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.register_failure(name, purpose, &format!("No se pudo iniciar: {e}"));
                return Err(e);
            }
        };
        let pid = child.id();
        let id = self.register_pid(name, purpose, pid);
        if let Some(data) = stdin_data {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(data);
                // stdin se cierra al salir del bloque
            }
        }
        // Drenar stdout/stderr en hilos para evitar bloqueos por buffer lleno.
        let mut out_pipe = child.stdout.take();
        let mut err_pipe = child.stderr.take();
        let out_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(p) = out_pipe.as_mut() {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        });
        let err_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(p) = err_pipe.as_mut() {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        });

        let mut timed_out = false;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {
                    if started.elapsed() >= timeout {
                        timed_out = true;
                        kill_tree(pid);
                        let _ = child.kill();
                        break child.wait().ok();
                    }
                    std::thread::sleep(POLL_INTERVAL);
                }
                Err(_) => {
                    kill_tree(pid);
                    let _ = child.kill();
                    break child.wait().ok();
                }
            }
        };
        let stdout = out_thread.join().unwrap_or_default();
        let stderr = err_thread.join().unwrap_or_default();
        let duration_ms = started.elapsed().as_millis() as u64;
        let status_code = status.as_ref().and_then(|s| s.code());
        let error = if timed_out {
            Some(format!(
                "Tiempo de espera agotado ({} s)",
                timeout.as_secs()
            ))
        } else if status.as_ref().map(|s| !s.success()).unwrap_or(true) {
            Some(format!("Codigo de salida: {}", status_code.unwrap_or(-1)))
        } else {
            None
        };
        self.finish(&id, status_code, error);
        Ok(ProcessOutput {
            success: !timed_out && status.map(|s| s.success()).unwrap_or(false),
            status_code,
            stdout,
            stderr,
            timed_out,
            duration_ms,
        })
    }

    /// Termina todos los procesos registrados que sigan activos (cierre ordenado de la app).
    pub fn shutdown_all(&self) {
        let pids: Vec<(String, u32)> = {
            let mut inner = self.inner.lock();
            let mut list = Vec::new();
            for rec in inner.records.iter_mut() {
                if matches!(
                    rec.state.as_str(),
                    "pending" | "starting" | "running" | "paused" | "finishing"
                ) {
                    if let Some(pid) = rec.pid {
                        list.push((rec.id.clone(), pid));
                    }
                    rec.state = "finishing".to_string();
                }
            }
            list
        };
        for (_, pid) in &pids {
            kill_tree(*pid);
        }
        std::thread::sleep(Duration::from_millis(120));
        let mut inner = self.inner.lock();
        for (id, _) in pids {
            if let Some(rec) = inner.records.iter_mut().find(|r| r.id == id) {
                rec.state = "finished".to_string();
                rec.error = Some("Finalizado al cerrar la aplicacion".to_string());
                rec.finished_at = Some(now_iso());
            }
        }
    }
}

#[cfg(windows)]
fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    // CREATE_NO_WINDOW: evita ventanas de consola para procesos de fondo.
    cmd.creation_flags(0x0800_0000);
}

#[cfg(not(windows))]
fn hide_console(_cmd: &mut Command) {}

pub fn finish_by_id(id: &str, exit_code: Option<i32>, error: Option<String>) {
    manager().finish(id, exit_code, error);
}

/// Lista todos los descendientes de `root` (incluido el propio `root`), de hijos a padres.
fn collect_tree(sys: &System, root: Pid) -> Vec<Pid> {
    let mut children: HashMap<Pid, Vec<Pid>> = HashMap::new();
    for (pid, process) in sys.processes() {
        if let Some(parent) = process.parent() {
            children.entry(parent).or_default().push(*pid);
        }
    }
    let mut ordered = Vec::new();
    fn visit(pid: Pid, children: &HashMap<Pid, Vec<Pid>>, out: &mut Vec<Pid>) {
        if let Some(kids) = children.get(&pid) {
            for kid in kids {
                visit(*kid, children, out);
            }
        }
        out.push(pid);
    }
    visit(root, &children, &mut ordered);
    ordered
}

/// Termina el árbol de procesos (hijos primero, luego el proceso raíz). No usa `taskkill`.
pub fn kill_tree(pid: u32) -> bool {
    let root = Pid::from_u32(pid);
    let mut sys = System::new_all();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let order = collect_tree(&sys, root);
    let mut killed_any = false;
    for p in order {
        if let Some(proc) = sys.process(p) {
            if p == Pid::from_u32(std::process::id()) {
                continue;
            }
            if proc.kill() {
                killed_any = true;
            }
        }
    }
    if !killed_any {
        // Segundo intento con refresco (el proceso pudo aparecer tarde).
        std::thread::sleep(Duration::from_millis(80));
        sys.refresh_processes(ProcessesToUpdate::All, true);
        for p in collect_tree(&sys, root) {
            if p == Pid::from_u32(std::process::id()) {
                continue;
            }
            if let Some(proc) = sys.process(p) {
                if proc.kill() {
                    killed_any = true;
                }
            }
        }
    }
    killed_any
}

pub fn kill_tree_checked(pid: u32) -> AppResult<bool> {
    Ok(kill_tree(pid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_command_captures_output_and_registers_process() {
        let mgr = ProcessManager::new();
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "echo hola-proceso"]);
        let out = mgr
            .run_command(
                "test-echo",
                "Prueba",
                &mut cmd,
                None,
                Duration::from_secs(10),
            )
            .unwrap();
        assert!(
            out.success,
            "stderr: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(String::from_utf8_lossy(&out.stdout).contains("hola-proceso"));
        let recs = mgr.records();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].state, "finished");
        assert!(recs[0].exit_code == Some(0));
    }

    #[test]
    fn timeout_kills_process_and_marks_error() {
        let mgr = ProcessManager::new();
        let mut cmd = Command::new("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Start-Sleep -Seconds 30",
        ]);
        let started = Instant::now();
        let out = mgr
            .run_command(
                "test-timeout",
                "Prueba de timeout",
                &mut cmd,
                None,
                Duration::from_millis(700),
            )
            .unwrap();
        assert!(out.timed_out);
        assert!(!out.success);
        assert!(started.elapsed() < Duration::from_secs(8));
        assert_eq!(mgr.records()[0].state, "error");
    }
}
