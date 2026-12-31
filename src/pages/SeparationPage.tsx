import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  FileAudio,
  FolderOpen,
  Info,
  Loader2,
  Play,
  RefreshCw,
  Settings2,
  Sparkles,
  Square,
  Waves,
  XCircle,
} from "lucide-react";
import * as api from "../api";
import { useApp } from "../state/AppContext";
import type { AudioProgressEvent, AudioToolsInfo, SeparationResult } from "../types";
import { AudioPlayer } from "../components/AudioPlayer";
import { Alert, Badge, KeyValue, LoadingBlock, ProgressBar } from "../components/ui";
import { formatBytes, formatDuration } from "../utils";
import {
  audioStageLabel,
  defaultModeForModel,
  formatAudioToolElapsed,
  modesForModel,
  percentText,
} from "../audioToolsState";

export function SeparationPage() {
  const { toast, refreshSystem } = useApp();
  const [info, setInfo] = useState<AudioToolsInfo | null>(null);
  const [infoLoading, setInfoLoading] = useState(true);
  const [infoError, setInfoError] = useState<string | null>(null);
  const [filePath, setFilePath] = useState("");
  const [outputDir, setOutputDir] = useState<string | null>(null);
  const [modelId, setModelId] = useState("htdemucs");
  const [modeId, setModeId] = useState("four_stems");
  const [quality, setQuality] = useState("standard");
  const [format, setFormat] = useState("wav");
  const [running, setRunning] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [progress, setProgress] = useState<AudioProgressEvent | null>(null);
  const [result, setResult] = useState<SeparationResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const runningRef = useRef(false);

  const loadInfo = useCallback(async () => {
    setInfoLoading(true);
    try {
      const res = await api.getAudioToolsInfo();
      setInfo(res);
      setInfoError(null);
    } catch (e) {
      const msg = api.errorMessage(e);
      setInfoError(msg);
      toast("error", "No se pudo consultar el motor de separación", msg);
    } finally {
      setInfoLoading(false);
    }
  }, [toast]);

  useEffect(() => {
    void loadInfo();
  }, [loadInfo]);

  useEffect(() => {
    let alive = true;
    let unlisten: (() => void) | undefined;
    void api
      .listenEvent<AudioProgressEvent>("audio://progress", (payload) => {
        if (!alive || !payload || payload.tool !== "separate" || payload.type !== "progress") return;
        if (runningRef.current) setProgress(payload);
      })
      .then((u) => {
        if (alive) unlisten = u;
        else u();
      })
      .catch(() => undefined);
    return () => {
      alive = false;
      unlisten?.();
    };
  }, []);

  const models = info?.separation.models ?? [];
  const selectedModel = models.find((m) => m.id === modelId) ?? null;
  const modes = useMemo(() => modesForModel(info, modelId), [info, modelId]);
  const selectedMode = modes.find((m) => m.id === modeId) ?? null;
  const qualities = info?.separation.qualities ?? [];

  useEffect(() => {
    if (!info) return;
    const current = info.separation.models.find((m) => m.id === modelId);
    if (current?.available) return;
    const first = info.separation.models.find((m) => m.available);
    if (first) setModelId(first.id);
  }, [info, modelId]);

  useEffect(() => {
    if (!info) return;
    if (!modes.some((m) => m.id === modeId)) {
      setModeId(defaultModeForModel(info, modelId));
    }
  }, [info, modelId, modes, modeId]);

  const pickFile = async () => {
    try {
      const files = await api.pickAudioFiles();
      if (files.length > 0) {
        setFilePath(files[0]);
        setResult(null);
        setError(null);
      }
    } catch (e) {
      toast("error", "No se pudo abrir el selector de archivos", api.errorMessage(e));
    }
  };

  const pickOutput = async () => {
    try {
      const dir = await api.pickFolder("Seleccionar carpeta de salida para las pistas");
      if (dir) setOutputDir(dir);
    } catch (e) {
      toast("error", "No se pudo seleccionar la carpeta", api.errorMessage(e));
    }
  };

  const canStart =
    !running &&
    !info?.busy &&
    !!info?.separation.available &&
    !!filePath &&
    !!selectedModel?.available &&
    !!selectedMode &&
    !!modeId &&
    !!quality;

  const start = async () => {
    if (!canStart) return;
    runningRef.current = true;
    setRunning(true);
    setCancelling(false);
    setError(null);
    setResult(null);
    setProgress({
      type: "progress",
      jobId: "",
      tool: "separate",
      stage: "preparing",
      percent: 0,
      message: "Iniciando separación de pistas…",
    });
    try {
      const res = await api.separateAudio({
        input: filePath,
        outputDir: outputDir || null,
        model: modelId,
        mode: modeId,
        quality,
        format,
      });
      setResult(res);
      toast(
        "success",
        "Separación completada",
        `${res.files.length} pista(s) · ${res.model} · ${formatAudioToolElapsed(res.elapsedSeconds)}`,
      );
      void refreshSystem(true);
    } catch (e) {
      const msg = api.errorMessage(e);
      if (/cancelad/i.test(msg)) {
        setError(null);
        toast("info", "Tarea cancelada", msg);
      } else {
        setError(msg);
        toast("error", "No se pudo separar el audio", msg);
      }
    } finally {
      runningRef.current = false;
      setRunning(false);
      setCancelling(false);
      setProgress(null);
      void loadInfo();
    }
  };

  const cancel = async () => {
    setCancelling(true);
    try {
      const res = await api.cancelAudioTool();
      if (!res.cancelled) toast("info", "No hay tarea activa", "La separación ya había terminado.");
    } catch (e) {
      toast("warning", "No se pudo cancelar", api.errorMessage(e));
    }
  };

  const defaultOutput = outputDir || info?.separation.defaultOutputDir || "(predeterminada)";

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <div className="eyebrow">Audio · motores open source</div>
          <h1 className="page-title">Separación de pistas</h1>
          <p className="page-subtitle">
            Separa voz, instrumental, batería, bajo y otros instrumentos con <b>Demucs 4.1.0</b> (MIT) ejecutado en
            local. Los modelos incluidos en la aplicación funcionan sin conexión y sin instalar Python.
          </p>
        </div>
        <div className="page-actions">
          <Badge tone="info" icon={<Waves size={12} />}>Demucs 4.1.0 · MIT</Badge>
          <button className="btn btn-sm" onClick={() => void loadInfo()} disabled={infoLoading || running}>
            <RefreshCw size={14} className={infoLoading ? "spin" : ""} /> Comprobar motor
          </button>
        </div>
      </div>

      <div className="grid" style={{ gridTemplateColumns: "minmax(0, 0.95fr) minmax(0, 1.05fr)" }}>
        {/* Configuración */}
        <div className="card card-pad">
          <div className="card-header">
            <div>
              <h3 className="card-title"><Settings2 size={16} /> Configuración de la separación</h3>
              <div className="card-subtitle">El procesamiento se ejecuta en CPU con PyTorch del runtime privado.</div>
            </div>
          </div>

          {infoLoading && !info ? (
            <LoadingBlock label="Comprobando motor Demucs y modelos incluidos…" />
          ) : infoError ? (
            <Alert tone="danger" title="No se pudo consultar el motor de separación">{infoError}</Alert>
          ) : (
            <div className="flex-col gap-12">
              {info && !info.separation.available && (
                <Alert tone="warning" title="Separación de pistas no disponible">
                  <div className="break">{info.separation.reason || "Faltan componentes del motor Demucs."}</div>
                  <div className="mt-8">Ejecuta <span className="mono">scripts\download_audio_models.ps1</span> en desarrollo o usa el paquete portable completo.</div>
                </Alert>
              )}

              {info?.busy && !running && (
                <Alert tone="info" title="Hay otra tarea de audio en curso">
                  <div>
                    {info.activeJob
                      ? `Tarea activa: ${info.activeJob.tool === "separate" ? "separación de pistas" : "reducción de ruido"}${info.activeJob.input ? ` (${info.activeJob.input.split(/[\\/]/).pop()})` : ""}.`
                      : "Espera a que termine la tarea activa antes de iniciar otra."}
                  </div>
                  <div className="small faint mt-4">{info.sharedResourcePolicy}</div>
                </Alert>
              )}

              <div className="field">
                <label className="field-label">Archivo de audio *</label>
                <div className="input-with-btn">
                  <input className="input mono" value={filePath} onChange={(e) => setFilePath(e.target.value)} placeholder="Ruta del audio (WAV, MP3, FLAC, M4A, OGG…)" disabled={running} />
                  <button className="btn" onClick={() => void pickFile()} disabled={running}><FolderOpen size={14} /> Elegir…</button>
                </div>
                <div className="field-hint">Formatos compatibles: WAV, MP3, FLAC, M4A, OGG, OPUS, AAC, WMA y audio de MP4/MKV/WEBM. Se convierte internamente a 44,1 kHz estéreo.</div>
              </div>

              <div className="form-grid">
                <div className="field">
                  <label className="field-label">Modelo de separación</label>
                  <select className="select" value={modelId} onChange={(e) => setModelId(e.target.value)} disabled={running}>
                    {models.map((m) => (
                      <option key={m.id} value={m.id} disabled={!m.available}>{m.name}{!m.available ? " — no disponible" : ""}</option>
                    ))}
                  </select>
                  {selectedModel && <div className="field-hint">{selectedModel.description}</div>}
                  {selectedModel && !selectedModel.available && selectedModel.reason && <div className="field-hint err break">{selectedModel.reason}</div>}
                </div>
                <div className="field">
                  <label className="field-label">Tipo de separación</label>
                  <select className="select" value={modeId} onChange={(e) => setModeId(e.target.value)} disabled={running}>
                    {modes.map((m) => <option key={m.id} value={m.id}>{m.label}</option>)}
                  </select>
                  {selectedMode && <div className="field-hint">{selectedMode.description}</div>}
                </div>
              </div>

              {selectedMode && (
                <div className="row wrap gap-6">
                  <span className="small faint">Pistas resultantes:</span>
                  {selectedMode.stems.map((s) => <Badge key={s} tone="neutral">{s}</Badge>)}
                </div>
              )}

              <div className="form-grid">
                <div className="field">
                  <label className="field-label">Calidad / rendimiento</label>
                  <select className="select" value={quality} onChange={(e) => setQuality(e.target.value)} disabled={running}>
                    {qualities.map((q) => <option key={q.id} value={q.id}>{q.label}</option>)}
                  </select>
                  <div className="field-hint">{qualities.find((q) => q.id === quality)?.description ?? "Equilibrio entre tiempo y precisión."}</div>
                </div>
                <div className="field">
                  <label className="field-label">Formato de salida</label>
                  <select className="select" value={format} onChange={(e) => setFormat(e.target.value)} disabled={running}>
                    <option value="wav">WAV · PCM 16 bits (sin pérdida)</option>
                    <option value="flac">FLAC · sin pérdida comprimido</option>
                    <option value="mp3">MP3 · 192 kbps aprox.</option>
                  </select>
                  <div className="field-hint">Las pistas se guardan a 44,1 kHz estéreo (frecuencia nativa de Demucs).</div>
                </div>
              </div>

              <div className="field">
                <label className="field-label">Carpeta de salida</label>
                <div className="input-with-btn">
                  <input className="input mono" value={defaultOutput} readOnly title={defaultOutput} />
                  <button className="btn" onClick={() => void pickOutput()} disabled={running}><FolderOpen size={14} /> Elegir…</button>
                  {outputDir && <button className="btn btn-sm btn-ghost" onClick={() => setOutputDir(null)} disabled={running}>Predeterminada</button>}
                </div>
                <div className="field-hint">Nunca se sobrescribe un archivo existente: si el nombre coincide se añade un número. Las pistas también se añaden a Grabaciones.</div>
              </div>

              <div className="alert alert-info">
                <Info size={17} />
                <div>
                  Motor <b>Demucs 4.1.0</b> (MIT) con pesos incluidos en el paquete portable. En CPU la separación de un audio de 4 s tarda ~30 s; los audios largos requieren más tiempo y memoria. El progreso refleja los bloques realmente terminados por el modelo.
                </div>
              </div>

              {error && (
                <Alert tone="danger" title="Error en la separación">
                  <div className="break">{error}</div>
                </Alert>
              )}

              {running && (
                <div className="card-inset">
                  <div className="row-between mb-8">
                    <span className="small soft bold row gap-6">
                      <Loader2 size={14} className="spin" /> {audioStageLabel(progress?.stage ?? "preparing")}
                    </span>
                    <span className="mono small">{percentText(progress?.percent ?? 0)}</span>
                  </div>
                  <ProgressBar value={progress?.percent ?? 0} animated size="lg" />
                  <div className="row-between wrap gap-8 mt-8">
                    <span className="small faint break">{progress?.message ?? "Preparando tarea…"}</span>
                    {typeof progress?.processed_seconds === "number" && typeof progress?.total_seconds === "number" && (
                      <span className="xsmall faint mono">
                        {formatDuration(progress.processed_seconds)} / {formatDuration(progress.total_seconds)}
                      </span>
                    )}
                  </div>
                </div>
              )}

              {running ? (
                <button className="btn btn-danger btn-lg btn-block" onClick={() => void cancel()} disabled={cancelling}>
                  {cancelling ? <Loader2 size={17} className="spin" /> : <Square size={16} />} {cancelling ? "Cancelando…" : "Cancelar separación"}
                </button>
              ) : (
                <button className="btn btn-primary btn-lg btn-block" onClick={() => void start()} disabled={!canStart}>
                  <Play size={17} /> Separar pistas
                </button>
              )}
              {!running && !canStart && (
                <div className="field-hint">
                  {!info?.separation.available ? "El motor de separación no está disponible." : info?.busy ? "Hay otra tarea de audio en curso." : !filePath ? "Elige un archivo de audio para separar." : !selectedModel?.available ? "El modelo seleccionado no está disponible." : "Completa la configuración para iniciar."}
                </div>
              )}
            </div>
          )}
        </div>

        {/* Resultados */}
        <div className="flex-col gap-16">
          {result ? (
            <div className="card card-pad">
              <div className="card-header">
                <div>
                  <h3 className="card-title"><CheckCircle2 size={16} color="#34d399" /> Pistas separadas</h3>
                  <div className="card-subtitle">{result.files.length} pista(s) · {formatAudioToolElapsed(result.elapsedSeconds)}</div>
                </div>
                <Badge tone="success">Completado</Badge>
              </div>
              <div className="kv-grid mb-12">
                <KeyValue label="Modelo" value={`${result.model} · ${result.quality}`} />
                <KeyValue label="Separación" value={modes.find((m) => m.id === result.mode)?.label ?? result.mode} />
                <KeyValue label="Duración" value={formatDuration(result.duration)} />
                <KeyValue label="Frecuencia" value={`${result.sampleRate} Hz`} />
                <KeyValue label="Formato" value={result.format.toUpperCase()} />
                <KeyValue label="Tiempo de proceso" value={formatAudioToolElapsed(result.elapsedSeconds)} />
                <KeyValue label="Carpeta de salida" value={<span className="mono break">{result.outputDir}</span>} />
                <KeyValue label="Registro" value="Pistas añadidas a Grabaciones" />
              </div>
              <div className="row wrap gap-8 mb-12">
                <button className="btn btn-sm" onClick={() => void api.openFolder(result.outputDir).catch(() => toast("warning", "No se pudo abrir la carpeta"))}>
                  <FolderOpen size={14} /> Abrir carpeta de salida
                </button>
              </div>
              <div className="flex-col gap-12">
                {result.files.map((file) => (
                  <div key={file.stem} className="card-inset">
                    <div className="row-between wrap gap-8 mb-8">
                      <div className="row gap-8 min-w-0">
                        <Sparkles size={15} color="#a78bfa" />
                        <span className="bold soft">{file.label}</span>
                        <Badge tone="neutral">{file.stem}</Badge>
                        <Badge tone="ai">IA</Badge>
                      </div>
                      <div className="row gap-8 small faint">
                        <span className="mono">{formatBytes(file.size)}</span>
                        <span>{formatDuration(file.duration)}</span>
                      </div>
                    </div>
                    <AudioPlayer path={file.path} title={file.label} compact />
                    <div className="row-between wrap gap-8 mt-8">
                      <span className="xsmall faint mono break grow" title={file.path}>{file.path}</span>
                      <button className="btn btn-xs" onClick={() => void api.revealPath(file.path).catch(() => toast("warning", "No se pudo abrir la carpeta"))}>
                        <FolderOpen size={12} /> Abrir carpeta
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            </div>
          ) : (
            <div className="card card-pad">
              <div className="card-header">
                <div>
                  <h3 className="card-title"><FileAudio size={16} /> Cómo funciona</h3>
                  <div className="card-subtitle">Separación local con un modelo real de código abierto</div>
                </div>
              </div>
              <div className="flex-col gap-10 small muted">
                <div className="row-top"><span className="step-num">1</span><span><b className="soft">Selecciona un audio y el modelo:</b> <b>HTDemucs</b> separa 4 fuentes (voz, batería, bajo y otros) en modo de 2 o 4 pistas; <b>HTDemucs 6 fuentes</b> añade guitarra y piano. Solo se muestran las opciones que soporta cada modelo.</span></div>
                <div className="row-top"><span className="step-num">2</span><span><b className="soft">Procesamiento por bloques:</b> Demucs divide el audio en segmentos solapados y reconstruye cada pista; la aplicación convierte el archivo a 44,1 kHz estéreo y vuelve a exportarlo al formato elegido.</span></div>
                <div className="row-top"><span className="step-num">3</span><span><b className="soft">Resultados:</b> cada pista se guarda en la carpeta elegida (sin sobrescribir) y se registra en <b>Grabaciones</b> para escucharla, reutilizarla o exportarla. El archivo original no se modifica.</span></div>
                <div className="row-top"><span className="step-num">4</span><span><b className="soft">Recursos:</b> la separación usa CPU y solo se ejecuta una tarea pesada de audio a la vez; no se inicia si hay entrenamiento, tiempo real o una conversión en curso. En este equipo de pruebas, 4 s de audio tardan ~30 s (calidad Rápida); el modo Estándar/Alta es más lento.</span></div>
              </div>
              <div className="alert alert-info mt-12">
                <Clock size={17} />
                <div>Los modelos están incluidos en el paquete portable (Demucs 4.1.0, licencia MIT). La separación funciona sin conexión y no necesita instalar nada aparte.</div>
              </div>
            </div>
          )}

          {error && !result && (
            <div className="card card-pad">
              <Alert tone="danger" title="No se pudo completar la separación">
                <div className="break"><XCircle size={14} style={{ verticalAlign: "-2px" }} /> {error}</div>
              </Alert>
            </div>
          )}
          {!result && !error && (
            <div className="card card-pad">
              <div className="row gap-10">
                <AlertTriangle size={18} color="#fbbf24" />
                <div className="small muted">
                  <b className="soft">Antes de empezar:</b> elige un audio, un modelo disponible y el tipo de separación. El progreso se calcula con los bloques reales que completa Demucs; no se muestran porcentajes simulados.
                </div>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
