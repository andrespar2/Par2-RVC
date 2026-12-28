import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  KeyRound,
  List,
  Loader2,
  Lock,
  LogOut,
  Power,
  RefreshCw,
  ShieldCheck,
  UserPlus,
  XCircle,
} from "lucide-react";
import * as api from "../api";
import { useApp } from "../state/AppContext";
import type { ActivationStatus, ProcessRecord } from "../types";
import { activationInfo } from "../activation";
import { formatDateTime } from "../utils";
import { Alert, Badge, ConfirmDialog, Modal } from "./ui";

const DURATION_PRESETS = [7, 15, 30, 60, 90, 180, 365];

function processStateLabel(state: string): string {
  switch (state) {
    case "pending": return "Pendiente";
    case "starting": return "Iniciando";
    case "running": return "En ejecución";
    case "paused": return "Pausado";
    case "finishing": return "Finalizando";
    case "finished": return "Finalizado";
    case "error": return "Error";
    default: return state;
  }
}

function processTone(state: string): "success" | "warning" | "danger" | "info" | "neutral" | "accent" {
  switch (state) {
    case "finished": return "success";
    case "error": return "danger";
    case "running": case "starting": return "accent";
    case "paused": return "warning";
    default: return "neutral";
  }
}

/**
 * Panel de administración local y activación temporal offline.
 * Se abre de forma discreta con Ctrl+Alt+Shift+A o triple clic en la versión/Acerca de.
 * Nunca muestra ni registra contraseñas.
 */
