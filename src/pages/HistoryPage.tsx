import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Database,
  FileAudio,
  GraduationCap,
  Info,
  Library,
  Mic,
  Radio,
  RefreshCw,
  Server,
  Settings,
  ShieldCheck,
  Speech,
  Trash2,
  XCircle,
} from "lucide-react";
import * as api from "../api";
import { useApp } from "../state/AppContext";
import type { Activity as ActivityItem } from "../types";
import { Badge, ConfirmDialog, EmptyState, LoadingBlock } from "../components/ui";
import { categoryLabel, formatDateTime, timeAgo } from "../utils";

const CATEGORIES = ["all", "training", "dataset", "conversion", "tts", "realtime", "recording", "library", "admin", "settings", "system"];
const LEVELS = ["all", "info", "success", "warning", "error"];

function categoryIcon(category: string) {
  switch (category) {
    case "training": case "dataset": return <GraduationCap size={15} />;
    case "conversion": return <FileAudio size={15} />;
    case "tts": return <Speech size={15} />;
    case "realtime": return <Radio size={15} />;
    case "recording": return <Mic size={15} />;
    case "library": return <Library size={15} />;
    case "admin": return <ShieldCheck size={15} />;
    case "settings": return <Settings size={15} />;
    case "system": return <Server size={15} />;
    default: return <Activity size={15} />;
  }
}

function levelIcon(level: string) {
  if (level === "success") return <CheckCircle2 size={14} />;
  if (level === "warning") return <AlertTriangle size={14} />;
  if (level === "error") return <XCircle size={14} />;
  return <Info size={14} />;
}

