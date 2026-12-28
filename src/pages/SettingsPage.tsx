import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  Cpu,
  Database,
  FolderOpen,
  GraduationCap,
  HardDrive,
  Info,
  RefreshCw,
  Save,
  Settings as SettingsIcon,
  ShieldCheck,
  Speech,
  XCircle,
} from "lucide-react";
import * as api from "../api";
import { useApp } from "../state/AppContext";
import type { Settings, TrainingDefaults } from "../types";
import { Alert, Badge, ConfirmDialog, LoadingBlock, SliderField, Toggle } from "../components/ui";
import { formatBytes, formatDateTime } from "../utils";
import { hasCuda, inferenceDeviceText, probeLoaded, probeReady, probeSummary } from "../engineStatus";

export function SettingsPage() {
  const { settings, system, engineProbe, saveSettingsFull, reloadSettings, refreshSystem, refreshProbe, toast, openAdmin } = useApp();
  const versionClicks = useRef<{ count: number; last: number }>({ count: 0, last: 0 });
  const onVersionClick = () => {
    const now = Date.now();
    const state = versionClicks.current;
    if (now - state.last > 1500) state.count = 0;
    state.count += 1;
    state.last = now;
    // Acceso discreto al panel de administración: triple clic en la versión (Acerca de).
    if (state.count >= 3) {
      state.count = 0;
      openAdmin();
    }
  };
  const [form, setForm] = useState<Settings | null>(settings);
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  const [newStorage, setNewStorage] = useState<string | null>(null);
  const [confirmStorage, setConfirmStorage] = useState(false);
  const [migrating, setMigrating] = useState(false);
  const [migrateError, setMigrateError] = useState<string | null>(null);

  useEffect(() => {
    if (!dirty) setForm(settings);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settings]);

  const updateTraining = <K extends keyof TrainingDefaults>(key: K, value: TrainingDefaults[K]) => {
    setForm((prev) => (prev ? { ...prev, training: { ...prev.training, [key]: value } } : prev));
    setDirty(true);
  };
  const updateTts = (patch: Partial<Settings["tts"]>) => {
    setForm((prev) => (prev ? { ...prev, tts: { ...prev.tts, ...patch } } : prev));
    setDirty(true);
  };
  const updateEngineMode = (mode: string) => {
    setForm((prev) => (prev ? { ...prev, engineMode: mode } : prev));
    setDirty(true);
  };

  const save = async () => {
    if (!form) return;
    setSaving(true);
    try {
      const saved = await saveSettingsFull(form);
      if (saved) {
        setForm(saved);
        setDirty(false);
        toast("success", "Configuración guardada", "Los cambios se aplicaron y persistieron automáticamente.");
        void refreshSystem(true);
      }
    } finally {
      setSaving(false);
    }
  };

  const chooseStorage = async () => {
    const folder = await api.pickFolder("Seleccionar nueva carpeta principal de almacenamiento");
    if (!folder) return;
    setMigrateError(null);
    setNewStorage(folder);
    setConfirmStorage(true);
  };

  const migrateStorage = async () => {
    if (!newStorage) return;
    setMigrating(true);
    setMigrateError(null);
    try {
      const saved = await api.changeStorageRoot(newStorage);
      setForm(saved);
      setDirty(false);
      await reloadSettings();
      await refreshSystem(true);
      setConfirmStorage(false);
      setNewStorage(null);
      toast("success", "Almacenamiento migrado", `Los datos se copiaron a ${saved.storageRoot}. La carpeta anterior se conserva como respaldo.`);
    } catch (e) {
      const msg = api.errorMessage(e);
      setMigrateError(msg);
      toast("error", "No se pudo cambiar el almacenamiento", msg);
    } finally {
      setMigrating(false);
    }
  };

  const openStorage = async (sub?: string) => {
    if (!settings) return;
    const target = sub ? `${settings.storageRoot}\\${sub}` : settings.storageRoot;
    try {
      await api.openFolder(target);
    } catch {
      toast("warning", "No se pudo abrir la carpeta", target);
    }
  };

  const probe = engineProbe;
  const loaded = probeLoaded(probe);
  const ready = probeReady(probe);
  const summary = probeSummary(probe);
  const cuda = hasCuda(probe);
  const dml = probe?.directml_available === true;
  const engines = [
    { id: "sapi", name: "Windows SAPI" },
    { id: "piper", name: "Piper (neuronal local)" },
  ];
  const missing = probe?.missing_assets ?? [];

  const checklist = useMemo(() => {
    if (!loaded) return [];
    return [
      { label: "Runtime Python", ok: !!probe?.python, detail: probe?.python ?? "No detectado" },
      { label: "Código de RVC", ok: probe?.rvc_present === true, detail: probe?.rvc_present ? "engines/rvc presente" : "No encontrado" },
      { label: "PyTorch", ok: !!probe?.torch, detail: probe?.torch ?? "No importable" },
      { label: "Assets de inferencia/entrenamiento", ok: !missing.some((m) => m.startsWith("assets")), detail: missing.filter((m) => m.startsWith("assets")).length ? `Faltan: ${missing.filter((m) => m.startsWith("assets")).join(", ")}` : "HuBERT, AstraF0, pesos y mute presentes" },
      { label: "ffmpeg / ffprobe", ok: !!probe?.ffmpeg && !!probe?.ffprobe, detail: probe?.ffmpeg && probe?.ffprobe ? "Incluidos en el motor" : "Faltan binarios" },
      { label: "CUDA (NVIDIA)", ok: cuda, detail: cuda ? `${probe?.cuda_devices?.length ?? 0} GPU(s) CUDA` : "No disponible en este equipo/motor", optional: true },
      { label: "DirectML (DirectX 12)", ok: dml, detail: dml ? probe?.directml_device_name ?? "Disponible" : probe?.directml_error ?? "No disponible", optional: true },
    ];
  }, [loaded, probe, cuda, dml, missing]);

  if (!form) {
    return <div className="page"><div className="card card-pad"><LoadingBlock label="Cargando configuración…" /></div></div>;
  }

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <div className="eyebrow">Sistema</div>
          <h1 className="page-title">Configuración</h1>
          <p className="page-subtitle">Almacenamiento, motor de IA, valores predeterminados de entrenamiento y TTS, y uso responsable. Los ajustes se guardan en SQLite; la carpeta de almacenamiento se puede migrar.</p>
        </div>
        <div className="page-actions">
          {dirty && <Badge tone="warning">Cambios sin guardar</Badge>}
          <button className="btn btn-primary" onClick={() => void save()} disabled={!dirty || saving}>{saving ? <RefreshCw size={15} className="spin" /> : <Save size={15} />} Guardar configuración</button>
        </div>
      </div>

      <div className="grid" style={{ gridTemplateColumns: "minmax(0, 1fr) minmax(0, 1fr)" }}>
        <div className="flex-col gap-16">
          {/* Almacenamiento */}
          <div className="card card-pad">
            <div className="card-header">
              <div>
                <h3 className="card-title"><HardDrive size={16} /> Carpeta principal de almacenamiento</h3>
                <div className="card-subtitle">Modelos, datasets, grabaciones, TTS, entrenamientos, base de datos, copias y logs.</div>
              </div>
              <button className="btn btn-sm" onClick={() => void refreshSystem(true)}><RefreshCw size={14} /> Actualizar</button>
            </div>
            <div className="card-inset">
              <div className="xsmall faint mb-4">RUTA ACTUAL</div>
              <div className="mono break selectable" style={{ color: "var(--text-soft)" }}>{settings?.storageRoot ?? form.storageRoot}</div>
              {system && (
                <div className="row wrap gap-8 mt-10">
                  <Badge tone="neutral">{system.counts.models} modelo(s)</Badge>
                  <Badge tone="neutral">{system.counts.recordings} grabación(es)</Badge>
                  <Badge tone="neutral">{system.counts.datasets} dataset(s)</Badge>
                  <Badge tone="neutral">{system.counts.ttsItems} elemento(s) TTS</Badge>
                </div>
              )}
            </div>
            <div className="row wrap gap-8 mt-12">
              <button className="btn" onClick={() => void chooseStorage()} disabled={migrating}><FolderOpen size={15} /> Cambiar carpeta…</button>
              <button className="btn" onClick={() => void openStorage()}><FolderOpen size={15} /> Abrir carpeta</button>
              <button className="btn btn-ghost" onClick={() => void openStorage("backups")}><Database size={15} /> Copias de seguridad</button>
            </div>
            <div className="field-hint mt-10">
              Al cambiar la carpeta se copian todos los datos (incluida la base de datos con checkpoint WAL) a la nueva ubicación y se conserva la anterior como respaldo. No puede estar dentro de la carpeta actual. Requiere detener el tiempo real y los entrenamientos. Estructura: <span className="mono">models/</span>, <span className="mono">datasets/</span>, <span className="mono">recordings/</span>, <span className="mono">outputs/</span>, <span className="mono">tts/</span>, <span className="mono">training/</span>, <span className="mono">avatars/</span>, <span className="mono">backups/</span>, <span className="mono">logs/</span>, <span className="mono">tmp/</span>, <span className="mono">par2rvc.db</span>.
            </div>
          </div>

          {/* Motor */}
          <div className="card card-pad">
            <div className="card-header">
              <div>
                <h3 className="card-title"><Cpu size={16} /> Motor de IA (RVC + TTS)</h3>
                <div className="card-subtitle">Runtime Python 3.12 aislado con RVC WebUI, PyTorch, AstraF0, HuBERT, FAISS y Piper.</div>
              </div>
              <Badge tone={summary.tone === "ok" ? "success" : summary.tone === "err" ? "danger" : "warning"} icon={summary.tone === "ok" ? <CheckCircle2 size={12} /> : summary.tone === "err" ? <XCircle size={12} /> : <RefreshCw size={12} className="spin" />}>{summary.label}</Badge>
            </div>

            {!loaded ? (
              <LoadingBlock label="Analizando el motor de IA… La sonda inicial no inicializa DirectML para arrancar más rápido." />
            ) : (
              <>
                <div className="form-grid mb-12">
                  <div className="field">
                    <label className="field-label">Modo de dispositivo para inferencia</label>
                    <select className="select" value={form.engineMode} onChange={(e) => updateEngineMode(e.target.value)}>
                      <option value="auto">Automático (CUDA si existe; si no, CPU)</option>
                      <option value="cpu">Forzar CPU (máxima compatibilidad)</option>
                      <option value="gpu">Forzar GPU (CUDA o DirectML experimental; error si no hay)</option>
                    </select>
                    <div className="field-hint">
                      Afecta a conversión de archivos, tiempo real y TTS+RVC. El modo Automático solo usa GPU con CUDA NVIDIA; si no hay, usa CPU. DirectML es experimental (algunas GPUs fallan en operaciones RVC) y solo se usa al forzar GPU. El entrenamiento usa GPU solo con CUDA NVIDIA; si no hay, usa CPU. {form.engineMode === "cpu" ? "En modo CPU se fuerza CPU aunque exista CUDA o DirectML." : ""}
                    </div>
                  </div>
                  <div className="field">
                    <label className="field-label">Dispositivo efectivo detectado</label>
                    <div className="card-inset" style={{ padding: "8px 11px" }}>
                      <div className="small bold soft">{inferenceDeviceText(probe)}</div>
                      <div className="xsmall faint mt-4">{hasCuda(probe) ? "Entrenamiento: GPU CUDA" : "Entrenamiento: CPU (fp32)"}</div>
                    </div>
                  </div>
                </div>

                <div className="kv-grid mb-12">
                  <div className="kv"><div className="kv-label">Python</div><div className="kv-value mono">{probe?.python ?? "—"}</div></div>
                  <div className="kv"><div className="kv-label">PyTorch</div><div className="kv-value mono">{probe?.torch ?? "—"}</div></div>
                  <div className="kv"><div className="kv-label">Precisión</div><div className="kv-value mono">{probe?.inference_precision ?? "—"}</div></div>
                  <div className="kv"><div className="kv-label">Motor</div><div className="kv-value mono break">{probe?.engine_dir ?? system?.engine.engineDir ?? "—"}</div></div>
                </div>

                {probe?.error && <Alert tone="danger" title="La sonda del motor reportó un error"><div className="break">{probe.error}</div></Alert>}
                {missing.length > 0 && (
                  <Alert tone="warning" title={`Faltan ${missing.length} recurso(s) del motor`}>
                    <div className="mono break">{missing.join(", ")}</div>
                    <div className="mt-8">Ejecuta <span className="code-block" style={{ display: "inline-block", padding: "1px 6px" }}>powershell -ExecutionPolicy Bypass -File scripts\setup_engine.ps1</span> desde la carpeta del proyecto, o usa el paquete portable completo con el motor incluido.</div>
                  </Alert>
                )}

                <div className="divider" />
                <div className="list-stack">
                  {checklist.map((item) => (
                    <div key={item.label} className="row-top gap-8">
                      {item.ok ? <CheckCircle2 size={16} color="#34d399" style={{ flexShrink: 0, marginTop: 2 }} /> : item.optional ? <Info size={16} color="#8b97ae" style={{ flexShrink: 0, marginTop: 2 }} /> : <XCircle size={16} color="#fb7185" style={{ flexShrink: 0, marginTop: 2 }} />}
                      <div className="min-w-0">
                        <div className="small soft bold">{item.label} {item.ok ? <span className="faint" style={{ fontWeight: 400 }}>· disponible</span> : item.optional ? <span className="faint" style={{ fontWeight: 400 }}>· no disponible (opcional)</span> : <span style={{ color: "#fda4af", fontWeight: 500 }}>· faltante</span>}</div>
                        <div className="xsmall faint break">{item.detail}</div>
                      </div>
                    </div>
                  ))}
                </div>
                {probe?.probe_stderr_tail && (
                  <details className="details mt-12">
                    <summary>Salida de diagnóstico del motor (stderr)</summary>
                    <pre className="code-block" style={{ maxHeight: 160, overflow: "auto", whiteSpace: "pre-wrap" }}>{probe.probe_stderr_tail}</pre>
                  </details>
                )}
                <div className="row wrap gap-8 mt-12">
                  <button className="btn btn-sm" onClick={() => void refreshProbe()}><RefreshCw size={14} /> Reanalizar motor</button>
                  <button className="btn btn-sm btn-ghost" onClick={() => void api.openFolder(system?.engine.engineDir ?? "")}><FolderOpen size={14} /> Abrir carpeta del motor</button>
                </div>
                <Alert tone="info" title="Sobre GPU y CUDA">
                  <div>El paquete portable incluye PyTorch CPU + DirectML. En modo <b>Automático</b> la inferencia usa CUDA si el motor la expone; si no, usa CPU. DirectML es experimental (en algunas GPUs integradas falla en operaciones del sintetizador) y solo se usa al elegir <b>Forzar GPU</b>. El entrenamiento usa GPU solo con CUDA NVIDIA; si no hay, usa CPU. Para NVIDIA CUDA necesitas instalar la variante CUDA del motor (ver <span className="mono">docs/INSTALACION.md</span>). La aplicación detecta CUDA automáticamente si el motor la expone y lo indica aquí; nunca simula GPU ni entrenamientos.</div>
                </Alert>
              </>
            )}
          </div>
        </div>

        <div className="flex-col gap-16">
          {/* Valores de entrenamiento */}
          <div className="card card-pad">
            <div className="card-header">
              <div>
                <h3 className="card-title"><GraduationCap size={16} /> Valores predeterminados de entrenamiento</h3>
                <div className="card-subtitle">Se usan como punto de partida en la página de Entrenamiento (puedes cambiarlos allí).</div>
              </div>
            </div>
            <div className="form-grid">
              <div className="field">
                <label className="field-label">Épocas</label>
                <input className="input" type="number" min={1} step={1} value={Number.isFinite(form.training.epochs) ? form.training.epochs : ""} onChange={(e) => updateTraining("epochs", e.target.value === "" ? NaN : Number(e.target.value))} />
                <div className="field-hint">Sin límite en la interfaz; el motor RVC admite hasta 1200 por ejecución.</div>
              </div>
              <div className="field">
                <label className="field-label">Tamaño de batch</label>
                <input className="input" type="number" min={1} max={64} step={1} value={form.training.batchSize} onChange={(e) => updateTraining("batchSize", Number(e.target.value) || 1)} />
              </div>
              <div className="field">
                <label className="field-label">Frecuencia de muestreo</label>
                <select className="select" value={form.training.sampleRate} onChange={(e) => updateTraining("sampleRate", Number(e.target.value))}>
                  <option value={40000}>40 kHz</option>
                  <option value={48000}>48 kHz</option>
                </select>
              </div>
              <div className="field">
                <label className="field-label">Dispositivo</label>
                <select className="select" value={form.training.device} onChange={(e) => updateTraining("device", e.target.value)}>
                  <option value="auto">Automático</option>
                  <option value="cpu">CPU</option>
                  <option value="gpu" disabled={loaded && !cuda}>GPU NVIDIA (CUDA){loaded && !cuda ? " — no disponible" : ""}</option>
                </select>
              </div>
              <div className="field">
                <label className="field-label">Guardar checkpoint cada N épocas</label>
                <input className="input" type="number" min={1} step={1} value={form.training.saveEvery} onChange={(e) => updateTraining("saveEvery", Number(e.target.value) || 1)} />
              </div>
              <div className="field">
                <label className="field-label">Procesos de preprocesado</label>
                <input className="input" type="number" min={1} max={8} step={1} value={form.training.numWorkers} onChange={(e) => updateTraining("numWorkers", Math.min(8, Math.max(1, Number(e.target.value) || 1)))} />
              </div>
              <SliderField label="Duración de segmento" value={Number.isFinite(form.training.segmentSeconds) ? form.training.segmentSeconds : 3.7} min={1} max={12} step={0.1} format={(v) => `${v.toFixed(1)} s`} onChange={(v) => updateTraining("segmentSeconds", v)} />
              <div className="field">
                <label className="field-label">Checkpoints</label>
                <div style={{ paddingTop: 6 }}><Toggle checked={form.training.keepLatest} onChange={(v) => updateTraining("keepLatest", v)} label="Conservar solo el último par G/D" /></div>
              </div>
            </div>
          </div>

          {/* TTS */}
          <div className="card card-pad">
            <div className="card-header">
              <div>
                <h3 className="card-title"><Speech size={16} /> Valores predeterminados de TTS</h3>
                <div className="card-subtitle">Motor y velocidad iniciales en la página Texto a voz.</div>
              </div>
            </div>
            <div className="form-grid">
              <div className="field">
                <label className="field-label">Motor TTS preferido</label>
                <select className="select" value={form.tts.engine} onChange={(e) => updateTts({ engine: e.target.value })}>
                  {engines.map((e) => <option key={e.id} value={e.id}>{e.name}</option>)}
                </select>
              </div>
              <div className="field">
                <label className="field-label">Idioma preferido</label>
                <select className="select" value={form.tts.language} onChange={(e) => updateTts({ language: e.target.value })}>
                  <option value="es">Español (es)</option>
                  <option value="en">English (en)</option>
                </select>
              </div>
              <SliderField label="Velocidad de habla" value={form.tts.rate} min={0.5} max={2.0} step={0.05} onChange={(v) => updateTts({ rate: v })} format={(v) => `${v.toFixed(2)}×`} />
            </div>
            <div className="field-hint mt-8">Los motores TTS disponibles y sus voces se detectan en la página Texto a voz: Windows SAPI (voces instaladas en Windows) y Piper (voces neuronales ONNX locales incluidas en el paquete del motor).</div>
          </div>

          {/* Información y uso responsable */}
          <div className="card card-pad">
            <div className="card-header">
              <div>
                <h3 className="card-title"><ShieldCheck size={16} /> Acerca de Par2 RVC</h3>
                <div className="card-subtitle">Información de versión, créditos y uso responsable</div>
              </div>
              <Badge tone="accent"><span onClick={onVersionClick} style={{ cursor: "default", userSelect: "none" }} title="Información de versión">v{system?.appVersion ?? "1.0.0-beta.2"}</span></Badge>
            </div>
            <div className="kv-grid mb-12">
              <div className="kv"><div className="kv-label">Desarrollado por</div><div className="kv-value">andrespar2</div></div>
              <div className="kv"><div className="kv-label">Versión</div><div className="kv-value mono">v{system?.appVersion ?? "1.0.0-beta.2"}</div></div>
              <div className="kv"><div className="kv-label">Sistema</div><div className="kv-value">{system ? `${system.osName} ${system.osVersion} · ${system.arch}` : "—"}</div></div>
              <div className="kv"><div className="kv-label">Hardware</div><div className="kv-value">{system ? `${system.cpuName} · ${system.cpuCores} hilos · ${formatBytes(system.ramTotalMb * 1024 * 1024)} RAM` : "—"}</div></div>
              <div className="kv"><div className="kv-label">Almacenamiento</div><div className="kv-value mono break">{settings?.storageRoot}</div></div>
              <div className="kv"><div className="kv-label">Copias de seguridad</div><div className="kv-value">Automáticas al iniciar · se conservan las 5 últimas en backups/</div></div>
              <div className="kv"><div className="kv-label">Licencia</div><div className="kv-value">MIT · RVC WebUI (MIT) · Piper (MIT) · ffmpeg (GPL/LGPL)</div></div>
              <div className="kv"><div className="kv-label">Fecha de consulta</div><div className="kv-value">{formatDateTime(new Date().toISOString())}</div></div>
            </div>
            <div className="small muted" style={{ fontWeight: 600 }}>Desarrollado por: andrespar2</div>
            <div className="flex-col gap-8 small muted mt-12">
              <div className="row-top"><CheckCircle2 size={15} color="#34d399" style={{ flexShrink: 0, marginTop: 1 }} /><span>Solicita confirmación de derechos y consentimiento antes de importar audios para entrenar.</span></div>
              <div className="row-top"><CheckCircle2 size={15} color="#34d399" style={{ flexShrink: 0, marginTop: 1 }} /><span>Los audios sintéticos o modificados se marcan como <b>IA</b> en la interfaz, en la base de datos y en los metadatos del archivo.</span></div>
              <div className="row-top"><CheckCircle2 size={15} color="#34d399" style={{ flexShrink: 0, marginTop: 1 }} /><span>No se incluyen funciones para suplantar identidad, engañar o cometer fraude. Usa las voces solo con autorización.</span></div>
              <div className="row-top"><CheckCircle2 size={15} color="#34d399" style={{ flexShrink: 0, marginTop: 1 }} /><span>Funciona completamente en local y sin conexión: la aplicación no sincroniza datos con GitHub ni con servicios externos.</span></div>
              <div className="row-top"><CheckCircle2 size={15} color="#34d399" style={{ flexShrink: 0, marginTop: 1 }} /><span>La activación temporal es offline (Argon2id + DPAPI + anclaje de tiempo); disuade la manipulación casual, pero no es una protección inviolable.</span></div>
            </div>
            <div className="divider" />
            <div className="row wrap gap-8">
              <button className="btn btn-sm" onClick={() => void openStorage("logs")}><FolderOpen size={14} /> Logs</button>
              <button className="btn btn-sm" onClick={() => void openStorage("backups")}><Database size={14} /> Backups</button>
            </div>
            <div className="mt-12 xsmall faint">
              Documentación incluida en el proyecto: <span className="mono">README.md</span>, <span className="mono">docs/INSTALACION.md</span>, <span className="mono">docs/ARQUITECTURA.md</span>, <span className="mono">docs/USO.md</span>, <span className="mono">docs/MICROFONO_VIRTUAL.md</span>, <span className="mono">docs/SOLUCION_PROBLEMAS.md</span> y <span className="mono">PROJECT_STATUS.md</span>.
            </div>
          </div>
        </div>
      </div>

      <ConfirmDialog
        open={confirmStorage}
        title="¿Migrar el almacenamiento a otra carpeta?"
        confirmLabel={migrating ? "Migrando…" : "Copiar datos y cambiar carpeta"}
        busy={migrating}
        onConfirm={() => void migrateStorage()}
        onCancel={() => { if (!migrating) { setConfirmStorage(false); setNewStorage(null); setMigrateError(null); } }}
      >
        <div className="flex-col gap-10">
          <div className="small muted">Se copiarán todos los datos (base de datos, modelos, datasets, grabaciones, TTS, entrenamientos, avatares y copias) a la nueva ubicación. La carpeta actual se conservará intacta como respaldo. En instalaciones grandes puede tardar varios minutos.</div>
          <div className="card-inset">
            <div className="xsmall faint">CARPETA ACTUAL</div>
            <div className="mono small break">{settings?.storageRoot}</div>
            <div className="xsmall faint mt-8">NUEVA CARPETA</div>
            <div className="mono small break" style={{ color: "#c4b5fd" }}>{newStorage}</div>
          </div>
          {migrateError && <Alert tone="danger" title="Error al migrar"><div className="break">{migrateError}</div></Alert>}
          <Alert tone="warning"><div>Asegúrate de que no haya entrenamientos ni sesiones de tiempo real activos. Si la migración falla, la aplicación seguirá usando la carpeta actual.</div></Alert>
        </div>
      </ConfirmDialog>
    </div>
  );
}
