import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  Cloud,
  Eye,
  EyeOff,
  FileText,
  GitBranch,
  Info,
  KeyRound,
  ListChecks,
  Loader2,
  Lock,
  Play,
  RefreshCw,
  RotateCcw,
  Save,
  ShieldCheck,
  Trash2,
  Upload,
  XCircle,
} from "lucide-react";
import * as api from "../api";
import { useApp } from "../state/AppContext";
import type { SyncConfig, SyncJob, SyncState } from "../types";
import { Alert, Badge, ConfirmDialog, EmptyState, LoadingBlock, ProgressBar, Toggle } from "../components/ui";
import { baseName, categoryLabel, formatBytes, formatDateTime, formatDurationLong, statusLabel, statusTone, timeAgo } from "../utils";
import { GitHubIcon } from "../components/GitHubIcon";

const CATEGORY_META: Array<{ id: string; title: string; desc: string }> = [
  { id: "models", title: "Modelos RVC", desc: "Archivos .pth e índices FAISS (.index). Los grandes van a GitHub Releases." },
  { id: "audios", title: "Audios", desc: "Grabaciones de micrófono, conversiones y audios TTS finales." },
  { id: "texts", title: "Textos TTS", desc: "Texto original, motor, voz, parámetros y metadatos (JSON)." },
  { id: "projects", title: "Proyectos de entrenamiento", desc: "Parámetros, dataset, estado y resultados de cada entrenamiento (JSON)." },
  { id: "config", title: "Configuración exportable", desc: "Preferencias no sensibles. Nunca tokens, credenciales ni rutas locales." },
];

