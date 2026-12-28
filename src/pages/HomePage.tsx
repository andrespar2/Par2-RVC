import { useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  Cpu,
  FileAudio,
  FolderKanban,
  GraduationCap,
  HardDrive,
  Info,
  Library,
  MemoryStick,
  Mic,
  Radio,
  RefreshCw,
  ShieldCheck,
  Speech,
  Sparkles,
  Waves,
  XCircle,
  Zap,
} from "lucide-react";
import { useApp } from "../state/AppContext";
import { listActivityLog, revealPath, openFolder } from "../api";
import type { Activity as ActivityItem } from "../types";
import { Badge, EmptyState, ProgressBar, StatCard, LoadingBlock } from "../components/ui";
import { formatBytes, formatDateTime, timeAgo } from "../utils";
import { hasCuda, inferenceDeviceText, probeLoaded, probeReady, probeSummary } from "../engineStatus";

export function HomePage() {
  const { system, engineProbe, navigate, refreshProbe, refreshSystem, characters, toast } = useApp();
  const [activity, setActivity] = useState<ActivityItem[]>([]);
  const [loadingAct, setLoadingAct] = useState(true);

  const loadActivity = () => {
    setLoadingAct(true);
    listActivityLog(9)
      .then(setActivity)
      .catch(() => undefined)
      .finally(() => setLoadingAct(false));
  };
  useEffect(() => {
    loadActivity();
    void refreshSystem(true);
  }, []);

  const probe = engineProbe;
  const loaded = probeLoaded(probe);
  const ready = probeReady(probe);
  const summary = probeSummary(probe);
  const counts = system?.counts;
  const ramPct = system && system.ramTotalMb > 0 ? (system.ramUsedMb / system.ramTotalMb) * 100 : 0;
  const cpuPct = system?.cpuUsage ?? 0;
  const activeModel = characters.find((c) => c.activeModel)?.activeModel;

  const eqBars = [0.45, 0.8, 0.35, 0.95, 0.6, 1, 0.5, 0.85, 0.4, 0.7, 0.55, 0.9, 0.3, 0.65];

  return (
    <div className="page">
      <div className="hero">
        <div className="min-w-0">
          <div className="row wrap gap-8">
            <Badge tone="accent" icon={<Sparkles size={12} />}>Estudio de voces con IA</Badge>
            <Badge tone={summary.tone === "ok" ? "success" : summary.tone === "err" ? "danger" : "warning"} icon={summary.tone === "ok" ? <CheckCircle2 size={12} /> : summary.tone === "err" ? <XCircle size={12} /> : <RefreshCw size={12} className="spin" />}>
              {summary.label}
            </Badge>
            {loaded && probe?.torch && <Badge tone="neutral">PyTorch {probe.torch}</Badge>}
          </div>
          <h1 className="hero-title">
            Tu estudio de voz con <span className="grad">RVC e IA</span>, en local
          </h1>
          <p className="hero-text">
            Importa grabaciones, entrena modelos RVC reales, convierte tu micrófono en tiempo real, transforma archivos y genera voz desde texto con TTS local. Todo se guarda automáticamente en tu equipo y puedes sincronizarlo con GitHub de forma secuencial.
          </p>
          <div className="hero-actions">
            <button className="btn btn-primary" onClick={() => navigate("realtime")}>
              <Radio size={16} /> Conversión en tiempo real
            </button>
            <button className="btn" onClick={() => navigate("training")}>
              <GraduationCap size={16} /> Entrenar una voz
            </button>
            <button className="btn" onClick={() => navigate("tts")}>
              <Speech size={16} /> Texto a voz
            </button>
          </div>
        </div>
        <div className="hero-visual" aria-hidden="true">
          {eqBars.map((v, i) => (
            <span key={i} className="hero-bar" style={{ height: `${Math.round(v * 88)}px`, animationDelay: `${i * 0.08}s`, animationDuration: `${1.1 + (i % 4) * 0.18}s` }} />
          ))}
        </div>
      </div>

      {loaded && !ready && (
        <div className="mt-16">
          <div className="alert alert-warning">
            <AlertTriangle size={18} />
            <div className="grow">
              <div className="alert-title">El motor de IA necesita atención</div>
              <div>
                {probe?.error ?? "Faltan recursos del motor RVC."}
                {(probe?.missing_assets?.length ?? 0) > 0 && (
                  <span> Recursos faltantes: <b className="mono">{probe!.missing_assets!.join(", ")}</b>.</span>
                )}
              </div>
              <div className="mt-8 small">
                Ejecuta <span className="code-block" style={{ display: "inline-block", padding: "2px 7px" }}>powershell -ExecutionPolicy Bypass -File scripts\setup_engine.ps1</span> o instala el paquete portable completo del motor.
              </div>
            </div>
            <button className="btn btn-sm" onClick={() => void refreshProbe()}>
              <RefreshCw size={14} /> Reanalizar
            </button>
          </div>
        </div>
      )}

      <div className="grid grid-5 mt-16">
        <StatCard icon={<Library size={18} />} label="Personajes" value={counts?.characters ?? characters.length} sub="En la biblioteca" />
        <StatCard icon={<Waves size={18} />} label="Modelos RVC" value={counts?.models ?? "—"} sub="Entrenados e importados" tone="cyan" />
        <StatCard icon={<FileAudio size={18} />} label="Grabaciones" value={counts?.recordings ?? "—"} sub="Micro, conversiones y TTS" tone="green" />
        <StatCard icon={<Speech size={18} />} label="Textos TTS" value={counts?.ttsItems ?? "—"} sub="Con historial y audio" tone="pink" />
        <StatCard icon={<Activity size={18} />} label="Entrenamientos activos" value={counts?.trainingRunning ?? 0} sub={activeModel ? `Modelo activo: ${activeModel.name}` : "Sin proceso en curso"} tone="amber" />
      </div>

      <div className="grid mt-16" style={{ gridTemplateColumns: "minmax(0, 1.18fr) minmax(0, 0.82fr)" }}>
        <div className="flex-col gap-16">
          <div className="card card-pad">
            <div className="card-header">
              <div>
                <h3 className="card-title"><Zap size={16} /> Accesos rápidos</h3>
                <div className="card-subtitle">Las cuatro funciones principales del estudio</div>
              </div>
            </div>
            <div className="quick-grid">
              <button className="quick-card" onClick={() => navigate("training")}>
                <span className="quick-icon"><GraduationCap size={18} /></span>
                <span>
                  <div className="quick-title">Entrenar voz</div>
                  <div className="quick-desc">Dataset, épocas y checkpoints</div>
                </span>
              </button>
              <button className="quick-card" onClick={() => navigate("realtime")}>
                <span className="quick-icon"><Radio size={18} /></span>
                <span>
                  <div className="quick-title">Tiempo real</div>
                  <div className="quick-desc">Micrófono o salida virtual</div>
                </span>
              </button>
              <button className="quick-card" onClick={() => navigate("convert")}>
                <span className="quick-icon"><FileAudio size={18} /></span>
                <span>
                  <div className="quick-title">Convertir archivos</div>
                  <div className="quick-desc">WAV, MP3, FLAC y más</div>
                </span>
              </button>
              <button className="quick-card" onClick={() => navigate("tts")}>
                <span className="quick-icon"><Speech size={18} /></span>
                <span>
                  <div className="quick-title">Texto a voz</div>
                  <div className="quick-desc">TTS local + conversión RVC</div>
                </span>
              </button>
            </div>
          </div>

          <div className="card card-pad">
            <div className="card-header">
              <div>
                <h3 className="card-title"><Cpu size={16} /> Estado del sistema y del motor</h3>
                <div className="card-subtitle">{system ? `${system.cpuName} · ${system.cpuCores} hilos lógicos · ${system.osName} ${system.osVersion}` : "Consultando hardware…"}</div>
              </div>
              <button className="btn btn-sm" onClick={() => void refreshSystem()}>
                <RefreshCw size={14} /> Actualizar
              </button>
            </div>
            {!system ? (
              <LoadingBlock label="Leyendo hardware…" />
            ) : (
              <>
                <div className="grid grid-2 gap-12">
                  <div className="card-inset">
                    <div className="row-between">
                      <span className="small soft row gap-6"><Cpu size={14} /> CPU</span>
                      <span className="mono">{cpuPct.toFixed(0)}%</span>
                    </div>
                    <div className="mt-8"><ProgressBar value={cpuPct} tone={cpuPct > 85 ? "red" : cpuPct > 60 ? "amber" : "gradient"} /></div>
                    <div className="small faint mt-8">{system.cpuCores} hilos · uso global en tiempo real</div>
                  </div>
                  <div className="card-inset">
                    <div className="row-between">
                      <span className="small soft row gap-6"><MemoryStick size={14} /> Memoria RAM</span>
                      <span className="mono">{formatBytes(system.ramUsedMb * 1024 * 1024)} / {formatBytes(system.ramTotalMb * 1024 * 1024)}</span>
                    </div>
                    <div className="mt-8"><ProgressBar value={ramPct} tone={ramPct > 88 ? "red" : ramPct > 70 ? "amber" : "gradient"} /></div>
                    <div className="small faint mt-8">{ramPct.toFixed(0)}% en uso</div>
                  </div>
                </div>

                <div className="mt-12">
                  {system.gpus.length === 0 ? (
                    <div className="alert alert-info">
                      <Cpu size={17} />
                      <div>
                        <div className="alert-title">Sin GPU acelerada detectada</div>
                        <div>Se usará la CPU para entrenar e inferir. El entrenamiento será más lento; puedes entrenar igualmente con datasets pequeños y pocas épocas.</div>
                      </div>
                    </div>
                  ) : (
                    <div className="list-stack">
                      {system.gpus.map((gpu, idx) => (
                        <div key={idx} className="list-item">
                          <div className="list-item-icon"><Zap size={16} /></div>
                          <div className="list-item-main">
                            <div className="list-item-title">{gpu.name}</div>
                            <div className="list-item-sub">
                              {gpu.type}
                              {gpu.memoryTotalMb != null ? ` · ${Math.round(gpu.memoryTotalMb)} MB VRAM` : ""}
                              {gpu.memoryUsedMb != null ? ` · ${Math.round(gpu.memoryUsedMb)} MB en uso` : ""}
                              {gpu.utilization != null ? ` · ${Math.round(gpu.utilization)}% utilización` : ""}
                            </div>
                          </div>
                          <Badge tone={gpu.type.includes("CUDA") ? "success" : "info"}>{gpu.type.includes("CUDA") ? "CUDA" : "DirectML"}</Badge>
                        </div>
                      ))}
                    </div>
                  )}
                  {system.gpus.length > 0 && !system.gpus.some((g) => g.type.includes("CUDA")) && (
                    <div className="alert alert-info mt-12">
                      <Info size={17} />
                      <div>No hay GPU NVIDIA con CUDA: el modo Automático usa la <b>CPU</b> para entrenar e inferir. La GPU detectada figura solo por DirectML, que es experimental (puede fallar en operaciones RVC) y solo se usa si eliges <b>Forzar GPU</b> en Configuración. El entrenamiento siempre usará CPU en este equipo.</div>
                    </div>
                  )}
                </div>

                <div className="divider" />
                <div className="row wrap gap-8 mb-12">
                  <Badge tone={summary.tone === "ok" ? "success" : summary.tone === "err" ? "danger" : "warning"}>{summary.label}</Badge>
                  <span className="small muted">{summary.sub}</span>
                </div>
                <div className="kv-grid">
                  <div className="kv">
                    <div className="kv-label">Dispositivo de inferencia</div>
                    <div className="kv-value">{inferenceDeviceText(probe)}</div>
                  </div>
                  <div className="kv">
                    <div className="kv-label">Entrenamiento</div>
                    <div className="kv-value">{hasCuda(probe) ? "GPU CUDA disponible" : "CPU (fp32)"}</div>
                  </div>
                  <div className="kv">
                    <div className="kv-label">Runtime Python</div>
                    <div className="kv-value mono">{probe?.python ?? "—"}</div>
                  </div>
                  <div className="kv">
                    <div className="kv-label">PyTorch</div>
                    <div className="kv-value mono">{probe?.torch ?? "—"}</div>
                  </div>
                  <div className="kv">
                    <div className="kv-label">Directorios / assets</div>
                    <div className="kv-value">{probe?.rvc_present ? "RVC presente" : "No detectado"} · {probe?.missing_assets?.length ? `${probe.missing_assets.length} faltantes` : "completos"}</div>
                  </div>
                  <div className="kv">
                    <div className="kv-label">ffmpeg / ffprobe</div>
                    <div className="kv-value">{probe?.ffmpeg && probe?.ffprobe ? "Disponibles" : "Faltan"}</div>
                  </div>
                </div>
                <div className="mt-12 row wrap gap-8">
                  <button className="btn btn-sm" onClick={() => void refreshProbe()}><RefreshCw size={14} /> Reanalizar motor</button>
                  <button className="btn btn-sm" onClick={() => void openFolder(system.engine.engineDir).catch(() => toast("warning", "No se pudo abrir la carpeta del motor"))}><HardDrive size={14} /> Abrir carpeta del motor</button>
                  <span className="small faint mono truncate grow right" title={system.engine.engineDir}>{system.engine.engineDir}</span>
                </div>
              </>
            )}
          </div>
        </div>

        <div className="flex-col gap-16">
          <div className="card card-pad">
            <div className="card-header">
              <div>
                <h3 className="card-title"><Activity size={16} /> Actividad reciente</h3>
                <div className="card-subtitle">Todo queda registrado automáticamente</div>
              </div>
              <button className="btn btn-ghost btn-sm" onClick={() => navigate("history")}>Ver todo <ArrowRight size={14} /></button>
            </div>
            {loadingAct ? (
              <LoadingBlock label="Cargando actividad…" />
            ) : activity.length === 0 ? (
              <EmptyState icon={<Activity size={20} />} title="Aún no hay actividad" text="Cuando importes audios, entrenes o conviertas voces verás aquí el registro." />
            ) : (
              <div className="timeline">
                {activity.map((a) => (
                  <div key={a.id} className="tl-item">
                    <div className={`tl-dot ${a.level === "error" ? "error" : a.level === "warning" ? "warning" : a.level === "success" ? "success" : ""}`}>
                      {a.level === "error" || a.level === "warning" ? <AlertTriangle size={14} /> : <CheckCircle2 size={14} />}
                    </div>
                    <div className="tl-main">
                      <div className="tl-title">{a.action}</div>
                      <div className="tl-detail">{a.detail}</div>
                      <div className="tl-meta"><span>{formatDateTime(a.createdAt)}</span><span>·</span><span>{timeAgo(a.createdAt)}</span></div>
                    </div>
                  </div>
                ))}
              </div>
            )}
            <button className="btn btn-sm btn-ghost btn-block mt-12" onClick={() => { loadActivity(); void refreshSystem(true); }}>
              <RefreshCw size={14} /> Actualizar actividad
            </button>
          </div>

          <div className="card card-pad">
            <div className="card-header">
              <div>
                <h3 className="card-title"><ShieldCheck size={16} /> Uso responsable</h3>
                <div className="card-subtitle">Voces sintéticas con trazabilidad</div>
              </div>
            </div>
            <div className="flex-col gap-8 small muted">
              <div className="row-top"><CheckCircle2 size={15} color="#34d399" style={{ flexShrink: 0, marginTop: 1 }} /><span>Confirma que tienes derechos y consentimiento sobre las voces que importas y entrenas.</span></div>
              <div className="row-top"><CheckCircle2 size={15} color="#34d399" style={{ flexShrink: 0, marginTop: 1 }} /><span>Los audios generados o modificados se marcan como <b>IA</b> en la interfaz y en sus metadatos.</span></div>
              <div className="row-top"><CheckCircle2 size={15} color="#34d399" style={{ flexShrink: 0, marginTop: 1 }} /><span>No uses la aplicación para suplantar identidad, engañar o cometer fraude.</span></div>
              <div className="row-top"><CheckCircle2 size={15} color="#34d399" style={{ flexShrink: 0, marginTop: 1 }} /><span>Nada se transmite a Internet salvo que actives la sincronización con GitHub.</span></div>
            </div>
            <div className="divider" />
            <div className="row wrap gap-8">
              <button className="btn btn-sm" onClick={() => navigate("library")}><Library size={14} /> Biblioteca</button>
              <button className="btn btn-sm" onClick={() => navigate("recordings")}><Mic size={14} /> Grabaciones</button>
              <button className="btn btn-sm" onClick={() => navigate("sync")}><FolderKanban size={14} /> GitHub</button>
            </div>
            <div className="mt-12 small faint break">
              Almacenamiento: <span className="mono">{system?.storageRoot ?? "—"}</span>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
