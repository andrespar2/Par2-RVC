import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Download,
  FileAudio,
  FolderOpen,
  History as HistoryIcon,
  Mic,
  Pencil,
  Play,
  Radio,
  RefreshCw,
  Search,
  Sparkles,
  Speech,
  Trash2,
  Volume2,
  Waves,
} from "lucide-react";
import * as api from "../api";
import { useApp } from "../state/AppContext";
import type { Recording } from "../types";
import { AudioPlayer } from "../components/AudioPlayer";
import { Badge, ConfirmDialog, EmptyState, LoadingBlock, Modal, Segmented } from "../components/ui";
import { baseName, formatBytes, formatDateTime, formatDuration, formatDurationLong, sourceLabel } from "../utils";

function sourceIcon(source: string) {
  if (source === "microphone") return <Mic size={16} />;
  if (source === "conversion") return <FileAudio size={16} />;
  if (source === "tts") return <Speech size={16} />;
  if (source === "separation") return <Waves size={16} />;
  if (source === "denoise") return <Sparkles size={16} />;
  return <Volume2 size={16} />;
}

function sourceTone(source: string): "accent" | "info" | "success" | "neutral" {
  if (source === "microphone") return "accent";
  if (source === "conversion") return "info";
  if (source === "tts") return "success";
  if (source === "separation") return "info";
  if (source === "denoise") return "success";
  return "neutral";
}