export function SyncPage() {
  const { toast, navigate, settings } = useApp();
  const [st, setSt] = useState<SyncState | null>(null);
  const [loading, setLoading] = useState(true);
  const [cfg, setCfg] = useState<SyncConfig | null>(null);
  const [dirty, setDirty] = useState(false);
  const [tokenInput, setTokenInput] = useState("");
  const [showToken, setShowToken] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [confirmDeleteToken, setConfirmDeleteToken] = useState(false);
  const [jobToDelete, setJobToDelete] = useState<SyncJob | null>(null);
  const dirtyRef = useRef(false);
  const bootstrappedRef = useRef(false);

  const applyState = useCallback((next: SyncState, forceConfig = false) => {
    setSt(next);
    if (!bootstrappedRef.current || forceConfig || !dirtyRef.current) {
      setCfg(next.config);
      bootstrappedRef.current = true;
      dirtyRef.current = false;
      setDirty(false);
    }
  }, []);

  const refresh = useCallback(async (silent = true, forceConfig = false) => {
    if (!silent) setLoading(true);
    try {
      const next = await api.syncGetState();
      applyState(next, forceConfig);
    } catch (e) {
      if (!silent) toast("error", "No se pudo consultar la sincronización", api.errorMessage(e));
    } finally {
      if (!silent) setLoading(false);
    }
  }, [applyState, toast]);

  useEffect(() => {
    void refresh(false, true);
    const timer = window.setInterval(() => { void refresh(true); }, 3500);
    return () => window.clearInterval(timer);
  }, [refresh]);

  const updateCfg = <K extends keyof SyncConfig>(key: K, value: SyncConfig[K]) => {
    setCfg((prev) => (prev ? { ...prev, [key]: value } : prev));
    dirtyRef.current = true;
    setDirty(true);
  };

  const toggleCategory = (id: string) => {
    if (!cfg) return;
    const has = cfg.include.includes(id);
    updateCfg("include", has ? cfg.include.filter((c) => c !== id) : [...cfg.include, id]);
  };

  const saveConfig = async () => {
    if (!cfg) return;
    setBusy("save");
    try {
      const next = await api.syncSaveConfig(cfg);
      applyState(next, true);
      toast("success", "Configuración guardada", next.config.enabled ? `Sincronización activada hacia ${next.config.owner}/${next.config.repo} (${next.config.branch}).` : "La sincronización con GitHub quedó desactivada.");
    } catch (e) {
      toast("error", "No se pudo guardar la configuración", api.errorMessage(e));
    } finally {
      setBusy(null);
    }
  };

  const saveToken = async () => {
    const t = tokenInput.trim();
    if (!t) { toast("warning", "Token vacío", "Pega un token de GitHub con permisos de repositorio."); return; }
    setBusy("token");
    try {
      await api.syncSetToken(t);
      setTokenInput("");
      toast("success", "Token guardado", "Se almacenó en el Administrador de credenciales de Windows, no en la base de datos ni en el repositorio.");
      await refresh(true, true);
    } catch (e) {
      toast("error", "No se pudo guardar el token", api.errorMessage(e));
    } finally {
      setBusy(null);
    }
  };

  const deleteToken = async () => {
    setBusy("deleteToken");
    try {
      await api.syncDeleteToken();
      setConfirmDeleteToken(false);
      toast("success", "Token eliminado", "Se borró del Administrador de credenciales de Windows.");
      await refresh(true, true);
    } catch (e) {
      toast("error", "No se pudo eliminar el token", api.errorMessage(e));
    } finally {
      setBusy(null);
    }
  };

  const testConnection = async () => {
    if (dirty) { toast("warning", "Cambios sin guardar", "Guarda primero la configuración para probar la conexión con los datos actuales."); return; }
    setBusy("test");
    try {
      const res = await api.syncTestConnection();
      if (res.ok) toast("success", "Conexión correcta", String(res.message ?? ""));
      else toast("warning", "La conexión necesita atención", String(res.message ?? "Revisa el token y el repositorio."));
      await refresh(true);
    } catch (e) {
      toast("error", "No se pudo probar la conexión", api.errorMessage(e));
    } finally {
      setBusy(null);
    }
  };

  const enqueueAll = async () => {
    if (dirty) { toast("warning", "Cambios sin guardar", "Guarda primero la configuración; después podrás encolar los datos existentes."); return; }
    setBusy("enqueue");
    try {
      const res = await api.syncEnqueueAll();
      const queued = Number(res.queued ?? 0);
      toast(queued > 0 ? "success" : "info", queued > 0 ? "Datos encolados" : "Nada nuevo que encolar", queued > 0 ? `${queued} archivo(s) nuevo(s) en la cola secuencial.` : "Todos los archivos ya estaban sincronizados o las categorías elegidas no tienen datos.");
      await refresh(true);
    } catch (e) {
      toast("error", "No se pudo preparar la cola", api.errorMessage(e));
    } finally {
      setBusy(null);
    }
  };

  const processNow = async () => {
    if (dirty) { toast("warning", "Cambios sin guardar", "Guarda primero la configuración antes de sincronizar."); return; }
    setBusy("process");
    try {
      const res = await api.syncProcessNow();
      const message = String(res.message ?? "Sincronización finalizada.");
      const failed = Number(res.failed ?? 0);
      const processed = Number(res.processed ?? 0);
      if (res.busy) toast("info", "Sincronización en curso", message);
      else if (failed > 0) toast("warning", "Sincronización con incidencias", message);
      else if (processed > 0) toast("success", "Sincronización completada", message);
      else toast("info", "Cola al día", message);
      await refresh(false);
    } catch (e) {
      toast("error", "La sincronización falló", api.errorMessage(e));
      await refresh(true);
    } finally {
      setBusy(null);
    }
  };

  const retryFailed = async () => {
    setBusy("retry");
    try {
      const res = await api.syncRetryFailed();
      const n = Number(res.requeued ?? 0);
      toast(n > 0 ? "success" : "info", n > 0 ? "Reintentos programados" : "No hay fallidos", n > 0 ? `${n} trabajo(s) volvieron a la cola con contador a cero.` : "No hay trabajos fallidos que reintentar.");
      await refresh(true);
    } catch (e) {
      toast("error", "No se pudo reintentar", api.errorMessage(e));
    } finally {
      setBusy(null);
    }
  };

  const clearCompleted = async () => {
    setBusy("clear");
    try {
      const res = await api.syncClearCompleted();
      const n = Number(res.removed ?? 0);
      toast("success", "Cola limpiada", `${n} trabajo(s) completados eliminados de la cola (el historial se conserva).`);
      await refresh(true);
    } catch (e) {
      toast("error", "No se pudo limpiar la cola", api.errorMessage(e));
    } finally {
      setBusy(null);
    }
  };

  const deleteJob = async () => {
    if (!jobToDelete) return;
    setBusy("deleteJob");
    try {
      await api.syncDeleteJob(jobToDelete.id);
      setJobToDelete(null);
      toast("success", "Trabajo eliminado de la cola", "El archivo local y el remoto no se modifican.");
      await refresh(true);
    } catch (e) {
      toast("error", "No se pudo eliminar el trabajo", api.errorMessage(e));
    } finally {
      setBusy(null);
    }
  };

  const counts = st?.counts ?? {};
  const total = (counts.pending ?? 0) + (counts.running ?? 0) + (counts.done ?? 0) + (counts.failed ?? 0);
  const processing = !!st?.runtime.processing || busy === "process";
  const conn = st?.runtime.connection;
  const disabledActions = !!busy || processing;
  const savedEnabled = !!st?.config.enabled;

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <div className="eyebrow">Respaldo y publicación secuencial</div>
          <h1 className="page-title">Sincronización con GitHub</h1>
          <p className="page-subtitle">Cola persistente y secuencial: un archivo cada vez, con verificación de integridad, reintentos con espera progresiva y almacenamiento de archivos grandes en GitHub Releases.</p>
        </div>
        <div className="page-actions">
          <Badge tone={savedEnabled ? "success" : "neutral"} icon={<Cloud size={12} />}>{savedEnabled ? "Sincronización activada" : "Sincronización desactivada"}</Badge>
          <Badge tone={processing ? "accent" : "neutral"} icon={processing ? <Loader2 size={12} className="spin" /> : <Clock size={12} />}>{processing ? "Procesando cola" : "En espera"}</Badge>
        </div>
      </div>

      {(loading && !st) ? (
        <div className="card card-pad"><LoadingBlock label="Cargando estado de sincronización…" /></div>
      ) : !cfg || !st ? (
        <div className="card card-pad"><EmptyState icon={<Cloud size={22} />} title="No se pudo cargar la sincronización" text="Reintenta actualizar la página." /></div>
      ) : (
        <>
          {/* Panel superior de estado y acciones */}
          <div className="card card-pad mb-16" style={{ borderColor: processing ? "rgba(124,92,255,0.4)" : undefined }}>
            <div className="row-between wrap gap-12 mb-12">
              <div className="min-w-0 grow">
                <div className="row wrap gap-8">
                  <span className="bold soft row gap-6"><GitHubIcon size={16} /> {cfg.owner}/{cfg.repo}</span>
                  <Badge tone="neutral" icon={<GitBranch size={11} />}>{cfg.branch}</Badge>
                  <Badge tone={st.config.enabled ? "success" : "warning"}>{st.config.enabled ? "Activa" : "Desactivada"}</Badge>
                  {st.config.enabled && <Badge tone={st.config.autoSync ? "accent" : "neutral"}>{st.config.autoSync ? "Automática" : "Solo manual"}</Badge>}
                  <Badge tone={st.hasToken ? "success" : "danger"} icon={<KeyRound size={11} />}>{st.hasToken ? "Credenciales listas" : "Sin credenciales"}</Badge>
                </div>
                <div className="small muted mt-8">
                  {processing ? (st.runtime.message || "Procesando cola de sincronización…") : (st.runtime.message || (total === 0 ? "No hay trabajos en la cola. Guarda la configuración, encola tus datos y sincroniza." : `${total} trabajo(s) en la cola.`))}
                </div>
                {processing && <div className="mt-8"><ProgressBar value={total > 0 ? ((counts.done ?? 0) / Math.max(1, total)) * 100 : 0} animated /></div>}
              </div>
              <div className="row wrap gap-8">
                <button className="btn btn-sm" onClick={() => void refresh(false)} disabled={!!busy}><RefreshCw size={14} className={loading ? "spin" : ""} /> Actualizar</button>
                <button className="btn btn-sm" onClick={() => void enqueueAll()} disabled={disabledActions || !savedEnabled || dirty} title={!savedEnabled ? "Activa y guarda la sincronización primero" : dirty ? "Guarda la configuración primero" : "Escanear modelos, audios, textos, proyectos y configuración"}>{busy === "enqueue" ? <Loader2 size={14} className="spin" /> : <ListChecks size={14} />} Encolar datos existentes</button>
                <button className="btn btn-primary btn-sm" onClick={() => void processNow()} disabled={disabledActions || !savedEnabled || dirty || !st.hasToken} title={!st.hasToken ? "Configura credenciales de GitHub" : !savedEnabled ? "Activa la sincronización primero" : "Procesar la cola secuencialmente"}>{busy === "process" ? <Loader2 size={14} className="spin" /> : <Play size={14} />} Sincronizar ahora</button>
              </div>
            </div>
            {dirty && (
              <div className="alert alert-warning mb-12"><AlertTriangle size={17} /><div>Tienes cambios sin guardar en la configuración. Pulsa <b>Guardar configuración</b> para aplicarlos; hasta entonces las acciones de sincronización usan la configuración guardada.</div></div>
            )}
            {!st.hasToken && (
              <div className="alert alert-warning mb-12"><KeyRound size={17} /><div><b>Faltan credenciales de GitHub.</b> Guarda un token en la tarjeta «Token y autenticación» (se almacena en el Administrador de credenciales de Windows) o inicia sesión con GitHub CLI / Git Credential Manager. Sin credenciales no se sube nada.</div></div>
            )}
            {st.runtime.lastError && !processing && (
              <div className="alert alert-danger mb-12"><XCircle size={17} /><div className="break"><b>Último error:</b> {st.runtime.lastError}</div></div>
            )}
            <div className="grid grid-4 gap-10">
              <div className="count-tile"><Clock size={18} color="#fbbf24" /><div><div className="num">{counts.pending ?? 0}</div><div className="lbl">Pendientes</div></div></div>
              <div className="count-tile"><Loader2 size={18} color="#9b85ff" /><div><div className="num">{counts.running ?? 0}</div><div className="lbl">En curso</div></div></div>
              <div className="count-tile"><CheckCircle2 size={18} color="#34d399" /><div><div className="num">{counts.done ?? 0}</div><div className="lbl">Completados</div></div></div>
              <div className="count-tile"><XCircle size={18} color="#fb7185" /><div><div className="num">{counts.failed ?? 0}</div><div className="lbl">Fallidos</div></div></div>
            </div>
            <div className="row wrap gap-8 mt-12">
              <button className="btn btn-xs" onClick={() => void retryFailed()} disabled={disabledActions || (counts.failed ?? 0) === 0}><RotateCcw size={12} /> Reintentar fallidos ({counts.failed ?? 0})</button>
              <button className="btn btn-xs" onClick={() => void clearCompleted()} disabled={disabledActions || (counts.done ?? 0) === 0}><Trash2 size={12} /> Limpiar completados ({counts.done ?? 0})</button>
              {st.runtime.lastSuccessAt && <span className="small faint row gap-6" style={{ marginLeft: "auto" }}><CheckCircle2 size={13} color="#34d399" /> Última sincronización correcta: {formatDateTime(st.runtime.lastSuccessAt)}</span>}
            </div>
          </div>

          <div className="grid" style={{ gridTemplateColumns: "minmax(0, 1.02fr) minmax(0, 0.98fr)" }}>
            {/* Configuración y token */}
            <div className="flex-col gap-16">
              <div className="card card-pad">
                <div className="card-header">
                  <div>
                    <h3 className="card-title"><Cloud size={16} /> Configuración de sincronización</h3>
                    <div className="card-subtitle">Repositorio, rama, categorías y estrategia de archivos grandes.</div>
                  </div>
                  {dirty && <Badge tone="warning">Cambios sin guardar</Badge>}
                </div>
                <div className="flex-col gap-12">
                  <div className="card-inset row-between wrap gap-10">
                    <Toggle checked={cfg.enabled} onChange={(v) => updateCfg("enabled", v)} label={<span><b className="soft">Activar sincronización con GitHub</b><div className="xsmall faint" style={{ fontWeight: 400 }}>Si está desactivada, no se encola ni se transmite nada.</div></span>} />
                  </div>
                  <div className="card-inset row-between wrap gap-10">
                    <Toggle checked={cfg.autoSync} onChange={(v) => updateCfg("autoSync", v)} label={<span><b className="soft">Sincronización automática secuencial</b><div className="xsmall faint" style={{ fontWeight: 400 }}>Procesa la cola en segundo plano cuando hay trabajos pendientes. Desactívala para sincronizar solo manualmente.</div></span>} />
                  </div>
                  <div className="form-grid">
                    <div className="field">
                      <label className="field-label">Cuenta / propietario de GitHub *</label>
                      <input className="input" value={cfg.owner} onChange={(e) => updateCfg("owner", e.target.value)} placeholder="usuario u organización" disabled={!!busy} />
                    </div>
                    <div className="field">
                      <label className="field-label">Repositorio *</label>
                      <input className="input" value={cfg.repo} onChange={(e) => updateCfg("repo", e.target.value)} placeholder="nombre-del-repositorio" disabled={!!busy} />
                    </div>
                    <div className="field">
                      <label className="field-label">Rama *</label>
                      <input className="input" value={cfg.branch} onChange={(e) => updateCfg("branch", e.target.value)} placeholder="main" disabled={!!busy} />
                      <div className="field-hint">Si la rama no existe, se creará desde la rama por defecto al sincronizar.</div>
                    </div>
                    <div className="field">
                      <label className="field-label">Etiqueta del release de datos *</label>
                      <input className="input" value={cfg.releaseTag} onChange={(e) => updateCfg("releaseTag", e.target.value)} placeholder="par2rvc-sync-assets" disabled={!!busy} />
                      <div className="field-hint">Release (pre-release) donde se adjuntan los archivos grandes.</div>
                    </div>
                    <div className="field col-span-2">
                      <label className="field-label">Umbral de archivo grande: {cfg.largeFileThresholdMb} MB</label>
                      <div className="slider-row">
                        <input type="range" className="slider" min={1} max={100} step={1} value={cfg.largeFileThresholdMb} style={{ ["--fill" as string]: `${((cfg.largeFileThresholdMb - 1) / 99) * 100}%` }} onChange={(e) => updateCfg("largeFileThresholdMb", Number(e.target.value))} disabled={!!busy} />
                        <span className="slider-val">{cfg.largeFileThresholdMb} MB</span>
                      </div>
                      <div className="field-hint">Archivos por encima de este tamaño se suben como recursos del release (GitHub Releases); los demás se confirman en la rama mediante la API. Nunca se usa Git convencional para binarios grandes.</div>
                    </div>
                  </div>
                  <div>
                    <div className="field-label mb-8">Categorías a sincronizar</div>
                    <div className="checkbox-cards">
                      {CATEGORY_META.map((cat) => {
                        const checked = cfg.include.includes(cat.id);
                        return (
                          <label key={cat.id} className={`check-card ${checked ? "checked" : ""}`}>
                            <input type="checkbox" checked={checked} onChange={() => toggleCategory(cat.id)} disabled={!!busy} />
                            <span><div className="check-card-title">{cat.title}</div><div className="check-card-desc">{cat.desc}</div></span>
                          </label>
                        );
                      })}
                    </div>
                  </div>
                  <Alert tone="info" title="Privacidad y seguridad">
                    <div>Se recomienda un <b>repositorio privado</b>: los modelos y audios pueden ser datos sensibles. Par2 RVC nunca sube tokens, contraseñas, archivos temporales, registros ni rutas locales. Solo se sube lo que encoles explícitamente y en las categorías marcadas. Un repositorio público expondría los archivos sincronizados a cualquiera.</div>
                  </Alert>
                  <button className="btn btn-primary btn-block" onClick={() => void saveConfig()} disabled={!!busy || !dirty}>
                    {busy === "save" ? <Loader2 size={15} className="spin" /> : <Save size={15} />} {dirty ? "Guardar configuración" : "Configuración guardada"}
                  </button>
                </div>
              </div>

              <div className="card card-pad">
                <div className="card-header">
                  <div>
                    <h3 className="card-title"><KeyRound size={16} /> Token y autenticación</h3>
                    <div className="card-subtitle">El token nunca se muestra de vuelta ni se guarda en SQLite.</div>
                  </div>
                  <Badge tone={st.hasToken ? "success" : "warning"} icon={<Lock size={11} />}>{st.hasToken ? "Token disponible" : "Sin token"}</Badge>
                </div>
                <div className="flex-col gap-12">
                  {st.hasToken ? (
                    <div className="alert alert-success"><ShieldCheck size={17} /><div><b>Credenciales detectadas.</b> Origen: {st.tokenSource ?? "desconocido"}. El valor permanece oculto.</div></div>
                  ) : (
                    <div className="alert alert-warning"><AlertTriangle size={17} /><div>No hay token guardado. Puedes guardar un token de acceso personal (fine-grained o classic con permiso de contenidos en el repositorio) abajo, o usar GitHub CLI / Git Credential Manager si ya tienes sesión iniciada en este equipo.</div></div>
                  )}
                  <div className="field">
                    <label className="field-label">Guardar token de GitHub <span className="optional">secreto, no se vuelve a mostrar</span></label>
                    <div className="input-with-btn">
                      <input className="input mono" type={showToken ? "text" : "password"} value={tokenInput} onChange={(e) => setTokenInput(e.target.value)} placeholder="github_pat_… o ghp_…" autoComplete="off" spellCheck={false} disabled={!!busy} onKeyDown={(e) => { if (e.key === "Enter") void saveToken(); }} />
                      <button className="btn btn-sm btn-icon" onClick={() => setShowToken((v) => !v)} title={showToken ? "Ocultar" : "Mostrar"}>{showToken ? <EyeOff size={14} /> : <Eye size={14} />}</button>
                      <button className="btn btn-primary" onClick={() => void saveToken()} disabled={!!busy || !tokenInput.trim()}>{busy === "token" ? <Loader2 size={14} className="spin" /> : <Save size={14} />} Guardar</button>
                    </div>
                    <div className="field-hint">Se guarda en el Administrador de credenciales de Windows mediante keyring. El token necesita permiso de <b>Contents: Read and write</b> sobre el repositorio (y crear releases). No se escribe en el repositorio ni en la base de datos.</div>
                  </div>
                  <div className="row wrap gap-8">
                    <button className="btn btn-sm" onClick={() => void testConnection()} disabled={disabledActions || dirty || !st.hasToken}>{busy === "test" ? <Loader2 size={14} className="spin" /> : <ShieldCheck size={14} />} Probar conexión</button>
                    {st.hasToken && <button className="btn btn-sm btn-danger" onClick={() => setConfirmDeleteToken(true)} disabled={disabledActions}><Trash2 size={14} /> Eliminar token</button>}
                    <button className="btn btn-sm btn-ghost" onClick={() => navigate("settings")}><Info size={14} /> Ajustes del motor</button>
                  </div>
                  {conn && (
                    <div className={`alert ${conn.ok ? "alert-success" : "alert-danger"}`}>
                      {conn.ok ? <CheckCircle2 size={17} /> : <XCircle size={17} />}
                      <div className="grow">
                        <div className="alert-title">{conn.ok ? `Conexión correcta como ${conn.login}` : "Problema de conexión"}</div>
                        <div className="break">{conn.message}</div>
                        {conn.ok && (
                          <div className="row wrap gap-6 mt-8">
                            <Badge tone="neutral">Repositorio: {conn.repo}</Badge>
                            <Badge tone={conn.private ? "success" : "warning"}>{conn.private ? "Privado" : "Público — revisa la privacidad"}</Badge>
                            <Badge tone={conn.canPush ? "success" : "danger"}>{conn.canPush ? "Permiso de escritura" : "Sin permiso de escritura"}</Badge>
                            <Badge tone={conn.branchExists ? "success" : "info"}>{conn.branchExists ? `Rama ${conn.branch} lista` : `Rama ${conn.branch}: se creará al sincronizar`}</Badge>
                            {conn.scopes ? <Badge tone="neutral">Scopes: {conn.scopes || "fine-grained"}</Badge> : null}
                          </div>
                        )}
                      </div>
                    </div>
                  )}
                  {!st.config.enabled && (
                    <div className="field-hint">La conexión se puede probar sin activar la sincronización; no se enviará ningún archivo hasta que la actives, encole datos y sincronices.</div>
                  )}
                </div>
              </div>
            </div>

            {/* Estado, historial y funcionamiento */}
            <div className="flex-col gap-16">
              <div className="card card-pad">
                <div className="card-header">
                  <div>
                    <h3 className="card-title"><Upload size={16} /> Estado de la cola y del proceso</h3>
                    <div className="card-subtitle">Un único trabajador procesa la cola en orden (id ascendente): nunca hay dos publicaciones simultáneas.</div>
                  </div>
                </div>
                <div className="kv-grid">
                  <div className="kv"><div className="kv-label">Estado</div><div className="kv-value">{processing ? "Procesando…" : total === 0 ? "Cola vacía" : "En espera"}</div></div>
                  <div className="kv"><div className="kv-label">Total en cola</div><div className="kv-value">{total}</div></div>
                  <div className="kv"><div className="kv-label">Modo</div><div className="kv-value">{st.config.autoSync ? "Automático + manual" : "Solo manual"}</div></div>
                  <div className="kv"><div className="kv-label">Última actualización</div><div className="kv-value">{st.runtime.updatedAt ? timeAgo(st.runtime.updatedAt) : "—"}</div></div>
                </div>
                <div className="divider" />
                <div className="small faint">
                  <b className="soft">Proceso secuencial:</b> detectar cambio → registrar en la cola → identificar archivos → comprobar integridad (SHA-256) → subir (API de contenidos o release) → verificar el resultado remoto → registrar éxito → continuar con el siguiente. Ante un error de red o del servidor se conserva el trabajo local y se reintenta con espera progresiva (5 s, 10 s, 20 s… hasta 1 h, máximo 6 intentos); los errores permanentes quedan como fallidos para reintento manual.
                </div>
              </div>

              <div className="card card-pad">
                <div className="card-header">
                  <div>
                    <h3 className="card-title"><Clock size={16} /> Historial de sincronización</h3>
                    <div className="card-subtitle">Últimos intentos con su resultado y duración.</div>
                  </div>
                  <Badge tone="neutral">{st.history.length}</Badge>
                </div>
                {st.history.length === 0 ? (
                  <EmptyState icon={<Clock size={20} />} title="Sin intentos todavía" text="Cuando la cola procese archivos verás aquí cada subida, verificación o error." />
                ) : (
                  <div className="list-stack" style={{ maxHeight: 330, overflowY: "auto", paddingRight: 2 }}>
                    {st.history.map((h) => (
                      <div key={h.id} className="tl-item" style={{ padding: "8px 2px" }}>
                        <div className={`tl-dot ${h.status === "success" ? "success" : "error"}`}>{h.status === "success" ? <CheckCircle2 size={14} /> : <XCircle size={14} />}</div>
                        <div className="tl-main">
                          <div className="row wrap gap-6">
                            <span className="tl-title">{h.status === "success" ? "Subida correcta" : "Error de subida"}</span>
                            <Badge tone={h.status === "success" ? "success" : "danger"}>{h.status === "success" ? "Éxito" : "Fallido"}</Badge>
                            <span className="xsmall faint mono">#{h.queueId ?? "—"} · {h.durationMs} ms</span>
                          </div>
                          <div className="tl-detail selectable break">{h.detail}</div>
                          <div className="tl-meta"><span>{formatDateTime(h.createdAt)}</span><span>·</span><span>{timeAgo(h.createdAt)}</span></div>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            </div>
          </div>

          {/* Cola persistente */}
          <div className="card card-pad mt-16">
            <div className="card-header">
              <div>
                <h3 className="card-title"><ListChecks size={16} /> Cola persistente de sincronización</h3>
                <div className="card-subtitle">Cada fila es un archivo o exportación JSON. La cola sobrevive a reinicios y se recupera tras cierres inesperados.</div>
              </div>
              <Badge tone="neutral">{st.jobs.length} trabajo(s)</Badge>
            </div>
            {st.jobs.length === 0 ? (
              <EmptyState icon={<ListChecks size={22} />} title="La cola está vacía" text="Guarda la configuración con la sincronización activada y pulsa «Encolar datos existentes» para preparar modelos, audios, textos, proyectos y configuración exportable. Los cambios futuros se encolarán automáticamente." />
            ) : (
              <div className="table-wrap">
                <table className="table">
                  <thead>
                    <tr>
                      <th>#</th>
                      <th>Archivo remoto</th>
                      <th>Categoría</th>
                      <th>Estado</th>
                      <th>Intentos</th>
                      <th>Tamaño</th>
                      <th>Actualizado</th>
                      <th>Último error</th>
                      <th></th>
                    </tr>
                  </thead>
                  <tbody>
                    {st.jobs.map((job) => (
                      <tr key={job.id}>
                        <td className="mono faint">{job.id}</td>
                        <td>
                          <div className="row gap-6"><FileText size={13} color="#9b85ff" /><span className="soft break" style={{ maxWidth: 280, display: "inline-block" }} title={job.remotePath}>{job.remotePath.replace(/^par2rvc\//, "")}</span></div>
                          <div className="xsmall faint break" title={job.localPath}>{baseName(job.localPath)}</div>
                        </td>
                        <td><Badge tone="neutral">{categoryLabel(job.category)}</Badge></td>
                        <td>
                          <Badge tone={statusTone(job.status)}>{statusLabel(job.status)}</Badge>
                          {job.status === "pending" && job.nextAttemptAt && <div className="xsmall faint mt-4">Reintento: {formatDateTime(job.nextAttemptAt)}</div>}
                        </td>
                        <td className="mono">{job.attempts}</td>
                        <td className="mono">{formatBytes(job.sizeBytes)}</td>
                        <td className="small">{timeAgo(job.updatedAt)}</td>
                        <td className="small" style={{ maxWidth: 260 }}><span className={job.lastError ? "break" : "faint"}>{job.lastError ? job.lastError : "—"}</span></td>
                        <td>
                          <button className="btn btn-xs btn-ghost btn-icon" onClick={() => setJobToDelete(job)} disabled={job.status === "running" || disabledActions} title="Quitar de la cola"><Trash2 size={13} /></button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            <div className="divider" />
            <div className="row wrap gap-16 small faint">
              <span className="row gap-6"><GitHubIcon size={14} /> Archivos pequeños: API de contenidos en <span className="mono">par2rvc/…</span> de la rama.</span>
              <span className="row gap-6"><Upload size={14} /> Archivos grandes: GitHub Releases (etiqueta <span className="mono">{cfg.releaseTag}</span>).</span>
              <span className="row gap-6"><FileText size={14} /> Manifiesto: <span className="mono">par2rvc/manifest.json</span> con SHA-256 y ubicación de cada archivo.</span>
            </div>
          </div>

          {st.activity.length > 0 && (
            <div className="card card-pad mt-16">
              <div className="card-header">
                <div>
                  <h3 className="card-title"><Info size={16} /> Actividad reciente de sincronización</h3>
                  <div className="card-subtitle">Últimos eventos registrados por el módulo de sincronización.</div>
                </div>
                <button className="btn btn-sm btn-ghost" onClick={() => navigate("history")}>Ver historial completo</button>
              </div>
              <div className="timeline">
                {st.activity.slice(0, 6).map((a) => (
                  <div key={a.id} className="tl-item">
                    <div className={`tl-dot ${a.level === "error" ? "error" : a.level === "warning" ? "warning" : a.level === "success" ? "success" : ""}`}>{a.level === "error" || a.level === "warning" ? <AlertTriangle size={14} /> : <CheckCircle2 size={14} />}</div>
                    <div className="tl-main">
                      <div className="tl-title">{a.action}</div>
                      <div className="tl-detail selectable break">{a.detail}</div>
                      <div className="tl-meta"><span>{formatDateTime(a.createdAt)}</span><span>·</span><span>{timeAgo(a.createdAt)}</span></div>
                    </div>
                  </div>
                ))}
              </div>
            </div>
          )}
        </>
      )}

      <ConfirmDialog
        open={confirmDeleteToken}
        title="¿Eliminar el token de GitHub?"
        tone="danger"
        confirmLabel="Eliminar token"
        busy={busy === "deleteToken"}
        onConfirm={() => void deleteToken()}
        onCancel={() => setConfirmDeleteToken(false)}
      >
        <p className="muted mb-0">Se borrará el token del Administrador de credenciales de Windows. La configuración de sincronización y los archivos locales no se modifican. Si usas Git Credential Manager o GitHub CLI, podrían seguir aportando credenciales alternativas.</p>
      </ConfirmDialog>

      <ConfirmDialog
        open={!!jobToDelete}
        title="¿Quitar el trabajo de la cola?"
        tone="danger"
        confirmLabel="Quitar de la cola"
        busy={busy === "deleteJob"}
        onConfirm={() => void deleteJob()}
        onCancel={() => setJobToDelete(null)}
      >
        {jobToDelete && (
          <p className="muted mb-0">Se eliminará el trabajo <b className="mono">#{jobToDelete.id}</b> ({jobToDelete.remotePath}) de la cola. El archivo local no se borra y lo ya subido a GitHub no se modifica. Si el archivo sigue existiendo, podrás volver a encolarlo.</p>
        )}
      </ConfirmDialog>
    </div>
  );
}
