import { useState } from "react";
import { AlertTriangle, CheckCircle2, Info, KeyRound, Loader2, RefreshCw, ShieldAlert, ShieldCheck, Volume2 } from "lucide-react";
import { useApp } from "../state/AppContext";
import { Badge } from "./ui";
import { activationInfo } from "../activation";
import { formatDateTime } from "../utils";

/**
 * Pantalla completa de activación / vencimiento. Se muestra cuando la activación local no es
 * utilizable (sin activar, vencida, desactivada, dañada o reloj alterado). No borra ni oculta
 * los datos del usuario: solo bloquea las funciones principales hasta que el administrador
 * renueve o repare la activación.
 */
export function ActivationGate() {
  const { activation, refreshActivation, openAdmin, system } = useApp();
  const [checking, setChecking] = useState(false);

  const state = activation?.state ?? "unactivated";
  const info = activationInfo(state);
  const usableForCheck = activation !== null;
  const tone = info.tone === "success" ? "success" : info.tone === "danger" ? "danger" : info.tone === "warning" ? "warning" : "info";

  const check = async () => {
    setChecking(true);
    try {
      await refreshActivation();
    } finally {
      setChecking(false);
    }
  };

  return (
    <div className="gate-screen">
      <div className="gate-card">
        <div className="gate-brand">
          <div className="brand-mark"><Volume2 size={24} /></div>
          <div>
            <div className="brand-name">Par2 <span>RVC</span></div>
            <div className="brand-sub">Estudio de voces con IA</div>
          </div>
        </div>

        <div className={`gate-icon gate-icon-${info.tone}`}>
          {state === "active" ? <ShieldCheck size={30} /> : state === "clock_rollback" || state === "corrupt" ? <ShieldAlert size={30} /> : state === "expired" || state === "inactive" ? <AlertTriangle size={30} /> : <KeyRound size={30} />}
        </div>
        <div className="eyebrow" style={{ textAlign: "center" }}>Activación local · sin conexión</div>
        <h1 className="gate-title">{info.title}</h1>
        <p className="gate-message">
          {activation?.message ?? "Comprobando el estado de activación en este equipo…"}
        </p>

        {activation && (
          <div className="kv-grid gate-kv">
            <div className="kv">
              <div className="kv-label">Estado</div>
              <div className="kv-value"><Badge tone={tone}>{info.label}</Badge></div>
            </div>
            <div className="kv">
              <div className="kv-label">Activada el</div>
              <div className="kv-value">{activation.activatedAt ? formatDateTime(activation.activatedAt) : "—"}</div>
            </div>
            <div className="kv">
              <div className="kv-label">Vence</div>
              <div className="kv-value">{activation.expiresAt ? formatDateTime(activation.expiresAt) : "—"}</div>
            </div>
            <div className="kv">
              <div className="kv-label">Tiempo restante</div>
              <div className="kv-value">{activation.usable ? activation.remainingText || "—" : state === "expired" ? "Vencida" : "—"}</div>
            </div>
          </div>
        )}

        <div className="gate-note">
          <Info size={17} />
          <div>
            {state === "expired" || state === "inactive" ? (
              <>Tus modelos, audios, datasets, grabaciones y proyectos <b>se conservan intactos</b>. El administrador puede renovar o reactivar el uso sin perder nada.</>
            ) : state === "corrupt" || state === "clock_rollback" ? (
              <>Los datos del usuario no se han borrado. Este problema solo puede repararlo el administrador local desde el panel de administración.</>
            ) : (
              <>Par2 RVC necesita una activación temporal para usar sus funciones principales. La activación es local y funciona sin conexión; los datos del usuario nunca se eliminan al vencer.</>
            )}
          </div>
        </div>

        <div className="row wrap gap-8 mt-16" style={{ justifyContent: "center" }}>
          <button className="btn" onClick={() => void check()} disabled={checking || !usableForCheck}>
            {checking ? <Loader2 size={15} className="spin" /> : <RefreshCw size={15} />} Comprobar de nuevo
          </button>
          <button className="btn btn-ghost gate-admin-link" onClick={openAdmin} title="Acceso discreto para el administrador local">
            <KeyRound size={14} /> Acceso de administrador
          </button>
        </div>

        <div className="gate-footer">
          <span>Desarrollado por: andrespar2</span>
          <span>v{system?.appVersion ?? "1.0.0-beta.2"} · Windows x64</span>
        </div>
        <div className="gate-footnote">
          <CheckCircle2 size={12} /> Funciona sin conexión · los datos permanecen en este equipo
        </div>
      </div>
    </div>
  );
}
