import { useCallback, useEffect, useState } from "react";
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
  Volume2,
  Wand2,
  XCircle,
} from "lucide-react";
import * as api from "../api";
import { useApp } from "../state/AppContext";
import type { AudioProgressEvent, AudioToolsInfo, DenoiseResult } from "../types";
import { AudioPlayer } from "../components/AudioPlayer";
import { Alert, Badge, KeyValue, LoadingBlock, ProgressBar, SliderField } from "../components/ui";
import { formatBytes, formatDuration } from "../utils";
import {
  audioStageLabel,
  clampNoiseIntensity,
  formatAudioToolElapsed,
  noiseMix,
  percentText,
} from "../audioToolsState";

export function DenoisePage() {
  const { toast, refreshSystem } = useApp();
  const [info, setInfo] = useState<AudioToolsInfo | null>(null);
  const [infoLoading, setInfoLoading] = useState(true);
  const [infoError, setInfoError] = useState<string | null>(null);
  const [filePath, setFilePath] = useState("");
  const [outputDir, setOutputDir] = useState<string | null>(null);
  const [method, setMethod] = useState("rnnoise");
  const [intensity, setIntensity] = useState(100);
  const [format, setFormat] = useState("wav");
  const [running, setRunning] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [progress, setProgress] = useState<AudioProgressEvent | null>(null);
  const [result, setResult] = useState<DenoiseResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  const loadInfo = useCallback(async () => {
    setInfoLoading(true);
    try {
      const res = await api.getAudioToolsInfo();
      setInfo(res);
      setInfoError(null);
      setMethod((prev) => (res.denoise.methods.some((m) => m.id === prev) ? prev : res.denoise.method || "rnnoise"));
    } catch (e) {
      const msg = api.errorMessage(e);
      setInfoError(msg);
      toast("error", "No se pudo consultar el motor de reducción de ruido", msg);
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
        if (!alive || !payload || payload.tool !== "denoise" || payload.type !== "progress") return;
        setProgress(payload);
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

  const methods = info?.denoise.methods ?? [];
  const selectedMethod = methods.find((m) => m.id === method) ?? null;
  const maxIntensity = info?.denoise.maxIntensity ?? 100;
  const mix = noiseMix(intensity);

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
      const dir = await api.pickFolder("Seleccionar carpeta de salida para el audio sin ruido");
      if (dir) setOutputDir(dir);
    } catch (e) {
      toast("error", "No se pudo seleccionar la carpeta", api.errorMessage(e));
    }
  };

  const canStart = !running && !info?.busy && !!info?.denoise.available && !!filePath && !!selectedMethod && !!method;

  const start = async () => {
    if (!canStart) return;
    setRunning(true);
    setCancelling(false);
    setError(null);
    setResult(null);
    setProgress({
      type: "progress",
      jobId: "",
      tool: "denoise",
      stage: "preparing",
      percent: 0,
      message: "Iniciando reducción de ruido…",
    });
    try {
      const res = await api.denoiseAudio({
        input: filePath,
        outputDir: outputDir || null,
        intensity: clampNoiseIntensity(intensity, maxIntensity),
        method,
        format,
      });
      setResult(res);
      toast(
        "success",
        "Reducción de ruido completada",
        `${formatAudioToolElapsed(res.elapsedSeconds)} · intensidad ${res.intensity} % · ${format.toUpperCase()}`,
      );
      void refreshSystem(true);
    } catch (e) {
      const msg = api.errorMessage(e);
      if (/cancelad/i.test(msg)) {
        setError(null);
        toast("info", "Tarea cancelada", msg);
      } else {
        setError(msg);
        toast("error", "No se pudo reducir el ruido", msg);
      }
    } finally {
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
      if (!res.cancelled) toast("info", "No hay tarea activa", "La reducción de ruido ya había terminado.");
    } catch (e) {
      toast("warning", "No se pudo cancelar", api.errorMessage(e));
    }
  };

  const defaultOutput = outputDir || info?.denoise.defaultOutputDir || "(predeterminada)";

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <div className="eyebrow">Audio · motores open source</div>
          <h1 className="page-title">Reducción de ruido</h1>
          <p className="page-subtitle">
            Reduce ruido de fondo conservando la voz con <b>RNNoise</b> (BSD-3) mediante el filtro <code>arnndn</code> del
            FFmpeg incluido. Funciona sin conexión y sin instalar herramientas adicionales.
          </p>
        </div>
        <div className="page-actions">
          <Badge tone="success" icon={<Sparkles size={12} />}>RNNoise · bd.rnnn</Badge>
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
              <h3 className="card-title"><Settings2 size={16} /> Configuración de la reducción de ruido</h3>
              <div className="card-subtitle">Procesamiento local y rápido; conserva duración y canales (mono/estéreo).</div>
            </div>
          </div>

          {infoLoading && !info ? (
            <LoadingBlock label="Comprobando motor RNNoise y modelo incluido…" />
          ) : infoError ? (
            <Alert tone="danger" title="No se pudo consultar el motor de reducción de ruido">{infoError}</Alert>
          ) : (
            <div className="flex-col gap-12">
              {info && !info.denoise.available && (
                <Alert tone="warning" title="Reducción de ruido no disponible">
                  <div className="break">{info.denoise.reason || "Falta el modelo RNNoise o el filtro arnndn de FFmpeg."}</div>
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
                <div className="field-hint">Formatos compatibles: WAV, MP3, FLAC, M4A, OGG, OPUS, AAC, WMA y audio de MP4/MKV/WEBM. Se procesa internamente a 48 kHz mono por canal y se devuelve a la frecuencia y canales originales.</div>
              </div>

              <div className="form-grid">
                <div className="field">
                  <label className="field-label">Método de reducción de ruido</label>
                  <select className="select" value={method} onChange={(e) => setMethod(e.target.value)} disabled={running}>
                    {methods.map((m) => <option key={m.id} value={m.id}>{m.label}</option>)}
                  </select>
                  <div className="field-hint">{selectedMethod?.description ?? "RNNoise con mezcla seco/húmedo compensada en retardo."}</div>
                </div>
                <div className="field">
                  <label className="field-label">Formato de salida</label>
                  <select className="select" value={format} onChange={(e) => setFormat(e.target.value)} disabled={running}>
                    <option value="wav">WAV · PCM 16 bits (sin pérdida)</option>
                    <option value="flac">FLAC · sin pérdida comprimido</option>
                    <option value="mp3">MP3 · 192 kbps aprox.</option>
                  </select>
                  <div className="field-hint">La duración y los canales del original se conservan.</div>
                </div>
              </div>

              <div className="card-inset">
                <SliderField
                  label="Intensidad de reducción de ruido"
                  value={intensity}
                  min={0}
                  max={maxIntensity}
                  step={5}
                  onChange={(v) => setIntensity(clampNoiseIntensity(v, maxIntensity))}
                  format={(v) => `${Math.round(v)} %`}
                  hint={`Mezcla seco ${mix.dryPercent} % (original) + húmedo ${mix.wetPercent} % (RNNoise). 0 % conserva el audio original; 100 % aplica la reducción completa. El retardo de 10 ms de RNNoise se compensa para evitar cancelaciones de fase.`}
                  disabled={running}
                />
              </div>

              <div className="field">
                <label className="field-label">Carpeta de salida</label>
                <div className="input-with-btn">
                  <input className="input mono" value={defaultOutput} readOnly title={defaultOutput} />
                  <button className="btn" onClick={() => void pickOutput()} disabled={running}><FolderOpen size={14} /> Elegir…</button>
                  {outputDir && <button className="btn btn-sm btn-ghost" onClick={() => setOutputDir(null)} disabled={running}>Predeterminada</button>}
                </div>
                <div className="field-hint">Nombre: <span className="mono">{"{archivo}_sin_ruido.{formato}"}</span>. No se sobrescribe ningún archivo existente. El resultado también se añade a Grabaciones.</div>
              </div>

              <div className="alert alert-info">
                <Info size={17} />
                <div>
                  Motor <b>RNNoise</b> (BSD-3, modelo <span className="mono">bd.rnnn</span> de rnnoise-models) ejecutado por el filtro <span className="mono">arnndn</span> del FFmpeg incluido en la aplicación. Procesa cada canal a 48 kHz y remuestrea de vuelta a la frecuencia original; el progreso se calcula con el tiempo de audio realmente procesado por FFmpeg.
                </div>
              </div>

              {error && (
                <Alert tone="danger" title="Error en la reducción de ruido">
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
                  {cancelling ? <Loader2 size={17} className="spin" /> : <Square size={16} />} {cancelling ? "Cancelando…" : "Cancelar reducción de ruido"}
                </button>
              ) : (
                <button className="btn btn-primary btn-lg btn-block" onClick={() => void start()} disabled={!canStart}>
                  <Play size={17} /> Reducir ruido
                </button>
              )}
              {!running && !canStart && (
                <div className="field-hint">
                  {!info?.denoise.available ? "El motor de reducción de ruido no está disponible." : info?.busy ? "Hay otra tarea de audio en curso." : !filePath ? "Elige un archivo de audio." : "Completa la configuración para iniciar."}
                </div>
              )}
            </div>
          )}
        </div>

        {/* Resultados y comparación */}
        <div className="flex-col gap-16">
          {result ? (
            <div className="card card-pad">
              <div className="card-header">
                <div>
                  <h3 className="card-title"><CheckCircle2 size={16} color="#34d399" /> Audio procesado</h3>
                  <div className="card-subtitle">{formatAudioToolElapsed(result.elapsedSeconds)} · intensidad {result.intensity} %</div>
                </div>
                <Badge tone="success">Completado</Badge>
              </div>
              <div className="kv-grid mb-12">
                <KeyValue label="Método" value={result.engine} />
                <KeyValue label="Duración" value={formatDuration(result.duration)} />
                <KeyValue label="Frecuencia" value={`${result.sampleRate} Hz`} />
                <KeyValue label="Canales" value={result.channels === 1 ? "Mono (1)" : result.channels === 2 ? "Estéreo (2)" : String(result.channels)} />
                <KeyValue label="Formato" value={result.format.toUpperCase()} />
                <KeyValue label="Tamaño" value={formatBytes(result.size)} />
                <KeyValue label="Carpeta de salida" value={<span className="mono break">{result.outputDir}</span>} />
                <KeyValue label="Registro" value="Añadido a Grabaciones" />
              </div>
              <div className="row wrap gap-8 mb-12">
                <button className="btn btn-sm btn-primary" onClick={() => void api.revealPath(result.outputPath).catch(() => toast("warning", "No se pudo abrir la carpeta"))}>
                  <FolderOpen size={14} /> Abrir carpeta / mostrar archivo
                </button>
                <button className="btn btn-sm" onClick={() => void api.openFolder(result.outputDir).catch(() => toast("warning", "No se pudo abrir la carpeta"))}>
                  <FolderOpen size={14} /> Abrir carpeta de salida
                </button>
              </div>
              <div className="grid grid-2 gap-12">
                <div className="card-inset">
                  <div className="xsmall faint mb-4">ORIGINAL · {result.input.split(/[\\/]/).pop()}</div>
                  <AudioPlayer path={result.input} title="Audio original" compact />
                </div>
                <div className="card-inset">
                  <div className="xsmall faint mb-4">PROCESADO · {result.outputPath.split(/[\\/]/).pop()}</div>
                  <AudioPlayer path={result.outputPath} title="Audio sin ruido" compact />
                </div>
              </div>
              <div className="xsmall faint mono break mt-8" title={result.outputPath}>{result.outputPath}</div>
            </div>
          ) : (
            <div className="card card-pad">
              <div className="card-header">
                <div>
                  <h3 className="card-title"><FileAudio size={16} /> Cómo funciona</h3>
                  <div className="card-subtitle">Supresión de ruido real con RNNoise sobre FFmpeg</div>
                </div>
              </div>
              <div className="flex-col gap-10 small muted">
                <div className="row-top"><span className="step-num">1</span><span><b className="soft">Elige un audio:</b> se decodifica y conserva su frecuencia de muestreo y canales (mono o estéreo); si el archivo tiene más de 2 canales se procesa en estéreo.</span></div>
                <div className="row-top"><span className="step-num">2</span><span><b className="soft">RNNoise trabaja a 48 kHz:</b> cada canal se procesa con el modelo neuronal <span className="mono">bd.rnnn</span> y se mezcla con el original según la intensidad elegida (seco/húmedo), compensando el retardo de 10 ms para no cancelar la voz.</span></div>
                <div className="row-top"><span className="step-num">3</span><span><b className="soft">Resultado:</b> se remuestrea a la frecuencia original, se recorta a la duración exacta y se exporta al formato elegido sin sobrescribir archivos. Puedes escuchar y comparar original y procesado.</span></div>
                <div className="row-top"><span className="step-num">4</span><span><b className="soft">Recursos y progreso:</b> FFmpeg informa del tiempo de audio procesado en tiempo real; la aplicación muestra ese porcentaje real. Solo se permite una tarea pesada de audio a la vez.</span></div>
              </div>
              <div className="alert alert-info mt-12">
                <Clock size={17} />
                <div>En el equipo de pruebas, un audio estéreo de 10 s se procesa en ~1,6 s (SNR medido: +5,9 dB en voz con ruido rosa). La calidad final depende del tipo de ruido y de la intensidad elegida.</div>
              </div>
            </div>
          )}

          {error && !result && (
            <div className="card card-pad">
              <Alert tone="danger" title="No se pudo completar la reducción de ruido">
                <div className="break"><XCircle size={14} style={{ verticalAlign: "-2px" }} /> {error}</div>
              </Alert>
            </div>
          )}
          {!result && !error && (
            <div className="card card-pad">
              <div className="row gap-10">
                <Wand2 size={18} color="#34d399" />
                <div className="small muted">
                  <b className="soft">Consejo:</b> para voz con ruido constante (ventilador, aire acondicionado, ruido de fondo) usa intensidad 70–100 %. Para grabaciones con voz muy suave o música de fondo, baja la intensidad para conservar más detalle natural.
                </div>
              </div>
            </div>
          )}
          {!result && (
            <div className="card card-pad">
              <div className="row gap-10">
                <Volume2 size={18} color="#60a5fa" />
                <div className="small faint">
                  El archivo original nunca se modifica. El resultado se guarda como copia nueva y se registra en Grabaciones para que puedas compararlo.
                </div>
              </div>
            </div>
          )}
          {info && (
            <div className="card card-pad">
              <div className="row-between wrap gap-8">
                <div className="small faint">
                  <b className="soft">Licencias:</b> RNNoise BSD-3-Clause · modelo bd.rnnn sin copyright (rnnoise-models) · FFmpeg con filtro arnndn incluido en el runtime.
                </div>
                <Badge tone="neutral"><AlertTriangle size={12} /> Ruido solo de fondo</Badge>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