export function RecordingsPage() {
  const { toast, refreshSystem, navigate } = useApp();
  const [items, setItems] = useState<Recording[]>([]);
  const [loading, setLoading] = useState(true);
  const [query, setQuery] = useState("");
  const [source, setSource] = useState<"all" | "microphone" | "conversion" | "tts" | "separation" | "denoise">("all");
  const [expanded, setExpanded] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<Recording | null>(null);
  const [renameText, setRenameText] = useState("");
  const [renameBusy, setRenameBusy] = useState(false);
  const [deleting, setDeleting] = useState<Recording | null>(null);
  const [deleteFile, setDeleteFile] = useState(true);
  const [deleteBusy, setDeleteBusy] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setItems(await api.listRecordings());
    } catch (e) {
      toast("error", "No se pudieron cargar las grabaciones", api.errorMessage(e));
    } finally {
      setLoading(false);
    }
  }, [toast]);

  useEffect(() => {
    void load();
  }, [load]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return items.filter((r) => {
      if (source !== "all" && r.source !== source) return false;
      if (!q) return true;
      return r.title.toLowerCase().includes(q) || baseName(r.filePath).toLowerCase().includes(q) || (r.characterName ?? "").toLowerCase().includes(q) || r.tags.some((t) => t.toLowerCase().includes(q)) || r.source.toLowerCase().includes(q);
    });
  }, [items, query, source]);

  const stats = useMemo(() => {
    const totalSize = items.reduce((acc, r) => acc + (r.sizeBytes || 0), 0);
    const totalDuration = items.reduce((acc, r) => acc + (r.duration || 0), 0);
    return {
      total: items.length,
      mic: items.filter((r) => r.source === "microphone").length,
      conv: items.filter((r) => r.source === "conversion").length,
      tts: items.filter((r) => r.source === "tts").length,
      sep: items.filter((r) => r.source === "separation").length,
      den: items.filter((r) => r.source === "denoise").length,
      totalSize,
      totalDuration,
    };
  }, [items]);

  const exportRec = async (rec: Recording) => {
    const ext = (baseName(rec.filePath).split(".").pop() || "wav").toLowerCase();
    const dest = await api.pickSavePath(baseName(rec.filePath), [{ name: `Audio ${ext.toUpperCase()}`, extensions: [ext] }]);
    if (!dest) return;
    try {
      const saved = await api.copyFile(rec.filePath, dest);
      toast("success", "Grabación exportada", saved);
    } catch (e) {
      toast("error", "No se pudo exportar la grabación", api.errorMessage(e));
    }
  };

  const submitRename = async () => {
    if (!renaming) return;
    if (!renameText.trim()) { toast("warning", "Título vacío", "Escribe un título para la grabación."); return; }
    setRenameBusy(true);
    try {
      const updated = await api.renameRecording(renaming.id, renameText.trim());
      setItems((prev) => prev.map((r) => (r.id === updated.id ? updated : r)));
      setRenaming(null);
      toast("success", "Grabación renombrada", updated.title);
    } catch (e) {
      toast("error", "No se pudo renombrar", api.errorMessage(e));
    } finally {
      setRenameBusy(false);
    }
  };

  const submitDelete = async () => {
    if (!deleting) return;
    setDeleteBusy(true);
    try {
      await api.deleteRecording(deleting.id, deleteFile);
      setItems((prev) => prev.filter((r) => r.id !== deleting.id));
      if (expanded === deleting.id) setExpanded(null);
      toast("success", "Grabación eliminada", deleteFile ? "Se eliminó también el archivo de audio." : "El archivo de audio se conservó en disco.");
      setDeleting(null);
      void refreshSystem(true);
    } catch (e) {
      toast("error", "No se pudo eliminar la grabación", api.errorMessage(e));
    } finally {
      setDeleteBusy(false);
    }
  };

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <div className="eyebrow">Biblioteca de audio</div>
          <h1 className="page-title">Grabaciones</h1>
          <p className="page-subtitle">Aquí se reúnen las grabaciones del micrófono en tiempo real, los archivos convertidos y las voces generadas con texto a voz. Reproduce, compara, renombra, exporta o elimina.</p>
        </div>
        <div className="page-actions">
          <button className="btn btn-sm" onClick={() => void load()} disabled={loading}><RefreshCw size={14} className={loading ? "spin" : ""} /> Actualizar</button>
        </div>
      </div>

      <div className="grid grid-5 mb-16">
        <div className="stat-card"><div className="stat-icon"><Volume2 size={18} /></div><div><div className="stat-label">Total</div><div className="stat-value">{stats.total}</div><div className="stat-sub">{formatDurationLong(stats.totalDuration)}</div></div></div>
        <div className="stat-card"><div className="stat-icon amber"><Mic size={18} /></div><div><div className="stat-label">Micrófono</div><div className="stat-value">{stats.mic}</div><div className="stat-sub">Tiempo real</div></div></div>
        <div className="stat-card"><div className="stat-icon cyan"><FileAudio size={18} /></div><div><div className="stat-label">Conversiones</div><div className="stat-value">{stats.conv}</div><div className="stat-sub">Archivos procesados</div></div></div>
        <div className="stat-card"><div className="stat-icon green"><Speech size={18} /></div><div><div className="stat-label">Texto a voz</div><div className="stat-value">{stats.tts}</div><div className="stat-sub">TTS y TTS + RVC</div></div></div>
        <div className="stat-card"><div className="stat-icon pink"><FolderOpen size={18} /></div><div><div className="stat-label">Espacio usado</div><div className="stat-value">{formatBytes(stats.totalSize)}</div><div className="stat-sub">En este almacenamiento</div></div></div>
      </div>

      <div className="row wrap gap-10 mb-16">
        <div className="grow" style={{ maxWidth: 420, position: "relative" }}>
          <Search size={15} style={{ position: "absolute", left: 11, top: 10.5, color: "var(--faint)" }} />
          <input className="input" style={{ paddingLeft: 34 }} placeholder="Buscar por título, archivo, personaje o etiqueta…" value={query} onChange={(e) => setQuery(e.target.value)} />
        </div>
        <Segmented
          value={source}
          onChange={setSource}
          options={[
            { value: "all", label: `Todas (${stats.total})` },
            { value: "microphone", label: `Micrófono (${stats.mic})` },
            { value: "conversion", label: `Conversiones (${stats.conv})` },
            { value: "separation", label: `Separación (${stats.sep})` },
            { value: "denoise", label: `Ruido (${stats.den})` },
            { value: "tts", label: `TTS (${stats.tts})` },
          ]}
        />
        <span className="small faint">{filtered.length} resultado(s)</span>
      </div>

      {loading ? (
        <div className="card card-pad"><LoadingBlock label="Cargando grabaciones…" /></div>
      ) : items.length === 0 ? (
        <div className="card card-pad">
          <EmptyState
            icon={<Volume2 size={22} />}
            title="Todavía no hay grabaciones"
            text="Las grabaciones aparecen aquí automáticamente: activa «Grabar» en Conversión en tiempo real, convierte un archivo o genera una voz en Texto a voz."
            action={
              <div className="row wrap gap-8">
                <button className="btn btn-primary" onClick={() => navigate("realtime")}><Radio size={15} /> Grabar en tiempo real</button>
                <button className="btn" onClick={() => navigate("convert")}><FileAudio size={15} /> Convertir archivo</button>
                <button className="btn" onClick={() => navigate("tts")}><Speech size={15} /> Texto a voz</button>
              </div>
            }
          />
        </div>
      ) : filtered.length === 0 ? (
        <div className="card card-pad"><EmptyState icon={<Search size={22} />} title="Sin resultados" text="Prueba con otro término de búsqueda o cambia el filtro de origen." /></div>
      ) : (
        <div className="list-stack">
          {filtered.map((rec) => {
            const open = expanded === rec.id;
            return (
              <div key={rec.id} className={`rec-row ${open ? "expanded" : ""}`} style={{ flexDirection: "column", alignItems: "stretch", gap: 0, padding: 0 }}>
                <div className="row gap-10" style={{ padding: "11px 13px" }}>
                  <button className="ap-btn" onClick={() => setExpanded(open ? null : rec.id)} title={open ? "Cerrar reproductor" : "Reproducir"} disabled={!rec.exists}>
                    <Play size={14} style={{ marginLeft: 1 }} />
                  </button>
                  <div className="list-item-icon">{sourceIcon(rec.source)}</div>
                  <div className="rec-row-main">
                    <div className="rec-title" title={rec.title}>{rec.title}</div>
                    <div className="rec-sub">
                      <Badge tone={sourceTone(rec.source)}>{sourceLabel(rec.source)}</Badge>
                      {rec.aiGenerated && <Badge tone="ai">IA</Badge>}
                      {rec.characterName && <span>{rec.characterName}</span>}
                      <span>{formatDateTime(rec.createdAt)}</span>
                      <span>· {formatDuration(rec.duration)}</span>
                      {rec.sampleRate > 0 && <span>· {(rec.sampleRate / 1000).toFixed(1)} kHz</span>}
                      <span>· {formatBytes(rec.sizeBytes)}</span>
                      {!rec.exists && <Badge tone="danger">Archivo no encontrado</Badge>}
                    </div>
                  </div>
                  <div className="row gap-6 no-shrink">
                    <button className="btn btn-xs" onClick={() => setExpanded(open ? null : rec.id)} disabled={!rec.exists}><Play size={12} /> {open ? "Ocultar" : "Reproducir"}</button>
                    <button className="btn btn-xs btn-icon" onClick={() => { setRenaming(rec); setRenameText(rec.title); }} title="Renombrar"><Pencil size={13} /></button>
                    <button className="btn btn-xs btn-icon" onClick={() => void exportRec(rec)} disabled={!rec.exists} title="Exportar copia"><Download size={13} /></button>
                    <button className="btn btn-xs btn-icon" onClick={() => void api.revealPath(rec.filePath).catch(() => toast("warning", "No se pudo abrir la carpeta"))} disabled={!rec.exists} title="Mostrar en el explorador"><FolderOpen size={13} /></button>
                    <button className="btn btn-xs btn-icon btn-danger" onClick={() => { setDeleteFile(true); setDeleting(rec); }} title="Eliminar"><Trash2 size={13} /></button>
                  </div>
                </div>
                {open && rec.exists && (
                  <div style={{ padding: "0 13px 13px" }}>
                    <AudioPlayer path={rec.filePath} title={baseName(rec.filePath)} />
                    <div className="row wrap gap-8 mt-8 xsmall faint">
                      <span className="mono break">{rec.filePath}</span>
                      {rec.tags.map((t) => <span key={t} className="tag">{t}</span>)}
                    </div>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}

      <div className="alert alert-info mt-16">
        <HistoryIcon size={17} />
        <div>Los audios generados o modificados con IA llevan la marca <b>IA</b> y metadatos incrustados («Generado o modificado con IA por Par2 RVC»). Exportar una grabación crea una copia; el original permanece en el almacenamiento de la aplicación.</div>
      </div>

      <Modal
        open={!!renaming}
        title="Renombrar grabación"
        subtitle={renaming ? baseName(renaming.filePath) : ""}
        onClose={() => { if (!renameBusy) setRenaming(null); }}
        footer={
          <>
            <button className="btn" onClick={() => setRenaming(null)} disabled={renameBusy}>Cancelar</button>
            <button className="btn btn-primary" onClick={() => void submitRename()} disabled={renameBusy}>{renameBusy && <span className="spin"><RefreshCw size={14} /></span>} Guardar título</button>
          </>
        }
      >
        <div className="field">
          <label className="field-label">Título</label>
          <input className="input" autoFocus value={renameText} onChange={(e) => setRenameText(e.target.value)} maxLength={120} onKeyDown={(e) => { if (e.key === "Enter") void submitRename(); }} />
          <div className="field-hint">El título se guarda en la base de datos; el nombre del archivo en disco no cambia.</div>
        </div>
      </Modal>

      <ConfirmDialog
        open={!!deleting}
        title="¿Eliminar la grabación?"
        tone="danger"
        confirmLabel="Eliminar grabación"
        busy={deleteBusy}
        onConfirm={() => void submitDelete()}
        onCancel={() => setDeleting(null)}
      >
        {deleting && (
          <>
            <p className="muted">Se quitará «{deleting.title}» de la lista de grabaciones.</p>
            <label className="checkbox">
              <input type="checkbox" checked={deleteFile} onChange={(e) => setDeleteFile(e.target.checked)} />
              <span>Eliminar también el archivo de audio del almacenamiento de Par2 RVC. Esta acción no se puede deshacer.</span>
            </label>
            <div className="xsmall faint mono break mt-8">{deleting.filePath}</div>
          </>
        )}
      </ConfirmDialog>
    </div>
  );
}
