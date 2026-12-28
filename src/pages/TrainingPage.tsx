import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  Cpu,
  Database,
  FileText,
  FolderOpen,
  GraduationCap,
  Info,
  Loader2,
  Pause,
  Play,
  RefreshCw,
  RotateCcw,
  Square,
  Trash2,
  Upload,
  XCircle,
} from "lucide-react";
import * as api from "../api";
import { useApp } from "../state/AppContext";
import { usePersistentState } from "../hooks/usePersistentState";
import type { Dataset, TrainingDefaults, TrainingJob } from "../types";
import { Alert, Badge, ConfirmDialog, EmptyState, LoadingBlock, ProgressBar, SliderField, Toggle } from "../components/ui";
import { cn, formatDateTime, formatDurationLong, formatEta, formatTime, safeJsonParse, stageLabel, statusLabel, statusTone, truncate } from "../utils";
import { hasCuda, probeLoaded } from "../engineStatus";

interface TrainingForm {
  characterId: string;
  characterName: string;
  description: string;
  epochs: number;
  batchSize: number;
  sampleRate: number;
  saveEvery: number;
  keepLatest: boolean;
  cacheGpu: boolean;
  device: string;
  segmentSeconds: number;
  numWorkers: number;
  gpuIndex: number;
}

const ACTIVE_STATUSES = ["preparing", "running", "paused", "cancelling", "exporting"];

/** El 100 % solo se muestra cuando el trabajo ha terminado de verdad (modelo exportado). */
function displayProgress(job: TrainingJob): number {
  const pct = Math.max(0, Math.min(100, (Number.isFinite(job.progress) ? job.progress : 0) * 100));
  if (ACTIVE_STATUSES.includes(job.status)) return Math.min(99, Math.floor(pct));
  return Math.round(pct);
}

function defaultForm(defaults: TrainingDefaults | undefined, _cuda: boolean): TrainingForm {
  return {
    characterId: "",
    characterName: defaults?.characterName ?? "",
    description: "",
    epochs: defaults?.epochs ?? 20,
    batchSize: defaults?.batchSize ?? 2,
    sampleRate: defaults?.sampleRate ?? 40000,
    saveEvery: defaults?.saveEvery ?? 5,
    keepLatest: defaults?.keepLatest ?? true,
    cacheGpu: defaults?.cacheGpu ?? false,
    device: defaults?.device ?? "auto",
    segmentSeconds: defaults?.segmentSeconds ?? 3.7,
    numWorkers: defaults?.numWorkers ?? 1,
    gpuIndex: defaults?.gpuIndex ?? 0,
  };
}

function LogConsole({ lines, live }: { lines: string[]; live?: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = ref.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [lines]);
  return (
    <div className="log-console" ref={ref}>
      {lines.length === 0 ? (
        <span className="faint">Sin registros todavía. El motor escribirá aquí cada etapa del entrenamiento.</span>
      ) : (
        lines.map((line, i) => {
          const lower = line.toLowerCase();
          const cls = lower.includes("error") || lower.includes("traceback") || lower.includes("fallo") ? "error" : lower.includes("warning") || lower.includes("warn") ? "warn" : "";
          return (
            <div key={i} className={`log-line ${cls}`}>
              <span>{line}</span>
            </div>
          );
        })
      )}
      {live && <div className="faint">▍</div>}
    </div>
  );
}

