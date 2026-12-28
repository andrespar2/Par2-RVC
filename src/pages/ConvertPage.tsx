import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  Download,
  FileAudio,
  Files,
  FolderOpen,
  Info,
  Loader2,
  Play,
  RefreshCw,
  Settings2,
  Trash2,
  Upload,
  X,
  XCircle,
} from "lucide-react";
import * as api from "../api";
import { useApp } from "../state/AppContext";
import type { ConversionBatch, ConversionResult } from "../types";
import { AudioPlayer } from "../components/AudioPlayer";
import { Alert, Badge, EmptyState, ProgressBar, SliderField } from "../components/ui";
import { baseName, formatBytes, formatDuration, formatDurationLong, formatElapsedClock } from "../utils";

export function ConvertPage() {
  const { characters, settings, toast, navigate, refreshSystem } = useApp();
  const models = useMemo(() => characters.flatMap((c) => c.models.map((m) => ({ ...m, ownerName: c.name }))), [characters]);
  const initialModel = useMemo(() => {
    const preset = window.sessionStorage.getItem("par2rvc.presetConvertModel");
    if (preset) window.sessionStorage.removeItem("par2rvc.presetConvertModel");
    const candidates = [preset, settings?.realtime.modelId, ...models.map((m) => m.id)];
    return candidates.find((id) => !!id && models.some((m) => m.id === id)) ?? "";
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const [files, setFiles] = useState<string[]>([]);
  const [selectedFile, setSelectedFile] = useState<string | null>(null);
  const [modelId, setModelId] = useState(initialModel);
  const [pitch, setPitch] = useState(0);
  const [indexRate, setIndexRate] = useState(0.5);
  const [protect, setProtect] = useState(0.33);
  const [rmsMix, setRmsMix] = useState(1.0);
  const [format, setFormat] = useState("wav");
  const [outputDir, setOutputDir] = useState<string | null>(null);
  const [suffix, setSuffix] = useState("");
  const [converting, setConverting] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number; current: string; message: string } | null>(null);
  const [fileStatus, setFileStatus] = useState<Record<string, { status: string; message: string }>>({});
  const [batch, setBatch] = useState<ConversionBatch | null>(null);
  const convertingRef = useRef(false);
  const selectedModel = models.find((m) => m.id === modelId) ?? null;

  const addFiles = useCallback((paths: string[]) => {
    if (paths.length === 0) return;
    setFiles((prev) => {
      const merged = [...prev];
      for (const p of paths) {
        if (p && !merged.includes(p)) merged.push(p);
      }
      return merged.slice(0, 200);
    });
    setSelectedFile((prev) => prev ?? paths[0] ?? null);
    setBatch(null);
    setFileStatus({});
  }, []);

  // Arrastrar y soltar desde el Explorador de Windows (eventos nativos de Tauri).
  useEffect(() => {
    let alive = true;
    let unlisten: (() => void) | null = null;
    (async () => {
      try {
        const webview = getCurrentWebview();
        const fn = await webview.onDragDropEvent((event) => {
          if (!alive) return;
          const payload = event.payload as unknown as { type: string; paths?: string[] };
          if (payload.type === "over" || payload.type === "enter") setDragging(true);
          else if (payload.type === "leave") setDragging(false);
          else if (payload.type === "drop") {
            setDragging(false);
            if (convertingRef.current) {
              toast("warning", "Conversión en curso", "Espera a que termine el lote actual para añadir más archivos.");
              return;
            }
            const audio = (payload.paths ?? []).filter((p) => api.AUDIO_EXTENSIONS.some((ext) => p.toLowerCase().endsWith(`.${ext}`)));
            if (audio.length === 0 && (payload.paths ?? []).length > 0) toast("warning", "Archivos no compatibles", "Suelta archivos de audio (WAV, MP3, FLAC, M4A, OGG…).");
            addFiles(audio);
          }
        });
        if (alive) unlisten = fn;
        else fn();
      } catch {
        // Si no estamos en una ventana Tauri (pruebas), ignorar.
      }
    })();
    return () => {
      alive = false;
      if (unlisten) unlisten();
    };
  }, [addFiles, toast]);

  // Progreso detallado por archivo.
  useEffect(() => {
    let alive = true;
    let unlisten: (() => void) | null = null;
    (async () => {
      const fn = await api.listenEvent<{ batchId: string; index: number; total: number; file: string; status: string; message: string; outputPath?: string }>("conversion://progress", (p) => {
        if (!alive || !p) return;
        setFileStatus((prev) => ({ ...prev, [p.file]: { status: p.status, message: p.message } }));
        setProgress({ done: p.index, total: p.total, current: baseName(p.file), message: p.message });
      });
      if (alive) unlisten = fn;
      else fn();
    })().catch(() => undefined);
    return () => {
      alive = false;
      if (unlisten) unlisten();
    };
  }, []);

  useEffect(() => {
    if (!selectedFile && files.length > 0) setSelectedFile(files[0]);
    if (selectedFile && !files.includes(selectedFile)) setSelectedFile(files[0] ?? null);
  }, [files, selectedFile]);

  const pickFiles = async () => {
    if (converting) return;
    const picked = await api.pickAudioFiles();
    addFiles(picked);
  };

  const pickFolder = async () => {
    if (converting) return;
    const folder = await api.pickFolder("Seleccionar carpeta con audios");
    if (!folder) return;
    try {
      const found = await api.scanAudioFolder(folder);
      if (found.length === 0) toast("warning", "Sin audios", "No se encontraron audios compatibles en la carpeta.");
      else {
        addFiles(found);
        toast("info", "Audios añadidos", `${found.length} archivo(s) encontrados en la carpeta.`);
      }
    } catch (e) {
      toast("error", "No se pudo leer la carpeta", api.errorMessage(e));
    }
  };

  const removeFile = (path: string) => {
    if (converting) return;
    setFiles((prev) => prev.filter((f) => f !== path));
    setBatch(null);
  };

  const onSelectModel = (id: string) => {
    setModelId(id);
    const m = models.find((x) => x.id === id);
    if (m && !m.indexPath && indexRate > 0) {
      setIndexRate(0);
      toast("info", "Modelo sin índice FAISS", "El índice de búsqueda se ha puesto a 0; puedes subirlo si importas un índice para este modelo.");
    }
  };

  const convert = async () => {
    if (!selectedModel) { toast("warning", "Selecciona un modelo", "Elige un personaje/modelo para convertir."); return; }
    if (files.length === 0) { toast("warning", "Añade archivos", "Selecciona o arrastra al menos un audio."); return; }
    if (indexRate > 0 && !selectedModel.indexPath) { toast("warning", "Índice no disponible", "El modelo no tiene índice FAISS; baja el índice de búsqueda a 0."); return; }
    convertingRef.current = true;
    setConverting(true);
    setBatch(null);
    setFileStatus({});
    setProgress({ done: 0, total: files.length, current: "", message: "Preparando lote…" });
    try {
      const res = await api.convertFiles({ files, modelId, params: { pitch, indexRate, protect, rmsMixRate: rmsMix }, format, outputDir, suffix: suffix.trim() || null });
      setBatch(res);
      if (res.completed > 0 && res.failed === 0) toast("success", "Conversión completada", `${res.completed} archivo(s) convertidos a ${format.toUpperCase()}. El original no se modificó.`);
      else if (res.completed > 0) toast("warning", "Conversión completada con errores", `${res.completed} correctos, ${res.failed} con error.`);
      else toast("error", "No se pudo convertir ningún archivo", res.results[0]?.error ?? "Revisa el registro y los archivos.");
      void refreshSystem(true);
    } catch (e) {
      toast("error", "La conversión falló", api.errorMessage(e));
    } finally {
      convertingRef.current = false;
      setConverting(false);
    }
  };

  const exportResult = async (r: ConversionResult) => {
    if (!r.outputPath) return;
    const ext = r.format;
    const dest = await api.pickSavePath(baseName(r.outputPath), [{ name: `Audio ${ext.toUpperCase()}`, extensions: [ext] }]);
    if (!dest) return;
    try {
      const saved = await api.copyFile(r.outputPath, dest);
      toast("success", "Audio exportado", saved);
    } catch (e) {
      toast("error", "No se pudo exportar el audio", api.errorMessage(e));
    }
  };

  const liveDone = Object.values(fileStatus).filter((s) => s.status === "completed" || s.status === "failed").length;
  const livePct = progress ? (liveDone / Math.max(1, progress.total)) * 100 : 0;
  const canConvert = !converting && files.length > 0 && !!modelId && (indexRate === 0 || !!selectedModel?.indexPath);

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <div className="eyebrow">Procesamiento por lotes</div>
          <h1 className="page-title">Conversión de grabaciones</h1>
          <p className="page-subtitle">Transforma archivos de audio con cualquier modelo RVC de tu biblioteca. Arrastra y suelta, previsualiza, compara original y resultado y expórtalo en WAV, MP3 o FLAC.</p>
        </div>
        <div className="page-actions">
          <Badge tone="accent">RVC real · sin recortes</Badge>
          <Badge tone="info">El original nunca se modifica</Badge>
        </div>
      </div>

      <div className="grid" style={{ gridTemplateColumns: "minmax(0, 1.06fr) minmax(0, 0.94fr)" }}>
        {/* Columna izquierda: archivos y configuración */}
        <div className="flex-col gap-16">
          <div className="card card-pad">
            <div className="card-header">
              <div>
                <h3 className="card-title"><Files size={16} /> 1 · Archivos de entrada</h3>
                <div className="card-subtitle">WAV, MP3, FLAC, M4A, OGG, OPUS, AAC, WMA… (hasta 200 archivos por lote)</div>
              </div>
              <Badge tone={files.length > 0 ? "accent" : "neutral"}>{files.length} archivo(s)</Badge>
            </div>

            <div className={`dropzone ${dragging ? "dragging" : ""}`} onClick={() => void pickFiles()} role="button" tabIndex={0}>
              <div className="dropzone-icon"><Upload size={20} /></div>
              <div className="grow">
                <div className="bold soft">{dragging ? "Suelta los audios aquí" : "Arrastra y suelta audios, o haz clic para seleccionarlos"}</div>
                <div className="small faint mt-4">Los archivos se leen en su ubicación original; los resultados se guardan aparte con metadatos de IA.</div>
              </div>
              <button className="btn btn-sm" onClick={(e) => { e.stopPropagation(); void pickFiles(); }} disabled={converting}><Upload size={14} /> Añadir</button>
              <button className="btn btn-sm" onClick={(e) => { e.stopPropagation(); void pickFolder(); }} disabled={converting}><FolderOpen size={14} /> Carpeta</button>
            </div>

            {files.length === 0 ? (
              <div className="mt-12">
                <EmptyState icon={<FileAudio size={20} />} title="Ningún audio añadido" text="Arrastra archivos aquí o pulsa «Añadir» para elegir uno o varios audios. También puedes importar una carpeta completa." />
              </div>
            ) : (
              <>
                <div className="list-stack mt-12" style={{ maxHeight: 250, overflowY: "auto", paddingRight: 2 }}>
                  {files.map((f) => {
                    const st = fileStatus[f];
                    const isSel = selectedFile === f;
                    return (
                      <div key={f} className={`list-item clickable ${isSel ? "selected" : ""}`} onClick={() => setSelectedFile(f)}>
                        <div className="list-item-icon"><FileAudio size={16} /></div>
                        <div className="list-item-main">
                          <div className="list-item-title" title={f}>{baseName(f)}</div>
                          <div className="list-item-sub" title={f}>{f}</div>
                        </div>
                        {st && (
                          <Badge tone={st.status === "completed" ? "success" : st.status === "failed" ? "danger" : "accent"}>
                            {st.status === "completed" ? "Listo" : st.status === "failed" ? "Error" : "Convirtiendo…"}
                          </Badge>
                        )}
                        <button className="btn btn-xs btn-ghost btn-icon" onClick={(e) => { e.stopPropagation(); removeFile(f); }} disabled={converting} title="Quitar de la lista"><X size={14} /></button>
                      </div>
                    );
                  })}
                </div>
                {selectedFile && (
                  <div className="mt-12">
                    <div className="small soft bold mb-8">Previsualizar original</div>
                    <AudioPlayer path={selectedFile} title={baseName(selectedFile)} />
                  </div>
                )}
                <div className="row-between mt-12">
                  <span className="small faint">Los archivos con error se muestran con su motivo; puedes reintentar el lote.</span>
                  <button className="btn btn-xs btn-ghost" onClick={() => { setFiles([]); setSelectedFile(null); setBatch(null); setFileStatus({}); }} disabled={converting}><Trash2 size={12} /> Vaciar lista</button>
                </div>
              </>
            )}
          </div>

          {batch && (
            <div className="card card-pad">
              <div className="card-header">
                <div>
                  <h3 className="card-title"><CheckCircle2 size={16} /> Resultados del lote</h3>
                  <div className="card-subtitle">{batch.completed} convertido(s) · {batch.failed} con error · {batch.total} total</div>
                </div>
                <Badge tone={batch.failed === 0 ? "success" : batch.completed > 0 ? "warning" : "danger"}>{batch.failed === 0 ? "Lote correcto" : batch.completed > 0 ? "Parcial" : "Fallido"}</Badge>
              </div>
              <div className="flex-col gap-14">
                {batch.results.map((r, idx) => (
                  <div key={`${r.inputPath}-${idx}`} className="card card-pad-sm" style={{ background: "rgba(5,8,14,0.35)" }}>
                    <div className="row-between wrap gap-8 mb-8">
                      <div className="row gap-8 min-w-0">
                        {r.status === "completed" ? <CheckCircle2 size={16} color="#34d399" /> : <XCircle size={16} color="#fb7185" />}
                        <span className="bold soft truncate" title={r.inputPath}>{baseName(r.inputPath)}</span>
                        <ArrowRight size={13} className="faint" />
                        <span className="small muted truncate" title={r.outputPath ?? ""}>{r.outputPath ? baseName(r.outputPath) : "Sin salida"}</span>
                      </div>
                      <div className="row gap-6">
                        {r.status === "completed" && <Badge tone="ai">IA</Badge>}
                        <Badge tone="neutral">{r.format.toUpperCase()}</Badge>
                        {r.status === "completed" && <span className="xsmall faint mono">{formatElapsedClock(r.elapsedMs / 1000)}</span>}
                      </div>
                    </div>
                    {r.status === "completed" && r.outputPath ? (
                      <>
                        <div className="grid grid-2 gap-10">
                          <div>
                            <div className="xsmall faint mb-4">ORIGINAL</div>
                            <AudioPlayer path={r.inputPath} compact />
                          </div>
                          <div>
                            <div className="xsmall faint mb-4">CONVERTIDO · {formatDuration(r.duration)}</div>
                            <AudioPlayer path={r.outputPath} compact />
                          </div>
                        </div>
                        <div className="row-between wrap gap-8 mt-8">
                          <span className="xsmall faint mono break grow" title={r.outputPath}>{r.outputPath}</span>
                          <div className="row gap-6">
                            <button className="btn btn-xs btn-primary" onClick={() => void exportResult(r)}><Download size={12} /> Exportar</button>
                            <button className="btn btn-xs" onClick={() => void api.revealPath(r.outputPath!).catch(() => toast("warning", "No se pudo abrir la carpeta"))}><FolderOpen size={12} /> Abrir carpeta</button>
                          </div>
                        </div>
                      </>
                    ) : (
                      <Alert tone="danger" title="No se pudo convertir este archivo">{r.error ?? "Error desconocido del motor."}</Alert>
                    )}
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>

        {/* Columna derecha: configuración */}
        <div className="flex-col gap-16">
          <div className="card card-pad">
            <div className="card-header">
              <div>
                <h3 className="card-title"><Settings2 size={16} /> 2 · Modelo y parámetros</h3>
                <div className="card-subtitle">Se usa el motor RVC (AstraF0 + HuBERT + índice + sintetizador).</div>
              </div>
            </div>
            {models.length === 0 ? (
              <Alert tone="warning" title="No hay modelos en la biblioteca">
                <div>Para convertir archivos necesitas un modelo RVC. Entrena una voz o importa un .pth (con su índice opcional).</div>
                <div className="row gap-8 mt-8">
                  <button className="btn btn-sm btn-primary" onClick={() => navigate("training")}>Entrenar voz</button>
                  <button className="btn btn-sm" onClick={() => navigate("library")}>Ir a la biblioteca</button>
                </div>
              </Alert>
            ) : (
              <div className="flex-col gap-12">
                <div className="field">
                  <label className="field-label">Modelo RVC *</label>
                  <select className="select" value={modelId} onChange={(e) => onSelectModel(e.target.value)} disabled={converting}>
                    <option value="">Selecciona un personaje / modelo…</option>
                    {characters.map((c) => {
                      if (c.models.length === 0) return null;
                      return (
                        <optgroup key={c.id} label={c.name}>
                          {c.models.map((m) => (
                            <option key={m.id} value={m.id}>{m.name} · {m.version.toUpperCase()} · {m.sampleRate / 1000} kHz{m.indexPath ? " · índice" : " · sin índice"}{m.id === c.activeModelId ? " ★" : ""}</option>
                          ))}
                        </optgroup>
                      );
                    })}
                  </select>
                  {selectedModel && (
                    <div className="field-hint">
                      {selectedModel.ownerName} · {formatBytes(selectedModel.sizeBytes)}{selectedModel.indexPath ? ` · índice FAISS (${formatBytes(selectedModel.indexSizeBytes)})` : " · sin índice FAISS (índice de búsqueda debe ser 0)"}
                      {!selectedModel.filesOk && <span className="err"> · archivos no encontrados</span>}
                    </div>
                  )}
                </div>
                <div className="grid grid-2 gap-12">
                  <SliderField label="Tono (pitch)" value={pitch} min={-24} max={24} step={1} onChange={setPitch} format={(v) => `${v > 0 ? "+" : ""}${v} st`} hint="Cambio de tono en semitonos (0 = voz original)." disabled={converting} />
                  <SliderField label="Índice de búsqueda (FAISS)" value={indexRate} min={0} max={1} step={0.01} onChange={setIndexRate} format={(v) => `${Math.round(v * 100)}%`} hint={selectedModel && !selectedModel.indexPath ? "Modelo sin índice: debe ser 0." : "Similitud con el timbre del modelo."} disabled={converting || (!!selectedModel && !selectedModel.indexPath)} />
                  <SliderField label="Protección de consonantes" value={protect} min={0} max={0.5} step={0.01} onChange={setProtect} format={(v) => `${Math.round(v * 100)}%`} hint="Conserva las consonantes y respiraciones originales." disabled={converting} />
                  <SliderField label="Mezcla de envolvente RMS" value={rmsMix} min={0} max={1} step={0.01} onChange={setRmsMix} format={(v) => `${Math.round(v * 100)}%`} hint="1 = envolvente del modelo; 0 = envolvente original." disabled={converting} />
                </div>
              </div>
            )}
          </div>

          <div className="card card-pad">
            <div className="card-header">
              <div>
                <h3 className="card-title"><FileAudio size={16} /> 3 · Salida</h3>
                <div className="card-subtitle">Nombre: {"{archivo}_{modelo}{sufijo}.{formato}"}</div>
              </div>
            </div>
            <div className="form-grid">
              <div className="field">
                <label className="field-label">Formato</label>
                <select className="select" value={format} onChange={(e) => setFormat(e.target.value)} disabled={converting}>
                  <option value="wav">WAV · PCM 16 bits (sin pérdida)</option>
                  <option value="mp3">MP3 · 192 kbps</option>
                  <option value="flac">FLAC · sin pérdida comprimido</option>
                </select>
              </div>
              <div className="field">
                <label className="field-label">Sufijo del nombre <span className="optional">opcional</span></label>
                <input className="input" value={suffix} onChange={(e) => setSuffix(e.target.value)} placeholder="Ej.: v2, toma1…" disabled={converting} maxLength={40} />
              </div>
              <div className="field col-span-2">
                <label className="field-label">Carpeta de salida</label>
                <div className="input-with-btn">
                  <input className="input mono" value={outputDir ?? "(predeterminada) carpeta de salidas del almacenamiento"} readOnly />
                  <button className="btn" onClick={async () => { const dir = await api.pickFolder("Seleccionar carpeta de salida"); if (dir) setOutputDir(dir); }} disabled={converting}><FolderOpen size={14} /> Elegir…</button>
                  {outputDir && <button className="btn btn-sm btn-ghost" onClick={() => setOutputDir(null)} disabled={converting}>Predeterminada</button>}
                </div>
                <div className="field-hint">Nunca se sobrescribe un archivo existente: si el nombre coincide se añade un número. El archivo original permanece intacto.</div>
              </div>
            </div>

            <div className="alert alert-info mt-12">
              <Info size={17} />
              <div>Los archivos convertidos se marcan como generados/modificados con IA en la base de datos y en sus metadatos (comentario «Generado o modificado con IA por Par2 RVC»). Se añaden automáticamente a <b>Grabaciones</b> y al historial.</div>
            </div>

            {converting && progress && (
              <div className="card-inset mt-12">
                <div className="row-between mb-8">
                  <span className="small soft bold row gap-6"><Loader2 size={14} className="spin" /> Convirtiendo {progress.done + 1 > progress.total ? progress.total : Math.min(progress.total, liveDone + 1)} de {progress.total}: {progress.current || "preparando…"}</span>
                  <span className="mono small">{livePct.toFixed(0)}%</span>
                </div>
                <ProgressBar value={livePct} animated size="lg" />
                <div className="small faint mt-8">{progress.message} · {liveDone} de {progress.total} finalizados</div>
              </div>
            )}

            <button className="btn btn-primary btn-lg btn-block mt-16" onClick={() => void convert()} disabled={!canConvert}>
              {converting ? <Loader2 size={17} className="spin" /> : <Play size={17} />}
              {converting ? "Convirtiendo lote…" : `Convertir ${files.length > 0 ? `${files.length} archivo(s)` : "lote"}${format ? ` a ${format.toUpperCase()}` : ""}`}
            </button>
            {models.length > 0 && !converting && !canConvert && (
              <div className="field-hint mt-8">
                {files.length === 0 ? "Añade al menos un audio para comenzar." : !modelId ? "Selecciona un modelo RVC." : indexRate > 0 && selectedModel && !selectedModel.indexPath ? "El modelo no tiene índice FAISS: baja el índice de búsqueda a 0." : ""}
              </div>
            )}
            <div className="field-hint mt-8">La primera conversión puede tardar más mientras el motor carga HuBERT, AstraF0 y el modelo en memoria. En CPU, audios largos requieren paciencia; el proceso no bloquea la interfaz.</div>
          </div>
        </div>
      </div>
    </div>
  );
}