export function AdminPanel() {
  const { activation, refreshActivation, closeAdmin, toast, system } = useApp();
  const [status, setStatus] = useState<ActivationStatus | null>(activation);
  const [token, setToken] = useState<string | null>(null);
  const tokenRef = useRef<string | null>(null);
  const [processes, setProcesses] = useState<ProcessRecord[]>([]);
  const [procLoading, setProcLoading] = useState(false);

  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [authBusy, setAuthBusy] = useState(false);
  const [authError, setAuthError] = useState<string | null>(null);

  const [days, setDays] = useState("30");
  const [actionBusy, setActionBusy] = useState<string | null>(null);
  const [confirmDeactivate, setConfirmDeactivate] = useState(false);
  const [currentPassword, setCurrentPassword] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [confirmNewPassword, setConfirmNewPassword] = useState("");

  const applyToken = useCallback((next: string | null) => {
    tokenRef.current = next;
    setToken(next);
  }, []);

  useEffect(() => {
    let alive = true;
    void refreshActivation().then((st) => {
      if (alive && st) setStatus(st);
    });
    return () => { alive = false; };
  }, [refreshActivation]);

  useEffect(() => {
    if (activation) setStatus(activation);
  }, [activation]);

  // Al cerrar el panel (desmontar) se invalida la sesión de administración en memoria.
  useEffect(() => () => {
    const t = tokenRef.current;
    if (t) void api.adminLogout(t).catch(() => undefined);
  }, []);

  const isSessionError = (msg: string) =>
    msg.toLowerCase().includes("sesión") || msg.toLowerCase().includes("sesion") || msg.toLowerCase().includes("caducada");

  const handleAdminError = useCallback((title: string, err: unknown) => {
    const msg = api.errorMessage(err);
    if (isSessionError(msg)) {
      applyToken(null);
      setAuthError("La sesión de administración caducó. Vuelve a iniciar sesión.");
    }
    toast("error", title, msg);
  }, [applyToken, toast]);

  const loadProcesses = useCallback(async (silent = false) => {
    const t = tokenRef.current;
    if (!t) return;
    if (!silent) setProcLoading(true);
    try {
      setProcesses(await api.adminProcesses(t));
    } catch (e) {
      const msg = api.errorMessage(e);
      if (isSessionError(msg)) {
        applyToken(null);
        setAuthError("La sesión de administración caducó. Vuelve a iniciar sesión.");
      } else if (!silent) {
        toast("warning", "No se pudo actualizar la lista de procesos", msg);
      }
    } finally {
      if (!silent) setProcLoading(false);
    }
  }, [applyToken, toast]);

  useEffect(() => {
    if (!token) return;
    void loadProcesses(true);
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") void loadProcesses(true);
    }, 3000);
    return () => window.clearInterval(timer);
  }, [token, loadProcesses]);

  const initialized = status?.adminInitialized ?? activation?.adminInitialized ?? false;
  const info = activationInfo(status?.state ?? activation?.state ?? "unactivated");

  const submitAuth = async (e?: FormEvent) => {
    e?.preventDefault();
    if (authBusy) return;
    setAuthError(null);
    const user = username.trim();
    if (!user) { setAuthError("Escribe el usuario administrador."); return; }
    if (!password) { setAuthError("Escribe la contraseña."); return; }
    if (!initialized) {
      if (password.length < 10) {
        setAuthError("La contraseña inicial debe tener al menos 10 caracteres.");
        return;
      }
      if (password !== confirmPassword) {
        setAuthError("Las dos contraseñas no coinciden.");
        return;
      }
    }
    setAuthBusy(true);
    try {
      const res = initialized
        ? await api.adminLogin(user, password)
        : await api.adminSetup(user, password);
      applyToken(res.token);
      setStatus(res.status);
      setProcesses(res.processes);
      setPassword("");
      setConfirmPassword("");
      const st = await refreshActivation();
      if (st) setStatus(st);
      toast(
        "success",
        initialized ? "Sesión de administrador iniciada" : "Administrador local inicializado",
        initialized
          ? "Panel de administración desbloqueado para esta sesión."
          : "Las credenciales se guardaron en este equipo con Argon2id y DPAPI.",
      );
    } catch (err) {
      setAuthError(api.errorMessage(err));
    } finally {
      setAuthBusy(false);
    }
  };

  const activate = async () => {
    if (!token) return;
    const parsed = Number(days.trim());
    if (!Number.isInteger(parsed) || parsed < 1 || parsed > 3650) {
      toast("warning", "Duración no válida", "Introduce un número entero de días entre 1 y 3650 (por ejemplo 7, 30 o 90).");
      return;
    }
    setActionBusy("activate");
    try {
      const st = await api.adminActivate(token, parsed);
      setStatus(st);
      const ctx = await refreshActivation();
      if (ctx) setStatus(ctx);
      await loadProcesses(true);
      toast(
        "success",
        "Activación aplicada",
        st.expiresAt ? `Válida durante ${parsed} día(s). Vence: ${formatDateTime(st.expiresAt)}.` : "La activación quedó guardada en este equipo.",
      );
    } catch (err) {
      handleAdminError("No se pudo activar", err);
    } finally {
      setActionBusy(null);
    }
  };

  const deactivate = async () => {
    if (!token) return;
    setConfirmDeactivate(false);
    setActionBusy("deactivate");
    try {
      const st = await api.adminDeactivate(token);
      setStatus(st);
      const ctx = await refreshActivation();
      if (ctx) setStatus(ctx);
      toast("success", "Activación desactivada", "Las funciones protegidas quedan bloqueadas; los datos del usuario se conservan.");
    } catch (err) {
      handleAdminError("No se pudo desactivar", err);
    } finally {
      setActionBusy(null);
    }
  };

  const changePassword = async () => {
    if (!token) return;
    if (!currentPassword) {
      toast("warning", "Falta la contraseña actual", "Escribe tu contraseña actual del administrador.");
      return;
    }
    if (newPassword.length < 10) {
      toast("warning", "Contraseña demasiado corta", "La nueva contraseña debe tener al menos 10 caracteres.");
      return;
    }
    if (newPassword !== confirmNewPassword) {
      toast("warning", "Las contraseñas no coinciden", "Repite la nueva contraseña correctamente.");
      return;
    }
    setActionBusy("password");
    try {
      await api.adminChangePassword(token, currentPassword, newPassword);
      setCurrentPassword("");
      setNewPassword("");
      setConfirmNewPassword("");
      toast("success", "Contraseña actualizada", "Se guardó un nuevo hash Argon2id con sal aleatoria, protegido con DPAPI.");
    } catch (err) {
      handleAdminError("No se pudo cambiar la contraseña", err);
    } finally {
      setActionBusy(null);
    }
  };

  const logout = async () => {
    const t = tokenRef.current;
    applyToken(null);
    setProcesses([]);
    setCurrentPassword("");
    setNewPassword("");
    setConfirmNewPassword("");
    setAuthError(null);
    if (t) {
      try { await api.adminLogout(t); } catch { /* la sesión es local y caduca sola */ }
    }
  };

  const close = async () => {
    const t = tokenRef.current;
    applyToken(null);
    if (t) {
      try { await api.adminLogout(t); } catch { /* ignorar */ }
    }
    closeAdmin();
  };

  const adminInitializedLabel = initialized ? "Inicializado" : "Sin inicializar";

  return (
    <>
      <Modal
        open
        title="Administración local"
        subtitle={`Par2 RVC v${system?.appVersion ?? "1.0.0-beta.2"} · Desarrollado por: andrespar2`}
        onClose={() => {
          if (confirmDeactivate) setConfirmDeactivate(false);
          else void close();
        }}
        size="lg"
      >
        {!token ? (
          <div className="flex-col gap-12">
            <div className="admin-status-strip">
              <div className="row gap-8 wrap">
                <Badge tone={info.tone}>{info.label}</Badge>
                <Badge tone={initialized ? "success" : "warning"}>{adminInitializedLabel}</Badge>
                {status?.expiresAt && <span className="xsmall faint">Vence: {formatDateTime(status.expiresAt)}</span>}
              </div>
              <div className="xsmall muted">{status?.message || "Comprobando estado de activación…"}</div>
            </div>

            {!initialized && (
              <Alert tone="info" title="Primera configuración local del administrador">
                <div className="small">
                  Estas credenciales se guardan únicamente en este equipo como un hash <b>Argon2id</b> con sal aleatoria,
                  cifrado con <b>DPAPI</b> de Windows. Nunca se muestran ni se incluyen en la aplicación. No se restablecen
                  automáticamente al actualizar. Tras 5 intentos fallidos el acceso se bloquea temporalmente.
                </div>
              </Alert>
            )}
            {initialized && (
              <div className="xsmall muted">
                Introduce el usuario y la contraseña del administrador local. Tras 5 intentos fallidos el acceso se bloquea durante 5 minutos.
              </div>
            )}

            <form className="flex-col gap-12" onSubmit={(e) => void submitAuth(e)}>
              <div className="field">
                <label className="field-label" htmlFor="admin-username">Usuario administrador</label>
                <input
                  id="admin-username"
                  className="input"
                  value={username}
                  onChange={(e) => setUsername(e.target.value)}
                  autoComplete="off"
                  spellCheck={false}
                  placeholder="Usuario"
                  disabled={authBusy}
                />
              </div>
              <div className="field">
                <label className="field-label" htmlFor="admin-password">Contraseña</label>
                <input
                  id="admin-password"
                  className="input"
                  type="password"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  autoComplete="new-password"
                  placeholder="Contraseña"
                  disabled={authBusy}
                />
              </div>
              {!initialized && (
                <div className="field">
                  <label className="field-label" htmlFor="admin-password2">Repetir contraseña</label>
                  <input
                    id="admin-password2"
                    className="input"
                    type="password"
                    value={confirmPassword}
                    onChange={(e) => setConfirmPassword(e.target.value)}
                    autoComplete="new-password"
                    placeholder="Repite la contraseña"
                    disabled={authBusy}
                  />
                  <div className="field-hint">Mínimo 10 caracteres. Podrás cambiarla después desde este panel.</div>
                </div>
              )}
              {authError && (
                <div className="alert alert-danger" role="alert">
                  <XCircle size={17} />
                  <div className="break">{authError}</div>
                </div>
              )}
              <div className="row gap-8" style={{ justifyContent: "flex-end" }}>
                <button type="button" className="btn" onClick={() => void close()} disabled={authBusy}>Cerrar</button>
                <button type="submit" className="btn btn-primary" disabled={authBusy}>
                  {authBusy ? <Loader2 size={15} className="spin" /> : initialized ? <Lock size={15} /> : <UserPlus size={15} />}
                  {initialized ? "Iniciar sesión" : "Inicializar administrador"}
                </button>
              </div>
            </form>
            <div className="admin-hint">
              <ShieldCheck size={14} /> Activación y administración 100 % locales · sin servidores ni conexión a Internet
            </div>
          </div>
        ) : (
          <div className="flex-col gap-16">
            <div className="admin-status-strip">
              <div className="row-between gap-8 wrap">
                <div className="row gap-8 wrap">
                  <Badge tone={info.tone}>{info.label}</Badge>
                  <Badge tone="accent">Sesión de administrador</Badge>
                  {status?.usable && <span className="xsmall faint">Restante: {status.remainingText}</span>}
                </div>
                <div className="row gap-8">
                  <button className="btn btn-sm" onClick={() => void loadProcesses()} disabled={procLoading}>
                    {procLoading ? <Loader2 size={14} className="spin" /> : <RefreshCw size={14} />} Actualizar
                  </button>
                  <button className="btn btn-sm" onClick={() => void logout()}><LogOut size={14} /> Cerrar sesión</button>
                </div>
              </div>
              <div className="xsmall muted">{status?.message}</div>
            </div>

            <div className="admin-grid">
              <div className="card card-pad">
                <div className="card-header">
                  <div>
                    <h3 className="card-title"><Clock size={16} /> Activación temporal</h3>
                    <div className="card-subtitle">Offline · se cuenta desde la fecha actual del equipo</div>
                  </div>
                </div>
                <div className="kv-grid mb-12">
                  <div className="kv"><div className="kv-label">Estado</div><div className="kv-value"><Badge tone={info.tone}>{info.label}</Badge></div></div>
                  <div className="kv"><div className="kv-label">Duración</div><div className="kv-value">{status?.durationDays != null ? `${status.durationDays} día(s)` : "—"}</div></div>
                  <div className="kv"><div className="kv-label">Activada</div><div className="kv-value">{status?.activatedAt ? formatDateTime(status.activatedAt) : "—"}</div></div>
                  <div className="kv"><div className="kv-label">Vence</div><div className="kv-value">{status?.expiresAt ? formatDateTime(status.expiresAt) : "—"}</div></div>
                  <div className="kv"><div className="kv-label">Tiempo restante</div><div className="kv-value">{status?.usable ? status.remainingText : status?.state === "expired" ? "Vencida" : "—"}</div></div>
                  <div className="kv"><div className="kv-label">Ancla de tiempo</div><div className="kv-value">{status?.maxSeenAt ? formatDateTime(status.maxSeenAt) : "—"}</div></div>
                </div>

                {(status?.state === "corrupt" || status?.state === "clock_rollback" || status?.state === "expired" || status?.state === "inactive") && (
                  <Alert tone="warning" title={status.state === "corrupt" ? "Recuperación de activación" : status.state === "clock_rollback" ? "Reloj del sistema" : "Funciones bloqueadas"}>
                    <div className="small">
                      {status.state === "clock_rollback"
                        ? "Ajusta la fecha/hora de Windows. Como administrador también puedes establecer una activación nueva para actualizar el ancla."
                        : "Los datos del usuario se conservan. Establecer una nueva activación crea una revisión nueva y repara el estado."}
                    </div>
                  </Alert>
                )}

                <div className="field mt-12">
                  <label className="field-label">Duración de la activación (días)</label>
                  <div className="row wrap gap-6 mb-8">
                    {DURATION_PRESETS.map((d) => (
                      <button
                        key={d}
                        type="button"
                        className={`btn btn-sm ${days === String(d) ? "btn-primary" : ""}`}
                        onClick={() => setDays(String(d))}
                        disabled={!!actionBusy}
                      >
                        {d} días
                      </button>
                    ))}
                  </div>
                  <input
                    className="input"
                    type="number"
                    min={1}
                    max={3650}
                    step={1}
                    value={days}
                    onChange={(e) => setDays(e.target.value)}
                    disabled={!!actionBusy}
                    aria-label="Duración personalizada en días"
                  />
                  <div className="field-hint">Elige un valor predefinido o escribe una cantidad personalizada entera entre 1 y 3650 días. Renovar reinicia el periodo desde ahora.</div>
                </div>

                <div className="row wrap gap-8 mt-12">
                  <button className="btn btn-primary" onClick={() => void activate()} disabled={!!actionBusy}>
                    {actionBusy === "activate" ? <Loader2 size={15} className="spin" /> : <ShieldCheck size={15} />}
                    {status?.usable ? "Renovar activación" : "Activar"}
                  </button>
                  <button className="btn btn-danger" onClick={() => setConfirmDeactivate(true)} disabled={!!actionBusy || !status?.usable}>
                    {actionBusy === "deactivate" ? <Loader2 size={15} className="spin" /> : <Power size={15} />} Desactivar
                  </button>
                </div>
                <div className="field-hint mt-10">
                  Protección offline: archivos cifrados con DPAPI, revisión monotónica y ancla de tiempo. No es una protección inviolable frente a un atacante con control del ejecutable, del reloj o de la cuenta de Windows.
                </div>
              </div>

              <div className="card card-pad">
                <div className="card-header">
                  <div>
                    <h3 className="card-title"><KeyRound size={16} /> Cambiar contraseña</h3>
                    <div className="card-subtitle">Solo se guarda el hash Argon2id protegido con DPAPI</div>
                  </div>
                </div>
                <div className="flex-col gap-12">
                  <div className="field">
                    <label className="field-label" htmlFor="admin-current-password">Contraseña actual</label>
                    <input
                      id="admin-current-password"
                      className="input"
                      type="password"
                      value={currentPassword}
                      onChange={(e) => setCurrentPassword(e.target.value)}
                      autoComplete="current-password"
                      disabled={actionBusy === "password"}
                    />
                  </div>
                  <div className="field">
                    <label className="field-label" htmlFor="admin-new-password">Nueva contraseña</label>
                    <input
                      id="admin-new-password"
                      className="input"
                      type="password"
                      value={newPassword}
                      onChange={(e) => setNewPassword(e.target.value)}
                      autoComplete="new-password"
                      disabled={actionBusy === "password"}
                    />
                  </div>
                  <div className="field">
                    <label className="field-label" htmlFor="admin-new-password2">Repetir nueva contraseña</label>
                    <input
                      id="admin-new-password2"
                      className="input"
                      type="password"
                      value={confirmNewPassword}
                      onChange={(e) => setConfirmNewPassword(e.target.value)}
                      autoComplete="new-password"
                      disabled={actionBusy === "password"}
                    />
                    <div className="field-hint">Mínimo 10 caracteres y distinta de la actual.</div>
                  </div>
                  <div className="row" style={{ justifyContent: "flex-end" }}>
                    <button className="btn" onClick={() => void changePassword()} disabled={actionBusy === "password"}>
                      {actionBusy === "password" ? <Loader2 size={15} className="spin" /> : <Lock size={15} />} Actualizar contraseña
                    </button>
                  </div>
                </div>
                <div className="divider" />
                <div className="small muted flex-col gap-8">
                  <div className="row gap-6"><CheckCircle2 size={14} color="#34d399" /> La contraseña nunca se guarda en texto plano ni se muestra en la interfaz.</div>
                  <div className="row gap-6"><CheckCircle2 size={14} color="#34d399" /> El administrador no se restablece automáticamente al actualizar la aplicación.</div>
                  <div className="row gap-6"><AlertTriangle size={14} color="#fbbf24" /> Si olvidas la contraseña, la recuperación exige acceso local al equipo y a sus archivos de seguridad.</div>
                </div>
              </div>
            </div>

            <div className="card card-pad">
              <div className="card-header">
                <div>
                  <h3 className="card-title"><List size={16} /> Procesos secundarios</h3>
                  <div className="card-subtitle">Registro centralizado en tiempo real (se actualiza cada 3 s)</div>
                </div>
                <Badge tone={processes.filter((p) => ["running", "starting", "pending", "paused", "finishing"].includes(p.state)).length > 0 ? "accent" : "neutral"}>
                  {processes.filter((p) => ["running", "starting", "pending", "paused", "finishing"].includes(p.state)).length} activo(s)
                </Badge>
              </div>
              {processes.length === 0 ? (
                <div className="small faint">Todavía no se ha registrado ningún proceso secundario en esta sesión.</div>
              ) : (
                <div className="table-wrap" style={{ maxHeight: 280, overflowY: "auto" }}>
                  <table className="table">
                    <thead>
                      <tr>
                        <th>Proceso</th>
                        <th>Estado</th>
                        <th>PID</th>
                        <th>Inicio</th>
                        <th>Fin</th>
                        <th>Salida</th>
                      </tr>
                    </thead>
                    <tbody>
                      {processes.map((p) => (
                        <tr key={p.id}>
                          <td>
                            <div className="small soft bold">{p.name}</div>
                            <div className="xsmall faint">{p.purpose}</div>
                            {p.error && <div className="xsmall" style={{ color: "#fda4af" }}>{p.error}</div>}
                          </td>
                          <td><Badge tone={processTone(p.state)}>{processStateLabel(p.state)}</Badge></td>
                          <td className="mono xsmall">{p.pid ?? "—"}</td>
                          <td className="xsmall">{formatDateTime(p.startedAt)}</td>
                          <td className="xsmall">{p.finishedAt ? formatDateTime(p.finishedAt) : "—"}</td>
                          <td className="mono xsmall">{p.exitCode ?? "—"}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>

            <div className="admin-hint">
              <ShieldCheck size={14} /> Administración local · esta sesión caduca a los 30 minutos de inactividad o al cerrar la aplicación
            </div>
          </div>
        )}
      </Modal>

      <ConfirmDialog
        open={confirmDeactivate}
        title="¿Desactivar la activación?"
        tone="danger"
        confirmLabel={actionBusy === "deactivate" ? "Desactivando…" : "Sí, desactivar"}
        busy={actionBusy === "deactivate"}
        onConfirm={() => void deactivate()}
        onCancel={() => setConfirmDeactivate(false)}
      >
        <p className="muted mb-0">
          Las funciones principales quedarán bloqueadas hasta que el administrador reactive el producto.
          Los modelos, audios, datasets, grabaciones y proyectos <b>no se borran</b>.
        </p>
      </ConfirmDialog>
    </>
  );
}