export function TrainingPage() {
  const { settings, engineProbe, characters, reloadCharacters, toast, navigate, refreshSystem } = useApp();
  const cuda = hasCuda(engineProbe);
  const probeIsLoaded = probeLoaded(engineProbe);
  const [datasets, setDatasets] = useState<Dataset[]>([]);
  const [jobs, setJobs] = useState<TrainingJob[]>([]);
  const [activeJobId, setActiveJobId] = useState<string | null>(null);
  const [maxEpochs, setMaxEpochs] = useState(1200);
  const [loading, setLoading] = useState(true);
  const [importing, setImporting] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const [consent, setConsent] = useState(false);
  const [datasetName, setDatasetName] = useState("");
  const [selectedDatasetId, setSelectedDatasetId] = useState("");
  const [logJobId, setLogJobId] = useState<string | null>(null);
  const [logs, setLogs] = useState<string[]>([]);
  const logJobRef = useRef<string | null>(null);
  const [confirm, setConfirm] = useState<{ type: "cancel" | "deleteDataset"; dataset?: Dataset } | null>(null);
  const [deleteDatasetFiles, setDeleteDatasetFiles] = useState(false);
  const [form, setForm] = usePersistentState<TrainingForm>("par2rvc.training.form.v2", () => defaultForm(settings?.training, cuda));

  useEffect(() => { logJobRef.current = logJobId; }, [logJobId]);

  const activeJob = useMemo(() => {
    if (activeJobId) {
      const found = jobs.find((j) => j.id === activeJobId);
      if (found) return found;
    }
    return jobs.find((j) => ACTIVE_STATUSES.includes(j.status)) ?? null;
  }, [jobs, activeJobId]);

  const selectedDataset = datasets.find((d) => d.id === selectedDatasetId) ?? null;
  const logJob = jobs.find((j) => j.id === logJobId) ?? null;

  const loadLog = useCallback(async (jobId: string | null) => {
    if (!jobId) {
      setLogs([]);
      return;
    }
    try {
      const lines = await api.getTrainingLog(jobId, 500);
      setLogs(lines);
    } catch {
      setLogs([]);
    }
  }, []);

  const refreshJobs = useCallback(async (preferLogJob?: string | null) => {
    try {
      const st = await api.getTrainingState();
      setJobs(st.jobs);
      setActiveJobId(st.activeJobId);
      setMaxEpochs(st.maxEpochs);
      const target = preferLogJob ?? st.activeJobId ?? st.jobs.find((j) => ["failed", "cancelled", "interrupted", "completed"].includes(j.status))?.id ?? st.jobs[0]?.id ?? null;
      if (target) {
        setLogJobId((prev) => prev ?? target);
      }
    } catch (e) {
      toast("error", "No se pudo cargar el estado de entrenamiento", api.errorMessage(e));
    }
  }, [toast]);

  const refreshDatasets = useCallback(async (selectId?: string) => {
    try {
      const list = await api.listDatasets();
      setDatasets(list);
      setSelectedDatasetId((prev) => {
        if (selectId) return selectId;
        if (prev && list.some((d) => d.id === prev)) return prev;
        return list[0]?.id ?? "";
      });
    } catch (e) {
      toast("error", "No se pudieron cargar los datasets", api.errorMessage(e));
    }
  }, [toast]);

  useEffect(() => {
    setLoading(true);
    Promise.all([refreshDatasets(), refreshJobs()])
      .catch(() => undefined)
      .finally(() => setLoading(false));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (logJobId) void loadLog(logJobId);
  }, [logJobId, loadLog]);

  useEffect(() => {
    let alive = true;
    const unlisteners: Array<() => void> = [];
    const register = async () => {
      const u1 = await api.listenEvent<{ job: TrainingJob }>("training://progress", (payload) => {
        if (!alive || !payload?.job) return;
        const job = payload.job;
        setJobs((prev) => {
          const idx = prev.findIndex((j) => j.id === job.id);
          if (idx === -1) return [job, ...prev];
          const copy = prev.slice();
          copy[idx] = job;
          return copy;
        });
        if (ACTIVE_STATUSES.includes(job.status)) {
          setActiveJobId((prev) => prev ?? job.id);
        }
      });
      const u2 = await api.listenEvent<{ jobId: string; stage: string; level: string; message: string; createdAt: string }>("training://log", (payload) => {
        if (!alive || !payload) return;
        if (payload.jobId !== logJobRef.current) return;
        const line = `[${formatTime(payload.createdAt)}][${payload.stage}] ${payload.message}`;
        setLogs((prev) => [...prev.slice(-599), line]);
      });
      const u3 = await api.listenEvent<{ jobId: string; status: string; modelId?: string; error?: string | null }>("training://completed", (payload) => {
        if (!alive || !payload) return;
        setActiveJobId((prev) => (prev === payload.jobId ? null : prev));
        setLogJobId(payload.jobId);
        void refreshJobs(payload.jobId);
        void loadLog(payload.jobId);
        void reloadCharacters();
        void refreshSystem(true);
        if (payload.status === "completed") {
          toast("success", "Entrenamiento completado", "El modelo se exportó y ya está activo en la biblioteca.");
        } else if (payload.status === "cancelled") {
          toast("warning", "Entrenamiento cancelado", "Los checkpoints y el trabajo local se conservan para reanudar.");
        } else if (payload.status === "failed") {
          toast("error", "El entrenamiento falló", payload.error ?? "Revisa el registro del entrenamiento.");
        }
      });
      if (alive) unlisteners.push(u1, u2, u3);
      else { u1(); u2(); u3(); }
    };
    void register().catch(() => undefined);
    return () => {
      alive = false;
      unlisteners.forEach((u) => u());
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Refrescar trabajos al montar la página (por si el entrenamiento terminó mientras no estábamos).
  useEffect(() => {
    void refreshJobs();
    const t = window.setInterval(() => {
      if (document.visibilityState === "visible") void refreshJobs();
    }, 15000);
    return () => window.clearInterval(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const updateForm = <K extends keyof TrainingForm>(key: K, value: TrainingForm[K]) => {
    setForm((prev) => ({ ...prev, [key]: value }));
  };

  const selectCharacter = (id: string) => {
    if (!id) {
      updateForm("characterId", "");
      return;
    }
    const ch = characters.find((c) => c.id === id);
    if (ch) {
      setForm((prev) => ({ ...prev, characterId: ch.id, characterName: ch.name, description: ch.description }));
    }
  };

  const importFiles = async (mode: "files" | "folder") => {
    if (!consent) {
      toast("warning", "Confirmación requerida", "Marca la casilla de derechos y consentimiento antes de importar audios.");
      return;
    }
    let files: string[] = [];
    if (mode === "files") {
      files = await api.pickAudioFiles();
    } else {
      const folder = await api.pickFolder("Seleccionar carpeta con audios");
      if (folder) {
        try {
          files = await api.scanAudioFolder(folder);
        } catch (e) {
          toast("error", "No se pudo leer la carpeta", api.errorMessage(e));
          return;
        }
        if (files.length === 0) {
          toast("warning", "Carpeta sin audios", "No se encontraron archivos de audio compatibles en esa carpeta.");
          return;
        }
      }
    }
    if (files.length === 0) return;
    setImporting(`Normalizando ${files.length} audio(s) y preparando el dataset…`);
    try {
      const ds = await api.importDatasetFiles(datasetName, files, consent);
      await refreshDatasets(ds.id);
      setDatasetName("");
      toast(
        ds.rejected.length > 0 ? "warning" : "success",
        "Dataset preparado",
        `${ds.audioCount} audio(s) aceptados (${formatDurationLong(ds.totalDuration)})${ds.rejected.length ? `, ${ds.rejected.length} rechazado(s)` : ""}.`,
      );
    } catch (e) {
      toast("error", "No se pudo importar el dataset", api.errorMessage(e));
    } finally {
      setImporting(null);
    }
  };

  const startTraining = async () => {
    if (!selectedDataset) {
      toast("warning", "Selecciona un dataset", "Importa o elige un dataset preparado antes de entrenar.");
      return;
    }
    if (!form.characterName.trim()) {
      toast("warning", "Falta el nombre del personaje", "Escribe un nombre para el personaje o modelo a entrenar.");
      return;
    }
    if (!Number.isFinite(form.epochs) || form.epochs < 1) {
      toast("warning", "Épocas no válidas", "Indica al menos 1 época.");
      return;
    }
    if (form.epochs > maxEpochs) {
      toast("warning", "Demasiadas épocas para el motor", `El motor RVC admite hasta ${maxEpochs} épocas por ejecución.`);
      return;
    }
    if (form.saveEvery < 1 || form.saveEvery > form.epochs) {
      toast("warning", "Frecuencia de guardado no válida", "Debe estar entre 1 y el total de épocas.");
      return;
    }
    setStarting(true);
    try {
      const job = await api.startTrainingJob({
        characterId: form.characterId || null,
        characterName: form.characterName.trim(),
        description: form.description.trim() || null,
        datasetId: selectedDataset.id,
        epochs: Math.round(form.epochs),
        batchSize: Math.round(form.batchSize),
        sampleRate: form.sampleRate,
        saveEvery: Math.round(form.saveEvery),
        keepLatest: form.keepLatest,
        cacheGpu: form.cacheGpu && cuda,
        device: form.device,
        segmentSeconds: form.segmentSeconds,
        numWorkers: Math.round(form.numWorkers),
        gpuIndex: Math.round(form.gpuIndex),
      });
      setActiveJobId(job.id);
      setLogJobId(job.id);
      setLogs([]);
      await refreshJobs(job.id);
      void reloadCharacters();
      toast("info", "Entrenamiento iniciado", `${job.name} · ${job.totalEpochs} épocas · ${form.sampleRate === 48000 ? "48 kHz" : "40 kHz"}. Puedes seguir usando otras secciones.`);
    } catch (e) {
      toast("error", "No se pudo iniciar el entrenamiento", api.errorMessage(e));
    } finally {
      setStarting(false);
    }
  };

  const control = async (command: "pause" | "resume" | "cancel") => {
    if (!activeJob) return;
    try {
      await api.trainingControl(activeJob.id, command);
      if (command === "cancel") toast("info", "Cancelación solicitada", "El motor cerrará el proceso de forma segura y conservará los checkpoints.");
      await refreshJobs(activeJob.id);
    } catch (e) {
      toast("error", "No se pudo enviar el control al entrenamiento", api.errorMessage(e));
    }
  };

  const resumeJob = async (jobId: string) => {
    try {
      const job = await api.resumeTrainingJob(jobId);
      setActiveJobId(job.id);
      setLogJobId(job.id);
      setLogs([]);
      await refreshJobs(job.id);
      toast("info", "Entrenamiento reanudado", "Se reutilizan los features y checkpoints existentes.");
    } catch (e) {
      toast("error", "No se pudo reanudar el entrenamiento", api.errorMessage(e));
    }
  };

  const deleteDataset = async () => {
    if (!confirm || confirm.type !== "deleteDataset" || !confirm.dataset) return;
    try {
      await api.deleteDataset(confirm.dataset.id, deleteDatasetFiles);
      toast("success", "Dataset eliminado", deleteDatasetFiles ? "Se eliminaron también sus archivos." : "Se conservaron los archivos.");
      setConfirm(null);
      await refreshDatasets();
    } catch (e) {
      toast("error", "No se pudo eliminar el dataset", api.errorMessage(e));
    }
  };

  const epochsError = !Number.isFinite(form.epochs) || form.epochs < 1 ? "Debe ser un entero mayor o igual que 1." : form.epochs > maxEpochs ? `El motor RVC admite como máximo ${maxEpochs} épocas por ejecución.` : "";
  const canStart = !starting && !activeJob && !!selectedDataset && !!form.characterName.trim() && !epochsError && form.saveEvery >= 1 && form.saveEvery <= form.epochs;

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <div className="eyebrow">Estudio · RVC v2</div>
          <h1 className="page-title">Entrenamiento de voces</h1>
          <p className="page-subtitle">Importa audios, prepara el dataset y entrena un modelo RVC real (AstraF0 + HuBERT + sintetizador + índice FAISS). Todo se guarda automáticamente.</p>
        </div>
        <div className="page-actions">
          <Badge tone={cuda ? "success" : "info"} icon={<Cpu size={12} />}>{cuda ? "GPU CUDA disponible" : "Entrenamiento en CPU"}</Badge>
          <button className="btn btn-sm" onClick={() => { void refreshDatasets(); void refreshJobs(); }}><RefreshCw size={14} /> Actualizar</button>
        </div>
      </div>

      {loading ? (
        <div className="card card-pad"><LoadingBlock label="Cargando datasets y entrenamientos…" /></div>
      ) : (
        <>
          {activeJob && (
            <div className="card card-pad mb-16" style={{ borderColor: "rgba(124,92,255,0.35)" }}>
              <div className="card-header">
                <div>
                  <h3 className="card-title"><GraduationCap size={16} /> {activeJob.name} <Badge tone={statusTone(activeJob.status)}>{statusLabel(activeJob.status)}</Badge></h3>
                  <div className="card-subtitle">{stageLabel(activeJob.stage)} · {activeJob.message || "Procesando…"}</div>
                </div>
                <div className="row gap-8">
                  {(activeJob.status === "running" || activeJob.status === "preparing" || activeJob.status === "exporting") && (
                    <button className="btn btn-sm" onClick={() => void control("pause")} disabled={activeJob.status === "exporting"}><Pause size={14} /> Pausar</button>
                  )}
                  {activeJob.status === "paused" && (
                    <button className="btn btn-sm btn-success" onClick={() => void control("resume")}><Play size={14} /> Reanudar</button>
                  )}
                  <button className="btn btn-sm btn-danger" onClick={() => setConfirm({ type: "cancel" })} disabled={activeJob.status === "cancelling"}><Square size={13} /> Cancelar</button>
                </div>
              </div>
              <div className="row-between mb-8">
                <div className="row gap-10">
                  <span className="stat-value" style={{ fontSize: 28 }}>{Math.min(99, Math.floor(Math.max(0, activeJob.progress) * 100))}%</span>
                  <div className="small muted">
                    Época <b className="mono" style={{ color: "var(--text)" }}>{activeJob.currentEpoch}</b> / {activeJob.totalEpochs}
                    <div>{stageLabel(activeJob.stage)}</div>
                  </div>
                </div>
                <div className="row gap-16 small muted">
                  <span className="row gap-6"><Clock size={14} /> Transcurrido: <b className="mono">{formatDurationLong(activeJob.elapsedSeconds)}</b></span>
                  <span>Restante estimado: <b className="mono">{formatEta(activeJob.etaSeconds)}</b></span>
                </div>
              </div>
              <ProgressBar value={Math.min(99, Math.max(0, activeJob.progress * 100))} animated={["running", "preparing", "exporting", "cancelling"].includes(activeJob.status)} size="lg" />
              {Array.isArray(activeJob.phases) && activeJob.phases.length > 0 && (
                <div className="phase-grid mt-16">
                  {activeJob.phases.map((phase) => {
                    const done = phase.status === "done";
                    const running = phase.status === "running";
                    const failed = phase.status === "error" || phase.status === "cancelled";
                    const frac = done ? 1 : Math.max(0, Math.min(1, Number.isFinite(phase.progress) ? phase.progress : 0));
                    return (
                      <div key={phase.id} className={cn("phase-item", done && "done", running && "active", failed && "failed")}>
                        <div className="phase-head">
                          <span className="phase-label">
                            {done ? <CheckCircle2 size={13} /> : running ? <Loader2 size={13} className="spin" /> : failed ? <XCircle size={13} /> : <span className="phase-dot" />}
                            {phase.label}
                          </span>
                          <span className="phase-pct">
                            {phase.status === "pending" ? "Pendiente" : phase.status === "cancelled" ? "Cancelada" : phase.status === "error" ? "Error" : `${Math.floor(frac * 100)}%`}
                          </span>
                        </div>
                        <div className="phase-bar"><span style={{ width: `${Math.round(frac * 100)}%` }} /></div>
                        {phase.detail && <div className="phase-detail">{phase.detail}</div>}
                      </div>
                    );
                  })}
                </div>
              )}
              <div className="grid gap-12 mt-16" style={{ gridTemplateColumns: "minmax(0, 0.95fr) minmax(0, 1.05fr)" }}>
                <div>
                  <div className="metric-grid mb-12">
                    {(["loss_disc", "loss_gen", "loss_fm", "loss_mel", "loss_kl"] as const).map((key) => (
                      <div className="metric" key={key}>
                        <div className="metric-label">{key.replace("loss_", "")}</div>
                        <div className="metric-value">{activeJob.losses && typeof activeJob.losses[key] === "number" ? activeJob.losses[key].toFixed(3) : "—"}</div>
                      </div>
                    ))}
                  </div>
                  <div className="kv-grid">
                    <div className="kv"><div className="kv-label">Experimento</div><div className="kv-value mono">{activeJob.expName}</div></div>
                    <div className="kv"><div className="kv-label">Iniciado</div><div className="kv-value">{formatDateTime(activeJob.startedAt ?? activeJob.createdAt)}</div></div>
                    <div className="kv"><div className="kv-label">Dispositivo</div><div className="kv-value">{String((activeJob.params as { input?: { device?: string } })?.input?.device ?? "auto")}</div></div>
                  </div>
                  {activeJob.status === "paused" && (
                    <div className="alert alert-warning mt-12"><AlertTriangle size={17} /><div>Entrenamiento pausado por el usuario. Los tensores del proceso están suspendidos; pulsa <b>Reanudar</b> para continuar.</div></div>
                  )}
                  {activeJob.status === "cancelling" && (
                    <div className="alert alert-warning mt-12"><Loader2 size={17} className="spin" /><div>Cancelando de forma segura…</div></div>
                  )}
                  {activeJob.status === "failed" && activeJob.error && (
                    <div className="alert alert-danger mt-12"><XCircle size={17} /><div className="break">{activeJob.error}</div></div>
                  )}
                </div>
                <div>
                  <div className="row-between mb-8">
                    <span className="small soft bold row gap-6"><FileText size={14} /> Registro en vivo</span>
                    <button className="btn btn-xs btn-ghost" onClick={() => void loadLog(activeJob.id)}><RefreshCw size={12} /> Recargar</button>
                  </div>
                  <LogConsole lines={logs} live={["running", "preparing", "cancelling"].includes(activeJob.status)} />
                </div>
              </div>
            </div>
          )}

          <div className="grid" style={{ gridTemplateColumns: "minmax(0, 0.95fr) minmax(0, 1.05fr)" }}>
            <div className="flex-col gap-16">
              <div className="card card-pad">
                <div className="card-header">
                  <div>
                    <h3 className="card-title"><Database size={16} /> 1 · Dataset de audio</h3>
                    <div className="card-subtitle">WAV, MP3, FLAC, M4A, OGG… se normalizan a WAV mono 44.1 kHz con loudness -18 LUFS.</div>
                  </div>
                </div>
                <div className="field mb-12">
                  <label className="field-label">Nombre del dataset <span className="optional">opcional</span></label>
                  <input className="input" value={datasetName} onChange={(e) => setDatasetName(e.target.value)} placeholder="Ej.: Voz de Lucía — sesión 1" disabled={!!importing} />
                </div>
                <label className="checkbox mb-12">
                  <input type="checkbox" checked={consent} onChange={(e) => setConsent(e.target.checked)} disabled={!!importing} />
                  <span>Confirmo que tengo derechos y consentimiento para usar estas grabaciones y entrenar una voz con IA. Los audios se procesan solo en este equipo, sin conexión.</span>
                </label>
                <div className="row wrap gap-8">
                  <button className="btn btn-primary" onClick={() => void importFiles("files")} disabled={!consent || !!importing}>
                    {importing ? <Loader2 size={15} className="spin" /> : <Upload size={15} />} Importar archivos
                  </button>
                  <button className="btn" onClick={() => void importFiles("folder")} disabled={!consent || !!importing}>
                    <FolderOpen size={15} /> Importar carpeta
                  </button>
                </div>
                {importing && <div className="alert alert-info mt-12"><Loader2 size={17} className="spin" /><div>{importing}</div></div>}
                {!consent && <div className="field-hint mt-8">Marca la confirmación de derechos para habilitar la importación.</div>}

                <div className="divider" />
                <div className="row-between mb-8">
                  <span className="small soft bold">Datasets preparados ({datasets.length})</span>
                </div>
                {datasets.length === 0 ? (
                  <EmptyState icon={<Database size={20} />} title="Aún no hay datasets" text="Importa varios audios de una voz (mejor 3–10 minutos claros, sin música ni ruido) para empezar." />
                ) : (
                  <div className="list-stack" style={{ maxHeight: 260, overflowY: "auto", paddingRight: 2 }}>
                    {datasets.map((ds) => (
                      <div key={ds.id} className={`list-item clickable ${selectedDatasetId === ds.id ? "selected" : ""}`} onClick={() => setSelectedDatasetId(ds.id)}>
                        <div className="list-item-icon"><Database size={16} /></div>
                        <div className="list-item-main">
                          <div className="list-item-title">{ds.name}</div>
                          <div className="list-item-sub">{ds.audioCount} audios · {formatDurationLong(ds.totalDuration)} · 44.1 kHz normalizado · {formatDateTime(ds.createdAt)}{ds.rejected.length > 0 ? ` · ${ds.rejected.length} rechazado(s)` : ""}</div>
                        </div>
                        {selectedDatasetId === ds.id && <Badge tone="accent">Seleccionado</Badge>}
                      </div>
                    ))}
                  </div>
                )}

                {selectedDataset && (
                  <div className="card-inset mt-12">
                    <div className="row-between mb-8">
                      <div className="small bold soft truncate">{selectedDataset.name}</div>
                      <button className="btn btn-xs btn-danger" onClick={() => { setDeleteDatasetFiles(false); setConfirm({ type: "deleteDataset", dataset: selectedDataset }); }} disabled={!!activeJob}>
                        <Trash2 size={12} /> Eliminar dataset
                      </button>
                    </div>
                    <div className="kv-grid">
                      <div className="kv"><div className="kv-label">Audios aceptados</div><div className="kv-value">{selectedDataset.audioCount}</div></div>
                      <div className="kv"><div className="kv-label">Duración total</div><div className="kv-value">{formatDurationLong(selectedDataset.totalDuration)}</div></div>
                      <div className="kv"><div className="kv-label">Frecuencia</div><div className="kv-value">44.1 kHz · mono</div></div>
                      <div className="kv"><div className="kv-label">Derechos</div><div className="kv-value">{selectedDataset.consent ? "Confirmados" : "Sin confirmar"}</div></div>
                    </div>
                    {selectedDataset.rejected.length > 0 && (
                      <details className="details mt-8">
                        <summary><AlertTriangle size={14} color="#fbbf24" /> {selectedDataset.rejected.length} archivo(s) rechazado(s) — ver motivos</summary>
                        <div className="details-body list-stack">
                          {selectedDataset.rejected.map((r, i) => (
                            <div key={i} className="small"><b className="soft">{r.file.split(/[\\/]/).pop()}</b> <span className="muted">— {r.reason}</span></div>
                          ))}
                        </div>
                      </details>
                    )}
                    <div className="field-hint mt-8 break">Carpeta: <span className="mono">{selectedDataset.folderPath}</span></div>
                  </div>
                )}
              </div>
            </div>

            <div className="flex-col gap-16">
              <div className="card card-pad">
                <div className="card-header">
                  <div>
                    <h3 className="card-title"><GraduationCap size={16} /> 2 · Configuración del entrenamiento</h3>
                    <div className="card-subtitle">RVC v2 · extracción de pitch con AstraF0 · índice FAISS al finalizar.</div>
                  </div>
                </div>
                <div className="form-grid">
                  <div className="field">
                    <label className="field-label">Personaje existente <span className="optional">opcional</span></label>
                    <select className="select" value={form.characterId} onChange={(e) => selectCharacter(e.target.value)} disabled={!!activeJob}>
                      <option value="">Crear personaje nuevo…</option>
                      {characters.map((c) => <option key={c.id} value={c.id}>{c.name}{c.modelsCount ? ` (${c.modelsCount} modelo${c.modelsCount > 1 ? "s" : ""})` : ""}</option>)}
                    </select>
                  </div>
                  <div className="field">
                    <label className="field-label">Nombre del personaje *</label>
                    <input className="input" value={form.characterName} onChange={(e) => updateForm("characterName", e.target.value)} placeholder="Ej.: Lucía" maxLength={80} disabled={!!activeJob || !!form.characterId} />
                  </div>
                  <div className="field col-span-2">
                    <label className="field-label">Descripción <span className="optional">opcional</span></label>
                    <input className="input" value={form.description} onChange={(e) => updateForm("description", e.target.value)} placeholder="Timbre, idioma, tono, uso previsto…" disabled={!!activeJob} />
                  </div>
                  <div className="field">
                    <label className="field-label">Épocas totales *</label>
                    <input className="input" type="number" min={1} step={1} value={Number.isFinite(form.epochs) ? form.epochs : ""} onChange={(e) => updateForm("epochs", e.target.value === "" ? NaN : Number(e.target.value))} disabled={!!activeJob} />
                    <div className={`field-hint ${epochsError ? "err" : ""}`}>{epochsError || `Sin límite en la interfaz; el motor valida hasta ${maxEpochs} épocas por ejecución.`}</div>
                  </div>
                  <div className="field">
                    <label className="field-label">Tamaño de batch *</label>
                    <input className="input" type="number" min={1} max={64} step={1} value={Number.isFinite(form.batchSize) ? form.batchSize : ""} onChange={(e) => updateForm("batchSize", e.target.value === "" ? NaN : Number(e.target.value))} disabled={!!activeJob} />
                    <div className="field-hint">Con poca RAM usa 1–2. En GPU suele usarse 4–8.</div>
                  </div>
                  <div className="field">
                    <label className="field-label">Frecuencia de muestreo</label>
                    <select className="select" value={form.sampleRate} onChange={(e) => updateForm("sampleRate", Number(e.target.value))} disabled={!!activeJob}>
                      <option value={40000}>40 kHz (recomendado, menor consumo)</option>
                      <option value={48000}>48 kHz (mayor fidelidad)</option>
                    </select>
                  </div>
                  <div className="field">
                    <label className="field-label">Dispositivo de entrenamiento</label>
                    <select className="select" value={form.device} onChange={(e) => updateForm("device", e.target.value)} disabled={!!activeJob}>
                      <option value="auto">Automático ({cuda ? "GPU CUDA si está disponible" : "CPU, sin CUDA"})</option>
                      <option value="cpu">CPU (siempre disponible)</option>
                      <option value="gpu" disabled={probeIsLoaded && !cuda}>GPU NVIDIA (CUDA){probeIsLoaded && !cuda ? " — no disponible" : ""}</option>
                    </select>
                    <div className="field-hint">{cuda ? "Se detectó CUDA: el entrenamiento puede usar la GPU." : "Sin GPU NVIDIA/CUDA: el entrenamiento se ejecutará en CPU (más lento)."}</div>
                  </div>
                  <div className="field">
                    <label className="field-label">Guardar checkpoint cada N épocas</label>
                    <input className="input" type="number" min={1} step={1} value={Number.isFinite(form.saveEvery) ? form.saveEvery : ""} onChange={(e) => updateForm("saveEvery", e.target.value === "" ? NaN : Number(e.target.value))} disabled={!!activeJob} />
                    <div className="field-hint">Debe estar entre 1 y las épocas totales.</div>
                  </div>
                  <div className="field">
                    <label className="field-label">Checkpoints</label>
                    <div className="flex-col gap-6" style={{ paddingTop: 6 }}>
                      <Toggle checked={form.keepLatest} onChange={(v) => updateForm("keepLatest", v)} label="Conservar solo el último par G/D" disabled={!!activeJob} />
                      <Toggle checked={form.cacheGpu && cuda} onChange={(v) => updateForm("cacheGpu", v)} label="Cachear dataset en VRAM (solo CUDA)" disabled={!!activeJob || !cuda || form.device === "cpu"} />
                    </div>
                  </div>
                </div>

                <details className="details mt-12">
                  <summary>Configuración avanzada de RVC</summary>
                  <div className="details-body form-grid">
                    <SliderField label="Duración de segmento (s)" value={Number.isFinite(form.segmentSeconds) ? form.segmentSeconds : 3.7} min={1} max={12} step={0.1} format={(v) => `${v.toFixed(1)} s`} hint="Los audios se cortan en segmentos; los clips más cortos que el segmento se descartan." onChange={(v) => updateForm("segmentSeconds", v)} />
                    <div className="field">
                      <label className="field-label">Procesos de preprocesado</label>
                      <input className="input" type="number" min={1} max={8} step={1} value={Number.isFinite(form.numWorkers) ? form.numWorkers : 1} onChange={(e) => updateForm("numWorkers", e.target.value === "" ? 1 : Number(e.target.value))} disabled={!!activeJob} />
                      <div className="field-hint">1 es lo más estable con poca RAM; en equipos potentes usa 2–4.</div>
                    </div>
                    <div className="field">
                      <label className="field-label">Índice GPU (CUDA)</label>
                      <input className="input" type="number" min={0} step={1} value={Number.isFinite(form.gpuIndex) ? form.gpuIndex : 0} onChange={(e) => updateForm("gpuIndex", e.target.value === "" ? 0 : Number(e.target.value))} disabled={!!activeJob || form.device === "cpu" || !cuda} />
                      <div className="field-hint">0 para la primera GPU NVIDIA visible.</div>
                    </div>
                    <div className="field">
                      <label className="field-label">Version del modelo</label>
                      <input className="input" value="v2 (RVC v2, 768 dimensiones HuBERT)" disabled />
                      <div className="field-hint">v1/v2 se validan en el motor; esta compilación entrena v2.</div>
                    </div>
                  </div>
                </details>

                {!activeJob ? (
                  <>
                    <button className="btn btn-primary btn-lg btn-block mt-16" onClick={() => void startTraining()} disabled={!canStart}>
                      {starting ? <Loader2 size={17} className="spin" /> : <Play size={17} />}
                      {starting ? "Iniciando entrenamiento…" : "Iniciar entrenamiento"}
                    </button>
                    {!selectedDataset && <div className="field-hint mt-8">Selecciona o importa un dataset para continuar.</div>}
                    {selectedDataset && !epochsError && form.saveEvery > form.epochs && <div className="field-hint err mt-8">La frecuencia de guardado no puede superar el total de épocas.</div>}
                    <div className="field-hint mt-8">El entrenamiento corre en segundo plano: puedes navegar a otras secciones sin bloquear la interfaz. Se guardan automáticamente los checkpoints, el modelo, el índice y el historial.</div>
                  </>
                ) : (
                  <div className="alert alert-info mt-16"><Info size={17} /><div>Hay un entrenamiento en curso. Para lanzar otro, espera a que termine o cancélalo.</div></div>
                )}
              </div>
            </div>
          </div>

          <div className="card card-pad mt-16">
            <div className="card-header">
              <div>
                <h3 className="card-title"><Clock size={16} /> Historial de entrenamientos</h3>
                <div className="card-subtitle">Los trabajos interrumpidos se recuperan al reiniciar y pueden reanudarse desde el último checkpoint.</div>
              </div>
              <button className="btn btn-sm" onClick={() => void refreshJobs()}><RefreshCw size={14} /> Actualizar</button>
            </div>
            {jobs.length === 0 ? (
              <EmptyState icon={<GraduationCap size={20} />} title="Todavía no hay entrenamientos" text="Configura un dataset y pulsa «Iniciar entrenamiento». Aquí verás el progreso y podrás reanudar o revisar cada trabajo." />
            ) : (
              <div className="table-wrap">
                <table className="table">
                  <thead>
                    <tr>
                      <th>Personaje / experimento</th>
                      <th>Estado</th>
                      <th>Progreso</th>
                      <th>Épocas</th>
                      <th>Fecha</th>
                      <th></th>
                    </tr>
                  </thead>
                  <tbody>
                    {jobs.map((job) => {
                      const isActive = ACTIVE_STATUSES.includes(job.status);
                      const canResume = ["interrupted", "failed", "cancelled"].includes(job.status) && !activeJob;
                      return (
                        <tr key={job.id}>
                          <td>
                            <div className="bold soft">{job.name}</div>
                            <div className="xsmall faint mono">{job.expName}</div>
                          </td>
                          <td><Badge tone={statusTone(job.status)}>{statusLabel(job.status)}</Badge></td>
                          <td style={{ minWidth: 130 }}>
                            <div className="row gap-8"><ProgressBar value={displayProgress(job)} tone={job.status === "failed" ? "red" : job.status === "completed" ? "green" : "gradient"} /><span className="mono xsmall">{displayProgress(job)}%</span></div>
                            <div className="xsmall faint mt-4">{stageLabel(job.stage)}</div>
                          </td>
                          <td className="mono">{job.currentEpoch}/{job.totalEpochs}</td>
                          <td className="small">{formatDateTime(job.createdAt)}</td>
                          <td>
                            <div className="row gap-6" style={{ justifyContent: "flex-end" }}>
                              <button className="btn btn-xs" onClick={() => setLogJobId(job.id)}><FileText size={12} /> Registro</button>
                              {canResume && <button className="btn btn-xs btn-success" onClick={() => void resumeJob(job.id)}><RotateCcw size={12} /> Reanudar</button>}
                              {job.status === "completed" && job.modelId && <button className="btn btn-xs" onClick={() => navigate("library")}>Ver modelo</button>}
                            </div>
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
            {logJob && logJob.id !== activeJob?.id && (
              <>
                <div className="divider" />
                <div className="row-between mb-8">
                  <div className="small soft bold row gap-6"><FileText size={14} /> Registro · {logJob.name} <Badge tone={statusTone(logJob.status)}>{statusLabel(logJob.status)}</Badge></div>
                  <button className="btn btn-xs btn-ghost" onClick={() => void loadLog(logJob.id)}><RefreshCw size={12} /> Recargar</button>
                </div>
                {logJob.error && <div className="alert alert-danger mb-8"><XCircle size={16} /><div className="break">{logJob.error}</div></div>}
                <LogConsole lines={logs} />
              </>
            )}
          </div>
        </>
      )}

      <ConfirmDialog
        open={!!confirm && confirm.type === "cancel"}
        title="¿Cancelar el entrenamiento en curso?"
        tone="danger"
        confirmLabel="Sí, cancelar entrenamiento"
        busy={activeJob?.status === "cancelling"}
        onConfirm={() => { setConfirm(null); void control("cancel"); }}
        onCancel={() => setConfirm(null)}
      >
        <p className="muted mb-0">El proceso de entrenamiento se detendrá de forma segura. Los checkpoints ya guardados y el dataset se conservan y podrás reanudar más tarde.</p>
      </ConfirmDialog>

      <ConfirmDialog
        open={!!confirm && confirm.type === "deleteDataset"}
        title="¿Eliminar el dataset?"
        tone="danger"
        confirmLabel="Eliminar dataset"
        onConfirm={() => void deleteDataset()}
        onCancel={() => setConfirm(null)}
      >
        <p className="muted">Se quitará «{confirm?.dataset?.name}» de la lista de datasets.</p>
        <label className="checkbox">
          <input type="checkbox" checked={deleteDatasetFiles} onChange={(e) => setDeleteDatasetFiles(e.target.checked)} />
          <span>Eliminar también los archivos WAV normalizados del disco. Los entrenamientos que lo usaron no podrán reanudarse si borras los archivos.</span>
        </label>
      </ConfirmDialog>
    </div>
  );
}