export function HistoryPage() {
  const { toast } = useApp();
  const [items, setItems] = useState<ActivityItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [category, setCategory] = useState("all");
  const [level, setLevel] = useState("all");
  const [limit, setLimit] = useState(300);
  const [confirmClear, setConfirmClear] = useState(false);
  const [clearing, setClearing] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setItems(await api.listActivityLog(limit, category === "all" ? undefined : category, level === "all" ? undefined : level));
    } catch (e) {
      toast("error", "No se pudo cargar el historial", api.errorMessage(e));
    } finally {
      setLoading(false);
    }
  }, [limit, category, level, toast]);

  useEffect(() => {
    void load();
  }, [load]);

  const counts = useMemo(() => ({
    success: items.filter((i) => i.level === "success").length,
    warning: items.filter((i) => i.level === "warning").length,
    error: items.filter((i) => i.level === "error").length,
    info: items.filter((i) => i.level === "info").length,
  }), [items]);

  const clearAll = async () => {
    setClearing(true);
    try {
      await api.clearActivityLog();
      setConfirmClear(false);
      toast("success", "Historial limpiado", "Se eliminaron todos los registros de actividad.");
      await load();
    } catch (e) {
      toast("error", "No se pudo limpiar el historial", api.errorMessage(e));
    } finally {
      setClearing(false);
    }
  };

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <div className="eyebrow">Trazabilidad</div>
          <h1 className="page-title">Historial de actividades</h1>
          <p className="page-subtitle">Registro automático de entrenamientos, conversiones, grabaciones, cambios en la biblioteca, sincronizaciones y errores. Todo queda guardado en SQLite.</p>
        </div>
        <div className="page-actions">
          <button className="btn btn-sm" onClick={() => void load()} disabled={loading}><RefreshCw size={14} className={loading ? "spin" : ""} /> Actualizar</button>
          <button className="btn btn-sm btn-danger" onClick={() => setConfirmClear(true)} disabled={items.length === 0}><Trash2 size={14} /> Limpiar historial</button>
        </div>
      </div>

      <div className="grid grid-4 mb-16">
        <div className="stat-card"><div className="stat-icon"><Activity size={18} /></div><div><div className="stat-label">Registros mostrados</div><div className="stat-value">{items.length}</div><div className="stat-sub">Máximo {limit}</div></div></div>
        <div className="stat-card"><div className="stat-icon green"><CheckCircle2 size={18} /></div><div><div className="stat-label">Correctos</div><div className="stat-value">{counts.success}</div><div className="stat-sub">Operaciones completadas</div></div></div>
        <div className="stat-card"><div className="stat-icon amber"><AlertTriangle size={18} /></div><div><div className="stat-label">Avisos</div><div className="stat-value">{counts.warning}</div><div className="stat-sub">Requieren atención</div></div></div>
        <div className="stat-card"><div className="stat-icon pink"><XCircle size={18} /></div><div><div className="stat-label">Errores</div><div className="stat-value">{counts.error}</div><div className="stat-sub">Fallos registrados</div></div></div>
      </div>

      <div className="card card-pad">
        <div className="row wrap gap-10 mb-16">
          <div className="field" style={{ minWidth: 200 }}>
            <label className="field-label">Categoría</label>
            <select className="select" value={category} onChange={(e) => setCategory(e.target.value)}>
              {CATEGORIES.map((c) => <option key={c} value={c}>{c === "all" ? "Todas las categorías" : categoryLabel(c)}</option>)}
            </select>
          </div>
          <div className="field" style={{ minWidth: 170 }}>
            <label className="field-label">Nivel</label>
            <select className="select" value={level} onChange={(e) => setLevel(e.target.value)}>
              {LEVELS.map((l) => <option key={l} value={l}>{l === "all" ? "Todos los niveles" : l === "info" ? "Información" : l === "success" ? "Correcto" : l === "warning" ? "Aviso" : "Error"}</option>)}
            </select>
          </div>
          <div className="field" style={{ minWidth: 150 }}>
            <label className="field-label">Mostrar</label>
            <select className="select" value={limit} onChange={(e) => setLimit(Number(e.target.value))}>
              <option value={100}>Últimos 100</option>
              <option value={300}>Últimos 300</option>
              <option value={800}>Últimos 800</option>
              <option value={2000}>Últimos 2000</option>
            </select>
          </div>
          {(category !== "all" || level !== "all") && (
            <button className="btn btn-sm" style={{ alignSelf: "flex-end" }} onClick={() => { setCategory("all"); setLevel("all"); }}>Quitar filtros</button>
          )}
        </div>

        {loading ? (
          <LoadingBlock label="Cargando historial…" />
        ) : items.length === 0 ? (
          <EmptyState icon={<Database size={22} />} title="Sin registros para estos filtros" text="Cuando realices operaciones en la aplicación aparecerán aquí con su fecha, categoría y detalle." />
        ) : (
          <div className="timeline">
            {items.map((item) => (
              <div key={item.id} className="tl-item">
                <div className={`tl-dot ${item.level === "error" ? "error" : item.level === "warning" ? "warning" : item.level === "success" ? "success" : ""}`}>{levelIcon(item.level)}</div>
                <div className="tl-main">
                  <div className="row wrap gap-8">
                    <span className="tl-title">{item.action}</span>
                    <Badge tone="neutral" icon={categoryIcon(item.category)}>{categoryLabel(item.category)}</Badge>
                    <Badge tone={item.level === "error" ? "danger" : item.level === "warning" ? "warning" : item.level === "success" ? "success" : "info"}>
                      {item.level === "info" ? "Información" : item.level === "success" ? "Correcto" : item.level === "warning" ? "Aviso" : "Error"}
                    </Badge>
                  </div>
                  <div className="tl-detail selectable">{item.detail}</div>
                  <div className="tl-meta"><span>{formatDateTime(item.createdAt)}</span><span>·</span><span>{timeAgo(item.createdAt)}</span><span>·</span><span className="mono">#{item.id}</span></div>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>

      <ConfirmDialog
        open={confirmClear}
        title="¿Limpiar todo el historial de actividades?"
        tone="danger"
        confirmLabel="Limpiar historial"
        busy={clearing}
        onConfirm={() => void clearAll()}
        onCancel={() => setConfirmClear(false)}
      >
        <p className="muted mb-0">Se eliminarán todos los registros de actividad (no así los modelos, audios, textos ni la cola de sincronización). Esta acción no se puede deshacer.</p>
      </ConfirmDialog>
    </div>
  );
}
