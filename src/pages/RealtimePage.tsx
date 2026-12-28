import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  AlertTriangle,
  ArrowRight,
  Cable,
  CheckCircle2,
  Clock,
  Cpu,
  Gauge,
  Headphones,
  Info,
  Loader2,
  Mic,
  Play,
  Radio,
  RefreshCw,
  Settings2,
  Square,
  Timer,
  Volume2,
  Waves,
  XCircle,
  Zap,
} from "lucide-react";
import * as api from "../api";
import { useApp } from "../state/AppContext";
import type { Recording, RealtimeInfo, RealtimeParams, RealtimeStats } from "../types";
import { AudioPlayer } from "../components/AudioPlayer";
import { Alert, Badge, EmptyState, KeyValue, ProgressBar, SliderField, Toggle } from "../components/ui";
import { formatBytes, formatDuration, formatDurationLong, formatTime, rmsPercent, rmsToDb } from "../utils";

interface Summary {
  active: false;
  info: Record<string, unknown>;
  stats: RealtimeStats;
  recorded: Recording | null;
  error: string | null;
  stoppedAt: string;
}

function buildInitialParams(settings: ReturnType<typeof useApp>["settings"], devices: ReturnType<typeof useApp>["devices"]): RealtimeParams {
  const r = settings?.realtime;
  const preset = window.sessionStorage.getItem("par2rvc.presetRealtimeModel");
  if (preset) window.sessionStorage.removeItem("par2rvc.presetRealtimeModel");
  const inputs = devices.filter((d) => d.isInput);
  const outputs = devices.filter((d) => !d.isInput);
  const pickInput = inputs.find((d) => d.id === r?.inputDevice) ?? inputs.find((d) => d.isDefault) ?? inputs[0];
  const pickOutput = outputs.find((d) => d.id === r?.outputDevice) ?? outputs.find((d) => d.isDefault) ?? outputs[0];
  return {
    inputDevice: pickInput?.id ?? "",
    outputDevice: pickOutput?.id ?? "",
    modelId: preset || r?.modelId || "",
    pitch: r?.pitch ?? 0,
    indexRate: r?.indexRate ?? 0.5,
    protect: r?.protect ?? 0.33,
    rmsMixRate: r?.rmsMixRate ?? 1.0,
    volume: r?.volume ?? 1.0,
    blockMs: r?.blockMs ?? 250,
    crossfadeMs: r?.crossfadeMs ?? 50,
    extraMs: r?.extraMs ?? 2500,
    monitor: r?.monitor ?? true,
    record: false,
  };
}

