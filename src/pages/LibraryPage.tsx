import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Copy,
  Download,
  FileAudio,
  Image as ImageIcon,
  Library,
  Loader2,
  Package,
  Pencil,
  Plus,
  Radio,
  RefreshCw,
  Search,
  ShieldCheck,
  Trash2,
  Upload,
  XCircle,
} from "lucide-react";
import * as api from "../api";
import { useApp } from "../state/AppContext";
import type { Character, Model, ModelIntegrity } from "../types";
import { Alert, Avatar, Badge, ConfirmDialog, EmptyState, Modal, Segmented } from "../components/ui";
import { baseName, formatBytes, formatDate, formatDateTime, statusLabel, statusTone, truncate } from "../utils";

function modelSourceLabel(source: string): string {
  switch (source) {
    case "trained": return "Entrenado en Par2 RVC";
    case "imported": return "Importado";
    default: return source;
  }
}

export function LibraryPage() {
  const { characters, reloadCharacters, toast, navigate, settings, patchSettings } = useApp();
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<"all" | "with" | "without">("all");
  const [detailId, setDetailId] = useState<string | null>(null);
  const [createOpen, setCreateOpen] = useState(false);
  const [createName, setCreateName] = useState("");
  const [createDesc, setCreateDesc] = useState("");
  const [createBusy, setCreateBusy] = useState(false);
  const [importOpen, setImportOpen] = useState(false);
  const [importBusy, setImportBusy] = useState(false);
  const [importForm, setImportForm] = useState({ characterId: "", characterName: "", description: "", modelPath: "", indexPath: "", name: "", notes: "" });
  const [integrity, setIntegrity] = useState<Record<string, ModelIntegrity>>({});
  const [verifying, setVerifying] = useState<string | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<
    | { type: "deleteCharacter"; character: Character; deleteFiles: boolean }
    | { type: "deleteModel"; model: Model; deleteFiles: boolean }
    | { type: "duplicate"; character: Character }
    | null
  >(null);
  const [editName, setEditName] = useState("");
  const [editDesc, setEditDesc] = useState("");
  const [editTags, setEditTags] = useState("");

  const detail = useMemo(() => characters.find((c) => c.id === detailId) ?? null, [characters, detailId]);

  useEffect(() => {
    if (detail) {
      setEditName(detail.name);
      setEditDesc(detail.description);
      setEditTags(detail.tags.join(", "));
    }
  }, [detailId, detail?.name, detail?.description, detail?.tags.join(",")]);

  useEffect(() => {
    void reloadCharacters();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return characters.filter((c) => {
      if (filter === "with" && c.modelsCount === 0) return false;
      if (filter === "without" && c.modelsCount > 0) return false;
      if (!q) return true;
      return (
        c.name.toLowerCase().includes(q) ||
        c.description.toLowerCase().includes(q) ||
        c.tags.some((t) => t.toLowerCase().includes(q)) ||
        c.models.some((m) => m.name.toLowerCase().includes(q))
      );
    });
  }, [characters, query, filter]);

  const openCreate = () => {
    setCreateName("");
    setCreateDesc("");
    setCreateOpen(true);
  };

  const submitCreate = async () => {
    if (!createName.trim()) {
      toast("warning", "Falta el nombre", "Escribe un nombre para el personaje.");
      return;
    }
    setCreateBusy(true);
    try {
      const c = await api.createCharacter(createName.trim(), createDesc.trim());
      await reloadCharacters();
      setCreateOpen(false);
      setDetailId(c.id);
      toast("success", "Personaje creado", `«${c.name}» ya está en la biblioteca.`);
    } catch (e) {
      toast("error", "No se pudo crear el personaje", api.errorMessage(e));
    } finally {
      setCreateBusy(false);
    }
  };

  const openImport = (character?: Character) => {
    setImportForm({
      characterId: character?.id ?? "",
      characterName: character?.name ?? "",
      description: character?.description ?? "",
      modelPath: "",
      indexPath: "",
      name: "",
      notes: "",
    });
    setImportOpen(true);
  };

  const submitImport = async () => {
    if (!importForm.characterName.trim()) {
      toast("warning", "Falta el personaje", "Elige un personaje existente o escribe un nombre nuevo.");
      return;
    }
    if (!importForm.modelPath) {
      toast("warning", "Falta el modelo", "Selecciona un archivo .pth de RVC.");
      return;
    }
    setImportBusy(true);
    try {
      const character = await api.importModel({
        characterId: importForm.characterId || null,
        characterName: importForm.characterName.trim(),
        description: importForm.description.trim() || null,
        modelPath: importForm.modelPath,
        indexPath: importForm.indexPath || null,
        name: importForm.name.trim() || null,
        notes: importForm.notes.trim() || null,
      });
      await reloadCharacters();
      setImportOpen(false);
      setDetailId(character.id);
      toast("success", "Modelo importado", "Validado con el motor RVC y añadido a la biblioteca.");
    } catch (e) {
      toast("error", "No se pudo importar el modelo", api.errorMessage(e));
    } finally {
      setImportBusy(false);
    }
  };

  const saveCharacter = async () => {
    if (!detail) return;
    if (!editName.trim()) {
      toast("warning", "Falta el nombre", "El personaje necesita un nombre.");
      return;
    }
    setBusyAction("save");
    try {
      const tags = editTags.split(",").map((t) => t.trim()).filter(Boolean);
      await api.updateCharacter(detail.id, editName.trim(), editDesc.trim(), tags);
      await reloadCharacters();
      toast("success", "Personaje actualizado", "Los cambios se guardaron automáticamente.");
    } catch (e) {
      toast("error", "No se pudo actualizar el personaje", api.errorMessage(e));
    } finally {
      setBusyAction(null);
    }
  };

  const changeAvatar = async () => {
    if (!detail) return;
    const file = await api.pickImageFile();
    if (!file) return;
    setBusyAction("avatar");
    try {
      await api.setCharacterAvatar(detail.id, file);
      await reloadCharacters();
      toast("success", "Avatar actualizado", "La imagen se copió al almacenamiento de la aplicación.");
    } catch (e) {
      toast("error", "No se pudo cambiar el avatar", api.errorMessage(e));
    } finally {
      setBusyAction(null);
    }
  };

  const activateModel = async (modelId: string) => {
    if (!detail) return;
    setBusyAction(modelId);
    try {
      await api.setActiveModel(detail.id, modelId);
      await reloadCharacters();
      toast("success", "Modelo activado", "Se usará en conversión, tiempo real y TTS.");
    } catch (e) {
      toast("error", "No se pudo activar el modelo", api.errorMessage(e));
    } finally {
      setBusyAction(null);
    }
  };

  const verify = async (model: Model) => {
    setVerifying(model.id);
    try {
      const res = await api.verifyModelIntegrity(model.id);
      setIntegrity((prev) => ({ ...prev, [model.id]: res }));
      if (res.ok) toast("success", "Integridad verificada", res.message);
      else toast("error", "Integridad incorrecta", res.message);
    } catch (e) {
      toast("error", "No se pudo verificar el modelo", api.errorMessage(e));
    } finally {
      setVerifying(null);
    }
  };

  const exportModel = async (model: Model) => {
    const suggested = `${model.name.replace(/[^\w\-]+/g, "_")}.par2rvc.zip`;
    const dest = await api.pickSavePath(suggested, [{ name: "Paquete Par2 RVC", extensions: ["zip"] }]);
    if (!dest) return;
    setBusyAction(`export-${model.id}`);
    try {
      const res = await api.exportModel(model.id, dest, true);
      toast("success", "Modelo exportado", `${res.path} · ${formatBytes(res.sizeBytes)}. Incluye modelo, índice (si existe), metadatos y checkpoints.`);
    } catch (e) {
      toast("error", "No se pudo exportar el modelo", api.errorMessage(e));
    } finally {
      setBusyAction(null);
    }
  };

  const exportCharacter = async (character: Character) => {
    const suggested = `${character.name.replace(/[^\w\-]+/g, "_")}.personaje.par2rvc.zip`;
    const dest = await api.pickSavePath(suggested, [{ name: "Paquete Par2 RVC", extensions: ["zip"] }]);
    if (!dest) return;
    setBusyAction(`export-char-${character.id}`);
    try {
      const res = await api.exportCharacter(character.id, dest);
      toast("success", "Personaje exportado", `${res.path} · ${formatBytes(res.sizeBytes)}.`);
    } catch (e) {
      toast("error", "No se pudo exportar el personaje", api.errorMessage(e));
    } finally {
      setBusyAction(null);
    }
  };

  const confirmAction = async () => {
    if (!confirm) return;
    setBusyAction("confirm");
    try {
      if (confirm.type === "deleteCharacter") {
        await api.deleteCharacter(confirm.character.id, confirm.deleteFiles);
        await reloadCharacters();
        toast("success", "Personaje eliminado", confirm.deleteFiles ? "Se eliminaron también sus archivos de modelo." : "Los archivos de modelo se conservaron.");
        if (detailId === confirm.character.id) setDetailId(null);
      } else if (confirm.type === "deleteModel") {
        await api.deleteModel(confirm.model.id, confirm.deleteFiles);
        await reloadCharacters();
        toast("success", "Modelo eliminado", confirm.deleteFiles ? "Se eliminaron los archivos del modelo." : "Los archivos se conservaron.");
      } else if (confirm.type === "duplicate") {
        const copy = await api.duplicateCharacter(confirm.character.id);
        await reloadCharacters();
        setDetailId(copy.id);
        toast("success", "Personaje duplicado", `Se creó «${copy.name}» con copias de sus modelos.`);
      }
      setConfirm(null);
    } catch (e) {
      toast("error", "No se pudo completar la acción", api.errorMessage(e));
    } finally {
      setBusyAction(null);
    }
  };

  const useInRealtime = async (modelId: string | null) => {
    if (!modelId) {
      toast("warning", "Sin modelo activo", "Asigna o entrena un modelo antes de usarlo en tiempo real.");
      return;
    }
    window.sessionStorage.setItem("par2rvc.presetRealtimeModel", modelId);
    navigate("realtime");
  };

  const useInConvert = async (modelId: string | null) => {
    if (!modelId) {
      toast("warning", "Sin modelo activo", "Asigna o entrena un modelo antes de convertirlo.");
      return;
    }
    window.sessionStorage.setItem("par2rvc.presetConvertModel", modelId);
    navigate("convert");
  };

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <div className="eyebrow">Colección de voces</div>
          <h1 className="page-title">Biblioteca de voces</h1>
          <p className="page-subtitle">Gestiona personajes, versiones de modelos RVC, avatares e integridad. Los modelos se validan antes de usarse y puedes exportarlos con sus metadatos y checkpoints.</p>
        </div>
        <div className="page-actions">
          <button className="btn" onClick={() => openImport()}><Upload size={15} /> Importar modelo</button>
          <button className="btn btn-primary" onClick={openCreate}><Plus size={16} /> Nuevo personaje</button>
        </div>
      </div>

      <div className="row wrap gap-10 mb-16">
        <div className="grow" style={{ maxWidth: 420, position: "relative" }}>
          <Search size={15} style={{ position: "absolute", left: 11, top: 10.5, color: "var(--faint)" }} />
          <input className="input" style={{ paddingLeft: 34 }} placeholder="Buscar por nombre, descripción, etiqueta o modelo…" value={query} onChange={(e) => setQuery(e.target.value)} />
        </div>
        <Segmented
          value={filter}
          onChange={setFilter}
          options={[
            { value: "all", label: `Todos (${characters.length})` },
            { value: "with", label: `Con modelo (${characters.filter((c) => c.modelsCount > 0).length})` },
            { value: "without", label: `Sin modelo (${characters.filter((c) => c.modelsCount === 0).length})` },
          ]}
        />
        <span className="small faint">{filtered.length} resultado(s)</span>
      </div>

      {characters.length === 0 ? (
        <div className="card card-pad">
          <EmptyState
            icon={<Library size={22} />}
            title="Tu biblioteca de voces está vacía"
            text="Crea un personaje e importa un modelo RVC existente (.pth e índice .index opcional), o entrena uno nuevo desde la sección Entrenamiento."
            action={
              <div className="row gap-8">
                <button className="btn btn-primary" onClick={openCreate}><Plus size={15} /> Crear personaje</button>
                <button className="btn" onClick={() => openImport()}><Upload size={15} /> Importar modelo existente</button>
                <button className="btn" onClick={() => navigate("training")}><ShieldCheck size={15} /> Entrenar voz</button>
              </div>
            }
          />
        </div>
      ) : filtered.length === 0 ? (
        <div className="card card-pad"><EmptyState icon={<Search size={22} />} title="Sin resultados" text="Prueba con otro término de búsqueda o cambia el filtro." /></div>
      ) : (
        <div className="grid grid-auto">
          {filtered.map((c) => {
            const model = c.activeModel;
            const broken = model ? !model.filesOk : false;
            return (
              <div key={c.id} className="character-card">
                <div className="character-card-top">
                  <Avatar name={c.name} path={c.avatarPath} size="lg" />
                  <div className="grow">
                    <div className="character-name" title={c.name}>{c.name}</div>
                    <div className="row wrap gap-4 mt-4">
                      {c.status === "training" ? (
                        <Badge tone="accent">Entrenando</Badge>
                      ) : broken ? (
                        <Badge tone="danger" icon={<AlertTriangle size={11} />}>Archivos faltantes</Badge>
                      ) : model ? (
                        <Badge tone="success" icon={<CheckCircle2 size={11} />}>Listo</Badge>
                      ) : (
                        <Badge tone="warning">Sin modelo</Badge>
                      )}
                      <Badge tone="neutral">{c.modelsCount} modelo{c.modelsCount === 1 ? "" : "s"}</Badge>
                    </div>
                  </div>
                </div>
                <div className="character-desc">{c.description || "Sin descripción. Añádela para recordar el timbre, idioma o uso previsto."}</div>
                {model ? (
                  <div className="card-inset">
                    <div className="row gap-6">
                      <FileAudio size={14} color="#9b85ff" />
                      <span className="small bold soft truncate" title={model.name}>{model.name}</span>
                    </div>
                    <div className="row wrap gap-6 mt-8">
                      <Badge tone="accent">{model.version.toUpperCase()}</Badge>
                      <Badge tone="neutral">{model.sampleRate / 1000} kHz</Badge>
                      {model.f0 && <Badge tone="info">Pitch</Badge>}
                      {model.indexPath && <Badge tone="success">Índice FAISS</Badge>}
                      <span className="xsmall faint">{formatBytes(model.sizeBytes)}</span>
                    </div>
                  </div>
                ) : (
                  <div className="card-inset small muted">Aún no hay modelos. Entrena uno o importa un .pth desde el detalle del personaje.</div>
                )}
                <div className="character-actions">
                  <button className="btn btn-xs btn-primary" onClick={() => void useInRealtime(c.activeModelId ?? c.activeModel?.id ?? null)} title="Usar modelo activo en conversión en tiempo real"><Radio size={12} /> Tiempo real</button>
                  <button className="btn btn-xs" onClick={() => void useInConvert(c.activeModelId ?? c.activeModel?.id ?? null)} title="Usar modelo activo para convertir archivos"><FileAudio size={12} /> Convertir</button>
                  <button className="btn btn-xs" onClick={() => setDetailId(c.id)}><Pencil size={12} /> Detalles</button>
                </div>
              </div>
            );
          })}
        </div>
      )}

      {/* Modal detalle de personaje */}
      <Modal
        open={!!detail}
        onClose={() => setDetailId(null)}
        title={detail?.name ?? ""}
        subtitle="Personaje, avatar y versiones de modelos"
        size="xl"
        footer={
          detail && (
            <>
              <button className="btn btn-danger" onClick={() => setConfirm({ type: "deleteCharacter", character: detail, deleteFiles: false })} disabled={busyAction === "confirm"}><Trash2 size={14} /> Eliminar personaje</button>
              <button className="btn" onClick={() => setConfirm({ type: "duplicate", character: detail })} disabled={busyAction === "confirm"}><Copy size={14} /> Duplicar</button>
              <button className="btn" onClick={() => void exportCharacter(detail)} disabled={busyAction === `export-char-${detail.id}`}>{busyAction === `export-char-${detail.id}` ? <Loader2 size={14} className="spin" /> : <Download size={14} />} Exportar personaje (.zip)</button>
              <button className="btn" onClick={() => openImport(detail)}><Upload size={14} /> Importar modelo</button>
              <button className="btn btn-primary" onClick={() => void saveCharacter()} disabled={busyAction === "save"}>{busyAction === "save" ? <Loader2 size={14} className="spin" /> : <CheckCircle2 size={14} />} Guardar cambios</button>
            </>
          )
        }
      >
        {detail && (
          <div className="flex-col gap-16">
            <div className="row-top wrap gap-16">
              <div className="flex-col items-center gap-8">
                <Avatar name={detail.name} path={detail.avatarPath} size="xl" />
                <button className="btn btn-xs" onClick={() => void changeAvatar()} disabled={busyAction === "avatar"}><ImageIcon size={12} /> {busyAction === "avatar" ? "Copiando…" : "Cambiar avatar"}</button>
              </div>
              <div className="grow form-grid">
                <div className="field">
                  <label className="field-label">Nombre</label>
                  <input className="input" value={editName} onChange={(e) => setEditName(e.target.value)} maxLength={80} />
                </div>
                <div className="field">
                  <label className="field-label">Etiquetas <span className="optional">separadas por comas</span></label>
                  <input className="input" value={editTags} onChange={(e) => setEditTags(e.target.value)} placeholder="femenina, español, narración" />
                </div>
                <div className="field col-span-2">
                  <label className="field-label">Descripción</label>
                  <textarea className="textarea" rows={2} value={editDesc} onChange={(e) => setEditDesc(e.target.value)} placeholder="Describe el personaje y el uso previsto…" />
                </div>
              </div>
            </div>

            <div className="alert alert-info">
              <ShieldCheck size={17} />
              <div>
                <b>Integridad y uso responsable:</b> cada modelo guarda su SHA-256 y el de su índice. Antes de convertirlo se comprueba la integridad; si no coincide, el modelo no se usa. Usa estas voces solo con consentimiento y de forma transparente.
              </div>
            </div>

            <div>
              <div className="row-between mb-8">
                <div>
                  <div className="bold soft">Versiones de modelo ({detail.models.length})</div>
                  <div className="small faint">El modelo activo se usa en tiempo real, conversión de archivos y TTS.</div>
                </div>
                <button className="btn btn-sm" onClick={() => openImport(detail)}><Upload size={14} /> Añadir versión</button>
              </div>
              {detail.models.length === 0 ? (
                <EmptyState icon={<Package size={20} />} title="Sin modelos todavía" text="Importa un .pth (con su .index opcional) o entrena esta voz desde la sección Entrenamiento." />
              ) : (
                <div className="list-stack">
                  {detail.models.map((m) => {
                    const active = detail.activeModelId === m.id || (!detail.activeModelId && detail.activeModel?.id === m.id);
                    const integ = integrity[m.id];
                    return (
                      <div key={m.id} className={`card card-pad-sm ${active ? "" : ""}`} style={active ? { borderColor: "rgba(124,91,255,0.5)", background: "rgba(124,92,255,0.06)" } : undefined}>
                        <div className="row-between wrap gap-10">
                          <div className="row gap-10 min-w-0 grow">
                            <div className="list-item-icon"><FileAudio size={16} /></div>
                            <div className="min-w-0 grow">
                              <div className="row wrap gap-6">
                                <span className="bold soft truncate">{m.name}</span>
                                {active && <Badge tone="accent">Activo</Badge>}
                                <Badge tone="neutral">{m.version.toUpperCase()}</Badge>
                                <Badge tone="neutral">{m.sampleRate / 1000} kHz</Badge>
                                {m.f0 && <Badge tone="info">f0 / pitch</Badge>}
                                {m.indexPath ? <Badge tone="success">Índice FAISS</Badge> : <Badge tone="warning">Sin índice</Badge>}
                                <Badge tone="neutral">{modelSourceLabel(m.source)}</Badge>
                                {!m.filesOk && <Badge tone="danger">Archivos no encontrados</Badge>}
                              </div>
                              <div className="small faint mt-4">
                                Creado {formatDateTime(m.createdAt)} · {formatBytes(m.sizeBytes)}{m.indexSizeBytes ? ` + índice ${formatBytes(m.indexSizeBytes)}` : ""} · {m.speakerCount} hablante(s){m.info ? ` · ${m.info}` : ""}
                              </div>
                              <div className="xsmall faint mono mt-4 break">SHA-256: {m.sha256 ? `${m.sha256.slice(0, 24)}…` : "no registrado"}</div>
                            </div>
                          </div>
                          <div className="row wrap gap-6">
                            {!active && <button className="btn btn-xs btn-primary" onClick={() => void activateModel(m.id)} disabled={busyAction === m.id}>{busyAction === m.id ? <Loader2 size={12} className="spin" /> : <CheckCircle2 size={12} />} Activar</button>}
                            <button className="btn btn-xs" onClick={() => void verify(m)} disabled={verifying === m.id}>{verifying === m.id ? <Loader2 size={12} className="spin" /> : <ShieldCheck size={12} />} Integridad</button>
                            {active && <button className="btn btn-xs" onClick={() => void useInConvert(m.id)}><FileAudio size={12} /> Convertir</button>}
                            <button className="btn btn-xs" onClick={() => void exportModel(m)} disabled={busyAction === `export-${m.id}`}>{busyAction === `export-${m.id}` ? <Loader2 size={12} className="spin" /> : <Download size={12} />} Exportar</button>
                            <button className="btn btn-xs btn-danger" onClick={() => setConfirm({ type: "deleteModel", model: m, deleteFiles: false })}><Trash2 size={12} /></button>
                          </div>
                        </div>
                        {integ && (
                          <div className={`alert ${integ.ok ? "alert-success" : "alert-danger"} mt-12`}>
                            {integ.ok ? <CheckCircle2 size={16} /> : <XCircle size={16} />}
                            <div className="grow">
                              <div>{integ.message}</div>
                              {integ.actualSha256 && <div className="xsmall mono break mt-4">SHA actual: {integ.actualSha256}</div>}
                            </div>
                          </div>
                        )}
                        <details className="details mt-12">
                          <summary>Metadatos de entrenamiento y dataset</summary>
                          <div className="details-body">
                            <div className="kv-grid mb-8">
                              <div className="kv"><div className="kv-label">Ruta del modelo</div><div className="kv-value mono break">{m.filePath}</div></div>
                              <div className="kv"><div className="kv-label">Índice FAISS</div><div className="kv-value mono break">{m.indexPath || "No asociado"}</div></div>
                              <div className="kv"><div className="kv-label">Motor</div><div className="kv-value">{m.engineVersion || "—"}</div></div>
                              <div className="kv"><div className="kv-label">Notas</div><div className="kv-value">{m.notes || "—"}</div></div>
                            </div>
                            <div className="small faint mb-4">Parámetros de entrenamiento</div>
                            <pre className="code-block" style={{ maxHeight: 150, overflow: "auto", whiteSpace: "pre-wrap" }}>{JSON.stringify(m.trainingParams, null, 2)}</pre>
                            <div className="small faint mb-4 mt-8">Dataset / checkpoints</div>
                            <pre className="code-block" style={{ maxHeight: 150, overflow: "auto", whiteSpace: "pre-wrap" }}>{JSON.stringify(m.datasetInfo, null, 2)}</pre>
                          </div>
                        </details>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </div>
        )}
      </Modal>

      {/* Modal nuevo personaje */}
      <Modal
        open={createOpen}
        title="Nuevo personaje"
        subtitle="Crea una ficha para organizar tus modelos de voz"
        onClose={() => { if (!createBusy) setCreateOpen(false); }}
        footer={
          <>
            <button className="btn" onClick={() => setCreateOpen(false)} disabled={createBusy}>Cancelar</button>
            <button className="btn btn-primary" onClick={() => void submitCreate()} disabled={createBusy}>{createBusy && <Loader2 size={14} className="spin" />} Crear personaje</button>
          </>
        }
      >
        <div className="flex-col gap-12">
          <div className="field">
            <label className="field-label">Nombre *</label>
            <input className="input" autoFocus value={createName} onChange={(e) => setCreateName(e.target.value)} placeholder="Ej.: Lucía" maxLength={80} onKeyDown={(e) => { if (e.key === "Enter") void submitCreate(); }} />
          </div>
          <div className="field">
            <label className="field-label">Descripción <span className="optional">opcional</span></label>
            <textarea className="textarea" rows={3} value={createDesc} onChange={(e) => setCreateDesc(e.target.value)} placeholder="Timbre, idioma, tono, contexto de uso…" />
          </div>
        </div>
      </Modal>

      {/* Modal importar modelo */}
      <Modal
        open={importOpen}
        title="Importar modelo RVC"
        subtitle="Se valida con PyTorch que el .pth es un modelo RVC real antes de copiarlo a la biblioteca"
        size="lg"
        onClose={() => { if (!importBusy) setImportOpen(false); }}
        footer={
          <>
            <button className="btn" onClick={() => setImportOpen(false)} disabled={importBusy}>Cancelar</button>
            <button className="btn btn-primary" onClick={() => void submitImport()} disabled={importBusy}>{importBusy ? <Loader2 size={15} className="spin" /> : <Upload size={15} />} {importBusy ? "Validando modelo…" : "Validar e importar"}</button>
          </>
        }
      >
        <div className="form-grid">
          <div className="field">
            <label className="field-label">Asignar a personaje</label>
            <select
              className="select"
              value={importForm.characterId}
              onChange={(e) => {
                const ch = characters.find((c) => c.id === e.target.value);
                setImportForm((p) => ({ ...p, characterId: e.target.value, characterName: ch?.name ?? "", description: ch?.description ?? "" }));
              }}
              disabled={importBusy}
            >
              <option value="">Crear personaje nuevo…</option>
              {characters.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
            </select>
          </div>
          <div className="field">
            <label className="field-label">Nombre del personaje *</label>
            <input className="input" value={importForm.characterName} onChange={(e) => setImportForm((p) => ({ ...p, characterName: e.target.value }))} disabled={importBusy || !!importForm.characterId} placeholder="Nombre visible en la biblioteca" maxLength={80} />
          </div>
          <div className="field col-span-2">
            <label className="field-label">Descripción del personaje <span className="optional">opcional</span></label>
            <input className="input" value={importForm.description} onChange={(e) => setImportForm((p) => ({ ...p, description: e.target.value }))} disabled={importBusy || (!!importForm.characterId && !!characters.find((c) => c.id === importForm.characterId)?.description)} placeholder="Solo se usa si el personaje es nuevo o no tenía descripción" />
          </div>
          <div className="field col-span-2">
            <label className="field-label">Archivo del modelo (.pth) *</label>
            <div className="input-with-btn">
              <input className="input mono" value={importForm.modelPath} readOnly placeholder="Selecciona un modelo RVC .pth" />
              <button className="btn" onClick={async () => { const f = await api.pickPthFile(); if (f) setImportForm((p) => ({ ...p, modelPath: f, name: p.name || baseName(f).replace(/\.pth$/i, "") })); }} disabled={importBusy}><FileAudio size={14} /> Examinar…</button>
            </div>
            <div className="field-hint">Debe ser un checkpoint de inferencia RVC (contiene weight/emb_g.weight y config).</div>
          </div>
          <div className="field col-span-2">
            <label className="field-label">Índice FAISS (.index) <span className="optional">opcional, recomendado</span></label>
            <div className="input-with-btn">
              <input className="input mono" value={importForm.indexPath} readOnly placeholder="Sin índice: podrás convertir con índice de búsqueda 0" />
              <button className="btn" onClick={async () => { const f = await api.pickIndexFile(); if (f) setImportForm((p) => ({ ...p, indexPath: f })); }} disabled={importBusy}><Package size={14} /> Examinar…</button>
              {importForm.indexPath && <button className="btn btn-sm btn-ghost" onClick={() => setImportForm((p) => ({ ...p, indexPath: "" }))} disabled={importBusy}>Quitar</button>}
            </div>
            <div className="field-hint">Se valida que sea un índice FAISS legible y de la dimensión correcta (768 para v2, 256 para v1).</div>
          </div>
          <div className="field">
            <label className="field-label">Nombre de la versión <span className="optional">opcional</span></label>
            <input className="input" value={importForm.name} onChange={(e) => setImportForm((p) => ({ ...p, name: e.target.value }))} placeholder="Ej.: Voz original v2" disabled={importBusy} maxLength={80} />
          </div>
          <div className="field">
            <label className="field-label">Notas <span className="optional">opcional</span></label>
            <input className="input" value={importForm.notes} onChange={(e) => setImportForm((p) => ({ ...p, notes: e.target.value }))} placeholder="Procedencia, licencia, permiso del titular…" disabled={importBusy} />
          </div>
          <div className="col-span-2 alert alert-info">
            <ShieldCheck size={17} />
            <div>Al importar confirmas que tienes derecho a usar este modelo de voz. Se copiará al almacenamiento de la aplicación; el archivo original no se modifica. La importación puede tardar unos segundos mientras el motor valida el modelo.</div>
          </div>
        </div>
      </Modal>

      {/* Confirmaciones */}
      <ConfirmDialog
        open={confirm?.type === "deleteCharacter"}
        title="¿Eliminar el personaje?"
        tone="danger"
        confirmLabel="Eliminar personaje"
        busy={busyAction === "confirm"}
        onConfirm={() => void confirmAction()}
        onCancel={() => setConfirm(null)}
      >
        {confirm?.type === "deleteCharacter" && (
          <>
            <p className="muted">Se eliminará «{confirm.character.name}» y sus {confirm.character.modelsCount} modelo(s) de la biblioteca. Esta acción no se puede deshacer.</p>
            <label className="checkbox">
              <input type="checkbox" checked={confirm.deleteFiles} onChange={(e) => setConfirm({ ...confirm, deleteFiles: e.target.checked })} />
              <span>Eliminar también los archivos .pth/.index y el avatar del disco (no se puede recuperar).</span>
            </label>
          </>
        )}
      </ConfirmDialog>
      <ConfirmDialog
        open={confirm?.type === "deleteModel"}
        title="¿Eliminar esta versión del modelo?"
        tone="danger"
        confirmLabel="Eliminar modelo"
        busy={busyAction === "confirm"}
        onConfirm={() => void confirmAction()}
        onCancel={() => setConfirm(null)}
      >
        {confirm?.type === "deleteModel" && (
          <>
            <p className="muted">Se quitará «{confirm.model.name}» de la biblioteca. Si es el modelo activo, se activará otra versión si existe.</p>
            <label className="checkbox">
              <input type="checkbox" checked={confirm.deleteFiles} onChange={(e) => setConfirm({ ...confirm, deleteFiles: e.target.checked })} />
              <span>Eliminar también los archivos del modelo (.pth e índice) del disco.</span>
            </label>
          </>
        )}
      </ConfirmDialog>
      <ConfirmDialog
        open={confirm?.type === "duplicate"}
        title="¿Duplicar el personaje?"
        confirmLabel="Duplicar con sus modelos"
        busy={busyAction === "confirm"}
        onConfirm={() => void confirmAction()}
        onCancel={() => setConfirm(null)}
      >
        {confirm?.type === "duplicate" && (
          <p className="muted">Se creará «{confirm.character.name} (copia)» con una copia física de sus {confirm.character.modelsCount} modelo(s), índice(s), avatar y metadatos. Puede tardar si los modelos son grandes y ocupará espacio adicional en disco.</p>
        )}
      </ConfirmDialog>
    </div>
  );
}