export function RealtimePage() {
  const { settings, devices, reloadDevices, characters, toast, refreshSystem, navigate } = useApp();
  const [params, setParams] = useState<RealtimeParams>(() => buildInitialParams(settings, devices));
  const [activeInfo, setActiveInfo] = useState<RealtimeInfo | null>(null);
  const [stats, setStats] = useState<RealtimeStats | null>(null);
  const [summary, setSummary] = useState<Summary | null>(null);
  const [starting, setStarting] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [lastError, setLastError] = useState<string | null>(null);
  const [bars, setBars] = useState<number[]>(() => new Array(32).fill(0));
  const [checking, setChecking] = useState(true);
  const activeRef = useRef(false);
  const stoppingRef = useRef(false);
  const stopFnRef = useRef<(silent?: boolean) => Promise<void>>(async () => undefined);
  const statsRef = useRef<RealtimeStats | null>(null);

  useEffect(() => {
    activeRef.current = !!activeInfo;
  }, [activeInfo]);

  useEffect(() => {
    statsRef.current = stats;
  }, [stats]);

  // Estado inicial (por si la sesión ya estaba activa) y lista de dispositivos.
  useEffect(() => {
    let alive = true;
    (async () => {
      try {
        const st = await api.realtimeStatus();
        if (!alive) return;
        if (st.active && st.info) {
          setActiveInfo(st.info);
          if (st.stats) setStats(st.stats);
        }
      } catch {
        // sin sesión activa
      } finally {
        if (alive) setChecking(false);
      }
    })();
    void reloadDevices();
    return () => { alive = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Si el modelo guardado ya no existe, limpiar la selección.
  useEffect(() => {
    if (!params.modelId) return;
    const exists = characters.some((c) => c.models.some((m) => m.id === params.modelId));
    if (!exists && characters.length > 0) {
      setParams((p) => ({ ...p, modelId: "" }));
    }
  }, [characters, params.modelId]);

  useEffect(() => {
    if (!stats) return;
    const level = Math.min(1, Math.pow(stats.outputRms * 6, 0.55));
    setBars((prev) => [...prev.slice(1), level]);
  }, [stats?.outputRms, stats?.frames]);

  const doStop = useCallback(async (silent = false) => {
    if (stoppingRef.current) return;
    stoppingRef.current = true;
    setStopping(true);
    try {
      const res = (await api.realtimeStop()) as unknown as Summary;
      setSummary(res);
      setActiveInfo(null);
      setStats(null);
      if (res.error) setLastError(res.error);
      if (!silent) {
        toast("success", "Sesión finalizada", res.recorded ? "La grabación se guardó en Grabaciones." : "La conversión en tiempo real se detuvo.");
      }
      void refreshSystem(true);
    } catch (e) {
      toast("error", "No se pudo detener la sesión", api.errorMessage(e));
    } finally {
      stoppingRef.current = false;
      setStopping(false);
    }
  }, [toast, refreshSystem]);

  useEffect(() => {
    stopFnRef.current = doStop;
  }, [doStop]);

  // Eventos del backend.
  useEffect(() => {
    let alive = true;
    const unlisteners: Array<() => void> = [];
    (async () => {
      const u1 = await api.listenEvent<RealtimeStats>("realtime://stats", (payload) => {
        if (alive && payload) setStats(payload);
      });
      const u2 = await api.listenEvent<{ message: string; fatal?: boolean }>("realtime://error", (payload) => {
        if (!alive || !payload) return;
        setLastError(payload.message);
        toast("error", "Incidencia en tiempo real", payload.message);
        if (payload.fatal) {
          window.setTimeout(() => { if (activeRef.current) void stopFnRef.current(true); }, 300);
        }
      });
      const u3 = await api.listenEvent<RealtimeInfo>("realtime://started", (payload) => {
        if (alive && payload) setActiveInfo(payload);
      });
      const u4 = await api.listenEvent<Summary>("realtime://stopped", (payload) => {
        if (!alive || !payload) return;
        setSummary(payload);
        setActiveInfo(null);
        setStats(null);
        if (payload.error) setLastError(payload.error);
      });
      const u5 = await api.listenEvent<{ recordingId: string; path: string; duration: number }>("realtime://recording", (payload) => {
        if (alive && payload) toast("success", "Grabación guardada", `${payload.path.split(/[\\/]/).pop()} · ${formatDuration(payload.duration)}`);
      });
      if (alive) unlisteners.push(u1, u2, u3, u4, u5);
      else { u1(); u2(); u3(); u4(); u5(); }
    })().catch(() => undefined);
    return () => {
      alive = false;
      unlisteners.forEach((u) => u());
    };
  }, [toast]);

  const models = useMemo(() => characters.flatMap((c) => c.models.map((m) => ({ ...m, ownerName: c.name }))), [characters]);
  const selectedModel = models.find((m) => m.id === params.modelId) ?? null;
  const inputDevices = devices.filter((d) => d.isInput);
  const outputDevices = devices.filter((d) => !d.isInput);
  const selectedInput = inputDevices.find((d) => d.id === params.inputDevice);
  const selectedOutput = outputDevices.find((d) => d.id === params.outputDevice);
  const virtualOutputs = outputDevices.filter((d) => d.isVirtual);
  const engineMode = settings?.engineMode ?? "auto";

  const update = <K extends keyof RealtimeParams>(key: K, value: RealtimeParams[K]) => {
    setParams((p) => ({ ...p, [key]: value }));
  };

  const onSelectModel = (id: string) => {
    const m = models.find((x) => x.id === id);
    setParams((p) => {
      const next = { ...p, modelId: id };
      if (m && !m.indexPath && p.indexRate > 0) next.indexRate = 0;
      return next;
    });
    if (m && !m.indexPath) toast("info", "Modelo sin índice FAISS", "Se ha puesto el índice de búsqueda a 0. Puedes subirlo cuando importes un índice para este modelo.");
  };

  const handleStart = async () => {
    if (!params.modelId) { toast("warning", "Selecciona un modelo", "Elige un personaje/modelo RVC para convertir tu voz."); return; }
    if (!params.inputDevice) { toast("warning", "Falta el micrófono", "Selecciona un dispositivo de entrada."); return; }
    if (params.monitor && !params.outputDevice) { toast("warning", "Falta la salida", "Selecciona un dispositivo de salida o activa solo la grabación."); return; }
    if (selectedModel && params.indexRate > 0 && !selectedModel.indexPath) { toast("warning", "Índice no disponible", "El modelo no tiene índice FAISS. Baja el índice de búsqueda a 0."); return; }
    setStarting(true);
    setLastError(null);
    setSummary(null);
    setBars(new Array(32).fill(0));
    try {
      const info = await api.realtimeStart(params);
      setActiveInfo(info);
      toast("success", "Conversión en tiempo real iniciada", `${info.engineDevice} · ${info.targetSampleRate} Hz · bloques de ${info.blockMsEffective} ms`);
    } catch (e) {
      const msg = api.errorMessage(e);
      setLastError(msg);
      toast("error", "No se pudo iniciar la conversión en tiempo real", msg);
    } finally {
      setStarting(false);
    }
  };

  const active = !!activeInfo || starting;
  const selectedHasIndex = !!selectedModel?.indexPath;
  const canStart = !starting && !activeInfo && !!params.modelId && !!params.inputDevice && (!params.monitor || !!params.outputDevice) && (params.monitor || params.record) && (params.indexRate === 0 || selectedHasIndex) && models.length > 0;
  const underruns = stats?.underruns ?? 0;
  const inferSlow = !!stats && !!activeInfo && stats.inferMs > 0 && stats.inferMs > (activeInfo.blockMsEffective || activeInfo.blockMs) * 0.9;

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <div className="eyebrow">Micrófono · baja latencia</div>
          <h1 className="page-title">Conversión en tiempo real</h1>
          <p className="page-subtitle">Captura tu micrófono con CPAL, remuestrea con Rubato, convierte por bloques con el motor RVC (HuBERT + pitch + índice + SOLA) y envía la voz al dispositivo que elijas.</p>
        </div>
        <div className="page-actions">
          <Badge tone={engineMode === "cpu" ? "info" : engineMode === "gpu" ? "accent" : "neutral"} icon={<Cpu size={12} />}>Motor: {engineMode === "auto" ? "Automático" : engineMode === "cpu" ? "CPU" : "GPU"}</Badge>
          <Badge tone={activeInfo ? "success" : "neutral"} icon={activeInfo ? <span className="pulse-dot" /> : <Radio size={12} />}>{activeInfo ? "Sesión activa" : "Detenido"}</Badge>
        </div>
      </div>

      {models.length === 0 && (
        <div className="alert alert-warning mb-16">
          <AlertTriangle size={18} />
          <div className="grow">
            <div className="alert-title">No tienes modelos RVC disponibles</div>
            <div>Entrena una voz o importa un modelo .pth en la biblioteca para poder convertir en tiempo real. La conversión no se simula: necesita un modelo real.</div>
          </div>
          <button className="btn btn-sm" onClick={() => navigate("library")}>Ir a la biblioteca</button>
          <button className="btn btn-sm btn-primary" onClick={() => navigate("training")}>Entrenar voz</button>
        </div>
      )}

      <div className="grid" style={{ gridTemplateColumns: "minmax(0, 0.92fr) minmax(0, 1.08fr)" }}>
        {/* Panel de configuración */}
        <div className="card card-pad">
          <div className="card-header">
            <div>
              <h3 className="card-title"><Settings2 size={16} /> Configuración de la sesión</h3>
              <div className="card-subtitle">Los cambios se guardan automáticamente al iniciar la sesión.</div>
            </div>
            <button className="btn btn-sm" onClick={() => void reloadDevices()} disabled={active}><RefreshCw size={14} /> Dispositivos</button>
          </div>

          <div className="flex-col gap-12">
            <div className="field">
              <label className="field-label">Modelo RVC *</label>
              <select className="select" value={params.modelId} onChange={(e) => onSelectModel(e.target.value)} disabled={active}>
                <option value="">Selecciona un personaje / modelo…</option>
                {characters.map((c) => {
                  const own = c.models;
                  if (own.length === 0) return null;
                  return (
                    <optgroup key={c.id} label={c.name}>
                      {own.map((m) => (
                        <option key={m.id} value={m.id}>
                          {m.name} · {m.version.toUpperCase()} · {m.sampleRate / 1000} kHz{m.indexPath ? " · con índice" : " · sin índice"}{m.id === c.activeModelId ? " ★" : ""}
                        </option>
                      ))}
                    </optgroup>
                  );
                })}
              </select>
              {selectedModel && (
                <div className="field-hint">
                  {selectedModel.ownerName} · {selectedModel.version.toUpperCase()} · {selectedModel.sampleRate} Hz · {selectedModel.indexPath ? "índice FAISS disponible" : "sin índice FAISS (índice de búsqueda debe ser 0)"}
                  {!selectedModel.filesOk && <span className="err"> · ¡archivos del modelo no encontrados!</span>}
                </div>
              )}
            </div>

            <div className="form-grid">
              <div className="field">
                <label className="field-label">Micrófono (entrada) *</label>
                <select className="select" value={params.inputDevice} onChange={(e) => update("inputDevice", e.target.value)} disabled={active}>
                  {inputDevices.length === 0 && <option value="">No se detectaron entradas</option>}
                  {inputDevices.map((d) => (
                    <option key={d.id} value={d.id}>{d.isDefault ? "★ " : ""}{d.name}{d.isVirtual ? " (virtual)" : ""}</option>
                  ))}
                </select>
                {selectedInput && <div className="field-hint">{selectedInput.channels} canal(es) · {selectedInput.sampleRate} Hz · se convertirá a mono 16 kHz para RVC{selectedInput.isVirtual ? " · entrada virtual" : ""}</div>}
              </div>
              <div className="field">
                <label className="field-label">Salida (altavoces o dispositivo virtual) {params.monitor ? "*" : ""}</label>
                <select className="select" value={params.outputDevice} onChange={(e) => update("outputDevice", e.target.value)} disabled={active || !params.monitor}>
                  {outputDevices.length === 0 && <option value="">No se detectaron salidas</option>}
                  {outputDevices.map((d) => (
                    <option key={d.id} value={d.id}>{d.isDefault ? "★ " : ""}{d.name}{d.isVirtual ? " (virtual)" : ""}</option>
                  ))}
                </select>
                {selectedOutput && <div className="field-hint">{selectedOutput.channels} canal(es) · {selectedOutput.sampleRate} Hz{selectedOutput.isVirtual ? " · se enviará audio a este dispositivo virtual" : " · se reproducirá en este dispositivo"}</div>}
              </div>
            </div>

            {selectedOutput?.isVirtual ? (
              <div className="alert alert-success">
                <Cable size={17} />
                <div>
                  <div className="alert-title">Salida virtual seleccionada: {selectedOutput.name}</div>
                  <div>El audio convertido se enviará a este dispositivo. Para usarlo como micrófono en Discord, OBS, juegos o videollamadas, selecciona la entrada correspondiente del mismo cable virtual (por ejemplo <b>CABLE Output (VB-Audio Virtual Cable)</b>) como micrófono en esa aplicación. El cable debe estar instalado en Windows; Par2 RVC no instala controladores automáticamente.</div>
                </div>
              </div>
            ) : (
              <div className="alert alert-info">
                <Cable size={17} />
                <div>
                  <div className="alert-title">Micrófono virtual para otras aplicaciones</div>
                  <div>{virtualOutputs.length > 0 ? <>Detectado(s): <b>{virtualOutputs.map((d) => d.name).join(", ")}</b>. Selecciónalo como salida para enviar tu voz convertida a otras apps.</> : <>No se detectó ningún dispositivo virtual. Para usar la voz convertida en Discord, OBS o juegos, instala manualmente <b>VB-CABLE</b> (u otro cable de audio virtual), selecciona <b>CABLE Input</b> como salida aquí y <b>CABLE Output</b> como micrófono en la otra aplicación.</>} Par2 RVC no instala controladores ni afirma tener un micrófono virtual propio.</div>
                </div>
              </div>
            )}

            <div className="divider" style={{ margin: "4px 0" }} />

            <div className="form-grid">
              <SliderField label="Tono (pitch)" value={params.pitch} min={-24} max={24} step={1} onChange={(v) => update("pitch", v)} format={(v) => `${v > 0 ? "+" : ""}${v} st`} hint="Semitonos. +12 equivale a una octava arriba." disabled={active} />
              <SliderField label="Índice de búsqueda (FAISS)" value={params.indexRate} min={0} max={1} step={0.01} onChange={(v) => update("indexRate", v)} format={(v) => `${Math.round(v * 100)}%`} hint={selectedModel && !selectedHasIndex ? "El modelo no tiene índice: debe ser 0." : "0 = sin búsqueda; más alto = más parecido al timbre entrenado."} disabled={active || (!!selectedModel && !selectedHasIndex)} />
              <SliderField label="Protección de consonantes" value={params.protect} min={0} max={0.5} step={0.01} onChange={(v) => update("protect", v)} format={(v) => `${Math.round(v * 100)}%`} hint="Mezcla las características originales en tramos no sonoros (0–0.5)." disabled={active} />
              <SliderField label="Volumen de salida" value={params.volume} min={0} max={2} step={0.05} onChange={(v) => update("volume", v)} format={(v) => `${Math.round(v * 100)}%`} disabled={active} />
              <div className="field">
                <label className="field-label">Tamaño de bloque</label>
                <select className="select" value={params.blockMs} onChange={(e) => update("blockMs", Number(e.target.value))} disabled={active}>
                  {[100, 160, 250, 400, 600, 800, 1200].map((ms) => <option key={ms} value={ms}>{ms} ms{ms <= 160 ? " · baja latencia (requiere GPU)" : ms >= 600 ? " · estable en CPU" : ""}</option>)}
                </select>
                <div className="field-hint">Bloques más pequeños reducen latencia pero exigen más rendimiento.</div>
              </div>
              <SliderField label="Crossfade (SOLA)" value={params.crossfadeMs} min={20} max={200} step={10} onChange={(v) => update("crossfadeMs", v)} format={(v) => `${v} ms`} disabled={active} />
              <SliderField label="Contexto extra" value={params.extraMs} min={500} max={5000} step={100} onChange={(v) => update("extraMs", v)} format={(v) => `${(v / 1000).toFixed(1)} s`} hint="Historial de audio que se mantiene como contexto para RVC. Más contexto = algo más de latencia algorítmica." disabled={active} />
            </div>

            <div className="card-inset flex-col gap-10">
              <Toggle checked={params.monitor} onChange={(v) => update("monitor", v)} label="Enviar el audio convertido al dispositivo de salida (monitorización / salida virtual)" disabled={active} />
              <Toggle checked={params.record} onChange={(v) => update("record", v)} label="Grabar el audio convertido a WAV (se guarda en Grabaciones al detener)" disabled={active} />
              {!params.monitor && !params.record && <div className="field-hint warn">Activa la salida o la grabación para iniciar la sesión; si no, no habría destino para la voz convertida.</div>}
            </div>

            {lastError && !activeInfo && (
              <div className="alert alert-danger"><XCircle size={17} /><div className="break"><b>Último error:</b> {lastError}</div></div>
            )}

            {activeInfo ? (
              <button className="btn btn-danger btn-lg btn-block" onClick={() => void doStop()} disabled={stopping}>
                {stopping ? <Loader2 size={17} className="spin" /> : <Square size={16} />} {stopping ? "Deteniendo sesión…" : "Detener conversión"}
              </button>
            ) : (
              <button className="btn btn-primary btn-lg btn-block" onClick={() => void handleStart()} disabled={!canStart || starting}>
                {starting ? <Loader2 size={17} className="spin" /> : <Play size={17} />} {starting ? "Cargando modelo RVC…" : "Iniciar conversión en tiempo real"}
              </button>
            )}
            {!activeInfo && !starting && !canStart && models.length > 0 && (
              <div className="field-hint">
                {!params.modelId ? "Selecciona un modelo." : params.monitor && !params.outputDevice ? "Selecciona un dispositivo de salida." : params.indexRate > 0 && selectedModel && !selectedHasIndex ? "Baja el índice de búsqueda a 0 o elige un modelo con índice." : "Completa la configuración para iniciar."}
              </div>
            )}
            {starting && <div className="field-hint center">Cargando HuBERT, extractor de pitch y sintetizador RVC en el worker… La primera carga puede tardar; en equipos con DirectML la inicialización puede ser más lenta.</div>}
          </div>
        </div>

        {/* Panel en vivo */}
        <div className="flex-col gap-16">
          <div className="card card-pad">
            <div className="card-header">
              <div>
                <h3 className="card-title"><Waves size={16} /> Monitor en vivo</h3>
                <div className="card-subtitle">{activeInfo ? `Iniciada a las ${formatTime(activeInfo.startedAt)} · ${activeInfo.modelName}` : "Sin sesión activa"}</div>
              </div>
              {activeInfo && <Badge tone="success" icon={<span className="pulse-dot" />}>Procesando audio</Badge>}
            </div>

            <div className="rt-diagram">
              <div className={`rt-node ${activeInfo ? "active" : ""}`}>
                <div className="row gap-6" style={{ justifyContent: "center" }}><Mic size={14} color="#9b85ff" /><span className="rt-node-label">Entrada</span></div>
                <div className="rt-node-value" title={activeInfo?.inputDevice ?? selectedInput?.name}>{activeInfo?.inputDevice ?? selectedInput?.name ?? "Sin micrófono"}</div>
              </div>
              <ArrowRight size={16} className="rt-arrow" />
              <div className={`rt-node ${activeInfo ? "active" : ""}`}>
                <div className="row gap-6" style={{ justifyContent: "center" }}><Zap size={14} color="#22d3ee" /><span className="rt-node-label">Motor RVC</span></div>
                <div className="rt-node-value">{activeInfo ? activeInfo.engineDevice : engineMode === "cpu" ? "CPU (forzado)" : "Automático"}</div>
              </div>
              <ArrowRight size={16} className="rt-arrow" />
              <div className={`rt-node ${activeInfo ? "active" : ""}`}>
                <div className="row gap-6" style={{ justifyContent: "center" }}><Headphones size={14} color="#34d399" /><span className="rt-node-label">Salida</span></div>
                <div className="rt-node-value" title={activeInfo?.outputDevice || selectedOutput?.name}>{activeInfo ? (activeInfo.monitor ? activeInfo.outputDevice : "Solo grabación") : selectedOutput?.name ?? "Sin salida"}</div>
              </div>
            </div>

            <div className="live-bars" aria-hidden="true">
              {bars.map((v, i) => (
                <span key={i} style={{ height: `${Math.max(3, Math.round(v * 78))}px`, opacity: activeInfo ? 0.35 + v * 0.65 : 0.18 }} />
              ))}
            </div>

            <div className="grid grid-2 gap-12 mt-12">
              <div className="card-inset">
                <div className="row-between mb-8"><span className="small soft row gap-6"><Mic size={14} /> Entrada</span><span className="mono small">{rmsToDb(stats?.inputRms ?? 0).toFixed(1)} dB</span></div>
                <div className="live-meter-big">
                  <div className="meter"><div className="meter-fill" style={{ width: `${rmsPercent(stats?.inputRms ?? 0)}%` }} /></div>
                </div>
                <div className="xsmall faint mt-8">RMS del bloque capturado a 16 kHz</div>
              </div>
              <div className="card-inset">
                <div className="row-between mb-8"><span className="small soft row gap-6"><Volume2 size={14} /> Salida convertida</span><span className="mono small">{rmsToDb(stats?.outputRms ?? 0).toFixed(1)} dB</span></div>
                <div className="live-meter-big">
                  <div className="meter"><div className="meter-fill output" style={{ width: `${rmsPercent(stats?.outputRms ?? 0)}%` }} /></div>
                </div>
                <div className="xsmall faint mt-8">RMS tras RVC, remuestreo y volumen</div>
              </div>
            </div>

            <div className="grid grid-3 gap-12 mt-12">
              <div className="card-inset">
                <div className="small faint row gap-6"><Timer size={13} /> Latencia total estimada</div>
                <div className="stat-value" style={{ fontSize: 21 }}>{stats ? Math.round(stats.latencyMs) : "—"} <span className="small faint">ms</span></div>
                <div className="xsmall faint">contexto + bloque + inferencia + cola</div>
              </div>
              <div className="card-inset">
                <div className="small faint row gap-6"><Gauge size={13} /> Inferencia (media)</div>
                <div className="stat-value" style={{ fontSize: 21 }}>{stats ? stats.inferMs.toFixed(0) : "—"} <span className="small faint">ms</span></div>
                <div className="xsmall faint">por bloque de {activeInfo ? `${activeInfo.blockMsEffective} ms` : `${params.blockMs} ms`}</div>
              </div>
              <div className="card-inset">
                <div className="small faint row gap-6"><AlertTriangle size={13} /> Cortes / desbordes</div>
                <div className="stat-value" style={{ fontSize: 21, color: underruns > 0 ? "var(--red)" : undefined }}>{underruns} <span className="small faint">/ {stats?.dropped ?? 0}</span></div>
                <div className="xsmall faint">underruns salida / descartes</div>
              </div>
            </div>

            {activeInfo && underruns > 0 && (
              <div className="alert alert-warning mt-12">
                <AlertTriangle size={17} />
                <div><b>Se detectaron {underruns} corte(s) de audio.</b> Aumenta el tamaño de bloque, usa un modelo/GPU más rápida, activa el modo GPU si está disponible o cierra aplicaciones que consuman CPU/RAM.</div>
              </div>
            )}
            {activeInfo && inferSlow && (
              <div className="alert alert-warning mt-12">
                <AlertTriangle size={17} />
                <div><b>La inferencia ({stats?.inferMs.toFixed(0)} ms) es más lenta que el bloque ({activeInfo.blockMsEffective} ms).</b> En CPU esto es habitual con bloques pequeños: aumenta el bloque a 600–1200 ms o reduce la carga del equipo. La conversión funciona, pero la latencia será mayor y puede haber cortes.</div>
              </div>
            )}
            {activeInfo && !inferSlow && underruns === 0 && stats && stats.frames > 3 && (
              <div className="alert alert-success mt-12"><CheckCircle2 size={17} /><div>Audio estable: sin cortes detectados. {stats.frames} bloques procesados en {formatDurationLong(stats.elapsedSeconds)}.</div></div>
            )}

            {activeInfo && (
              <>
                <div className="divider" />
                <div className="kv-grid">
                  <KeyValue label="Frecuencia del modelo" value={`${activeInfo.targetSampleRate} Hz`} />
                  <KeyValue label="Frecuencia de salida" value={activeInfo.outputSampleRate ? `${activeInfo.outputSampleRate} Hz` : "Solo grabación"} />
                  <KeyValue label="Bloque efectivo" value={`${activeInfo.blockMsEffective} ms (${activeInfo.blockFrame16k} muestras a 16 kHz)`} />
                  <KeyValue label="Latencia algorítmica" value={`${Math.round(activeInfo.latencyHintMs)} ms`} />
                  <KeyValue label="Grabación" value={activeInfo.record ? "Activada · se guardará al detener" : "Desactivada"} />
                  <KeyValue label="Registro" value={<span className="mono break">{activeInfo.logPath}</span>} />
                </div>
              </>
            )}
          </div>

          {summary && !activeInfo && (
            <div className="card card-pad" style={{ borderColor: summary.error ? "rgba(251,113,133,0.35)" : "rgba(52,211,153,0.3)" }}>
              <div className="card-header">
                <div>
                  <h3 className="card-title">{summary.error ? <XCircle size={16} color="#fb7185" /> : <CheckCircle2 size={16} color="#34d399" />} Resumen de la última sesión</h3>
                  <div className="card-subtitle">Detenida a las {formatTime(summary.stoppedAt)}</div>
                </div>
                <Badge tone={summary.error ? "danger" : "success"}>{summary.error ? "Con incidencias" : "Finalizada"}</Badge>
              </div>
              {summary.error && <div className="alert alert-danger mb-12"><AlertTriangle size={17} /><div className="break">{summary.error}</div></div>}
              <div className="kv-grid mb-12">
                <KeyValue label="Duración" value={formatDurationLong(summary.stats.elapsedSeconds)} />
                <KeyValue label="Bloques procesados" value={summary.stats.frames} />
                <KeyValue label="Latencia media final" value={`${Math.round(summary.stats.latencyMs)} ms`} />
                <KeyValue label="Inferencia media" value={`${summary.stats.inferMs.toFixed(0)} ms`} />
                <KeyValue label="Underruns / descartes" value={`${summary.stats.underruns} / ${summary.stats.dropped}`} />
                <KeyValue label="Overruns de captura" value={summary.stats.overruns} />
              </div>
              {summary.recorded ? (
                <div>
                  <div className="small soft bold mb-8">Grabación guardada · {summary.recorded.title}</div>
                  <AudioPlayer path={summary.recorded.filePath} title={`${summary.recorded.title} · ${formatBytes(summary.recorded.sizeBytes)}`} />
                </div>
              ) : (
                <div className="small faint">No se generó grabación en esta sesión. Activa «Grabar el audio convertido» antes de iniciar para guardar la voz convertida.</div>
              )}
            </div>
          )}

          {!activeInfo && !summary && (
            <div className="card card-pad">
              <div className="card-header">
                <div>
                  <h3 className="card-title"><Info size={16} /> Cómo funciona y recomendaciones</h3>
                  <div className="card-subtitle">Arquitectura de audio en tiempo real de Par2 RVC</div>
                </div>
              </div>
              <div className="flex-col gap-10 small muted">
                <div className="row-top"><span className="step-num">1</span><span><b className="soft">Captura sin bloqueos:</b> el callback de CPAL solo copia muestras a un ring buffer lock-free; un hilo aparte remuestrea con Rubato de la frecuencia del micrófono a 16 kHz y envía bloques al worker RVC por TCP local.</span></div>
                <div className="row-top"><span className="step-num">2</span><span><b className="soft">Inferencia RVC real:</b> el worker ejecuta HuBERT, AstraF0, el sintetizador y el índice FAISS en el dispositivo elegido (CUDA, DirectML o CPU) con buffers de contexto, crossfade SOLA y protección de consonantes.</span></div>
                <div className="row-top"><span className="step-num">3</span><span><b className="soft">Salida:</b> otro hilo remuestrea el resultado a la frecuencia del dispositivo de salida, aplica volumen y lo publica en un ring buffer que el callback de reproducción consume sin asignar memoria. Si eliges un dispositivo virtual (VB-CABLE, VoiceMeeter…), la voz convertida llega a las apps que escuchen su entrada.</span></div>
                <div className="row-top"><span className="step-num">4</span><span><b className="soft">Rendimiento:</b> en CPU la latencia real depende de la velocidad de inferencia. Empieza con bloques de 600–1200 ms; si tienes GPU compatible, usa bloques de 160–250 ms. Los contadores de latencia, cortes y desbordes te ayudan a ajustar.</span></div>
              </div>
              <div className="divider" />
              <div className="row wrap gap-8">
                <button className="btn btn-sm" onClick={() => navigate("settings")}><Settings2 size={14} /> Ajustes del motor</button>
                <button className="btn btn-sm" onClick={() => navigate("library")}><Activity size={14} /> Ver modelos</button>
                <button className="btn btn-sm" onClick={() => navigate("recordings")}><Clock size={14} /> Grabaciones</button>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
