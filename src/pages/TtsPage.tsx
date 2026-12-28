import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  Download,
  FileText,
  History as HistoryIcon,
  Info,
  Loader2,
  Plus,
  RefreshCw,
  Save,
  Sparkles,
  Speech,
  Trash2,
  Volume2,
  Wand2,
  XCircle,
} from "lucide-react";
import * as api from "../api";
import { useApp } from "../state/AppContext";
import { usePersistentState } from "../hooks/usePersistentState";
import type { TtsItem, TtsVoicesResponse } from "../types";
import { AudioPlayer } from "../components/AudioPlayer";
import { Alert, Badge, ConfirmDialog, EmptyState, LoadingBlock, SliderField } from "../components/ui";
import { baseName, formatDateTime, formatDuration, statusLabel, statusTone, truncate } from "../utils";
import { engineStatusText, reconcileTtsSelection } from "../ttsState";

interface TtsForm {
  text: string;
  language: string;
  engine: string;
  voice: string;
  rate: number;
  pitch: number;
  modelId: string;
  rvcPitch: number;
  rvcIndexRate: number;
  rvcProtect: number;
  format: string;
}

const DEFAULT_FORM: TtsForm = {
  text: "",
  language: "es",
  engine: "sapi",
  voice: "",
  rate: 1.0,
  pitch: 0,
  modelId: "",
  rvcPitch: 0,
  rvcIndexRate: 0.5,
  rvcProtect: 0.33,
  format: "wav",
};

const LANGUAGE_NAMES: Record<string, string> = { es: "Español", en: "English", fr: "Français", pt: "Português", de: "Deutsch", it: "Italiano" };

function languageLabel(code: string): string {
  return LANGUAGE_NAMES[code] ?? code.toUpperCase();
}

export function TtsPage() {
  const { characters, toast, settings } = useApp();
  const [voicesRes, setVoicesRes] = useState<TtsVoicesResponse | null>(null);
  const [voicesLoading, setVoicesLoading] = useState(true);
  const [voicesError, setVoicesError] = useState<string | null>(null);
  const [ttsNotice, setTtsNotice] = useState<string | null>(null);
  const [history, setHistory] = useState<TtsItem[]>([]);
  const [historyLoading, setHistoryLoading] = useState(true);
  const [form, setForm] = usePersistentState<TtsForm>("par2rvc.tts.form.v2", () => ({ ...DEFAULT_FORM, engine: settings?.tts.engine || "sapi", rate: settings?.tts.rate || 1.0, language: settings?.tts.language || "es" }));
  const [currentId, setCurrentId] = usePersistentState<string | null>("par2rvc.tts.currentId.v2", null);
  const [generating, setGenerating] = useState(false);
  const [saveState, setSaveState] = useState<"idle" | "saving" | "saved" | "error">("idle");
  const [savedAt, setSavedAt] = useState<string | null>(null);
  const [lastGenError, setLastGenError] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState<TtsItem | null>(null);
  const [deleteFiles, setDeleteFiles] = useState(true);
  const [deleting, setDeleting] = useState(false);

  const currentIdRef = useRef<string | null>(currentId);
  const applyingRef = useRef(false);
  const generatingRef = useRef(false);
  const formRef = useRef(form);

  useEffect(() => { currentIdRef.current = currentId; }, [currentId]);
  useEffect(() => { formRef.current = form; }, [form]);

  const models = useMemo(() => characters.flatMap((c) => c.models.map((m) => ({ ...m, ownerName: c.name }))), [characters]);
  const selectedModel = models.find((m) => m.id === form.modelId) ?? null;
  const currentItem = history.find((h) => h.id === currentId) ?? null;

  const loadHistory = useCallback(async () => {
    try {
      const list = await api.listTtsItems();
      setHistory(list);
      // Si el id persistido apunta a un borrador que ya no existe en este almacenamiento,
      // se limpia para crear uno nuevo en lugar de provocar errores al guardar/generar.
      const currentId = currentIdRef.current;
      if (currentId && !list.some((h) => h.id === currentId)) {
        currentIdRef.current = null;
        applyingRef.current = true;
        setCurrentId(null);
        setLastGenError(null);
        setTtsNotice(
          "El borrador TTS seleccionado ya no existe en este almacenamiento. Se creará uno nuevo al guardar o generar; el texto y la configuración se conservan.",
        );
      }
    } catch (e) {
      toast("error", "No se pudo cargar el historial TTS", api.errorMessage(e));
    } finally {
      setHistoryLoading(false);
    }
  }, [setCurrentId, toast]);

  const loadVoices = useCallback(async (refresh = false) => {
    setVoicesLoading(true);
    try {
      const res = await api.getTtsVoices(refresh);
      setVoicesRes(res);
      setVoicesError(null);
    } catch (e) {
      const msg = api.errorMessage(e);
      setVoicesError(msg);
      toast("error", "No se pudieron detectar los motores TTS", msg);
      setVoicesRes({ voices: [], engines: [] });
    } finally {
      setVoicesLoading(false);
    }
  }, [toast]);

  const refreshVoicesAndHistory = useCallback(async (refresh = false) => {
    await Promise.all([loadVoices(refresh), loadHistory()]);
  }, [loadVoices, loadHistory]);

  useEffect(() => {
    void refreshVoicesAndHistory();
  }, [refreshVoicesAndHistory]);

  const engines = voicesRes?.engines ?? [];
  const voices = voicesRes?.voices ?? [];
  const currentEngineInfo = engines.find((e) => e.id === form.engine) ?? null;
  const engineVoicesAll = voices.filter((v) => v.engine === form.engine);
  const engineVoicesForLang = engineVoicesAll.filter((v) => v.language === form.language);
  const voiceOptions = engineVoicesForLang.length > 0 ? engineVoicesForLang : engineVoicesAll;
  const languages = useMemo(() => {
    const set = new Set<string>();
    voices.forEach((v) => { if (v.engine === form.engine && v.language) set.add(v.language); });
    if (set.size === 0) { set.add("es"); set.add("en"); }
    if (form.language) set.add(form.language);
    return Array.from(set).sort();
  }, [voices, form.engine, form.language]);
  const selectedVoice = voices.find((v) => v.engine === form.engine && v.id === form.voice) ?? null;

  // Reconciliar motor/voz/idioma cada vez que cambia el catálogo real de motores/voces.
  useEffect(() => {
    if (voicesLoading || generatingRef.current) return;
    const res = voicesRes ?? { voices: [], engines: [] };
    const current = formRef.current;
    const rec = reconcileTtsSelection(res.engines, res.voices, {
      engine: current.engine,
      voice: current.voice,
      language: current.language,
    });
    if (rec.notices.length > 0) {
      const notice = rec.notices.join(" ");
      setTtsNotice((prev) => (prev === notice ? prev : notice));
    }
    if (rec.changed) {
      const next = { ...current, ...rec.selection };
      applyingRef.current = true;
      formRef.current = next;
      setForm(next);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [voicesLoading, voicesRes, form.engine, form.voice, form.language]);

  const upsertHistory = useCallback((item: TtsItem) => {
    setHistory((prev) => [item, ...prev.filter((h) => h.id !== item.id)].sort((a, b) => (a.updatedAt < b.updatedAt ? 1 : -1)));
  }, []);

  // Autosave del borrador (debounce 700 ms).
  useEffect(() => {
    if (applyingRef.current) {
      applyingRef.current = false;
      return;
    }
    if (generatingRef.current) return;
    const f = form;
    if (!f.text.trim() && !currentIdRef.current) {
      setSaveState("idle");
      return;
    }
    const timer = window.setTimeout(async () => {
      if (generatingRef.current) return;
      setSaveState("saving");
      try {
        const item = await api.ttsAutosave({
          id: currentIdRef.current,
          text: f.text,
          language: f.language,
          engine: f.engine,
          voice: f.voice,
          rate: f.rate,
          pitch: f.pitch,
          characterId: selectedModel?.characterId ?? null,
          modelId: f.modelId || null,
        });
        if (item.id && currentIdRef.current !== item.id) {
          // El backend puede devolver un id nuevo si la referencia persistida era huerfana.
          currentIdRef.current = item.id;
          applyingRef.current = true;
          setCurrentId(item.id);
        }
        upsertHistory(item);
        setSaveState("saved");
        setSavedAt(new Date().toLocaleTimeString("es-ES", { hour: "2-digit", minute: "2-digit", second: "2-digit" }));
      } catch (e) {
        setSaveState("error");
        // No toast repetitivo; se muestra el estado en la cabecera del editor.
      }
    }, 700);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [form, currentId]);

  const update = <K extends keyof TtsForm>(key: K, value: TtsForm[K]) => {
    setForm((prev) => ({ ...prev, [key]: value }));
  };

  const changeEngine = (engine: string) => {
    const cands = voices.filter((v) => v.engine === engine);
    const voice = cands.find((v) => v.language === form.language) ?? cands[0];
    applyingRef.current = true;
    setTtsNotice(null);
    setForm((prev) => ({ ...prev, engine, voice: voice?.id ?? "", language: voice?.language ?? prev.language }));
  };

  const changeLanguage = (language: string) => {
    const matching = voices.filter((v) => v.engine === form.engine && v.language === language);
    if (matching.length === 0) {
      toast("warning", "Sin voces en ese idioma", `${currentEngineInfo?.name ?? "El motor TTS"} no tiene voces para «${language}».`);
      return;
    }
    applyingRef.current = true;
    setTtsNotice(null);
    setForm((prev) => ({ ...prev, language, voice: matching.some((v) => v.id === prev.voice) ? prev.voice : matching[0].id }));
  };

  const changeModel = (modelId: string) => {
    const m = models.find((x) => x.id === modelId);
    applyingRef.current = true;
    setForm((prev) => {
      const next = { ...prev, modelId };
      if (m && !m.indexPath && prev.rvcIndexRate > 0) next.rvcIndexRate = 0;
      return next;
    });
    if (m && !m.indexPath) toast("info", "Modelo sin índice FAISS", "El índice de búsqueda RVC se ha puesto a 0 para este modelo.");
  };

  const applyItem = (item: TtsItem, loadFields: boolean) => {
    const sameId = currentIdRef.current === item.id;
    applyingRef.current = loadFields || !sameId;
    currentIdRef.current = item.id;
    setCurrentId(item.id);
    if (loadFields) {
      setTtsNotice(null);
      const p = (item.params ?? {}) as Record<string, unknown>;
      const next: TtsForm = {
        text: item.text,
        language: item.language || "es",
        engine: item.engine || "sapi",
        voice: item.voice || "",
        rate: typeof item.rate === "number" && item.rate > 0 ? item.rate : 1,
        pitch: typeof item.pitch === "number" ? item.pitch : 0,
        modelId: item.modelId || "",
        rvcPitch: typeof p.rvcPitch === "number" ? p.rvcPitch : 0,
        rvcIndexRate: typeof p.rvcIndexRate === "number" ? p.rvcIndexRate : 0.5,
        rvcProtect: typeof p.rvcProtect === "number" ? p.rvcProtect : 0.33,
        format: typeof p.format === "string" ? p.format : "wav",
      };
      formRef.current = next;
      setForm(next);
    }
    upsertHistory(item);
    setLastGenError(null);
    setSaveState("saved");
    setSavedAt(new Date().toLocaleTimeString("es-ES", { hour: "2-digit", minute: "2-digit", second: "2-digit" }));
  };

  const newText = () => {
    if (generating) return;
    applyingRef.current = true;
    currentIdRef.current = null;
    setCurrentId(null);
    setLastGenError(null);
    setForm((prev) => ({ ...prev, text: "" }));
    setSaveState("idle");
    setSavedAt(null);
  };

  const canGenerate = !generating && form.text.trim().length > 0 && !!currentEngineInfo?.available && !!selectedVoice && !(selectedModel && form.rvcIndexRate > 0 && !selectedModel.indexPath);

  const generate = async () => {
    if (!canGenerate) {
      if (!form.text.trim()) toast("warning", "Escribe un texto", "El campo de texto está vacío.");
      else if (!currentEngineInfo?.available) toast("warning", "Motor TTS no disponible", "El motor seleccionado es una dependencia pendiente. Instálalo o elige otro.");
      else if (!selectedVoice) toast("warning", "Selecciona una voz", "Elige una voz del motor TTS.");
      else if (selectedModel && !selectedModel.indexPath) toast("warning", "Índice RVC no disponible", "Baja el índice de búsqueda RVC a 0 o elige otro modelo.");
      return;
    }
    generatingRef.current = true;
    setGenerating(true);
    setLastGenError(null);
    try {
      // Asegurar que el texto actual tiene un borrador persistido antes de generar.
      let id = currentIdRef.current;
      if (!id) {
        const draft = await api.ttsAutosave({
          text: form.text, language: form.language, engine: form.engine, voice: form.voice, rate: form.rate, pitch: form.pitch,
          characterId: selectedModel?.characterId ?? null, modelId: form.modelId || null,
        });
        id = draft.id;
        currentIdRef.current = id;
        applyingRef.current = true;
        setCurrentId(id);
        upsertHistory(draft);
      }
      const item = await api.ttsGenerate({
        id,
        text: form.text,
        language: form.language,
        engine: form.engine,
        voice: form.voice,
        rate: form.rate,
        pitch: form.pitch,
        characterId: selectedModel?.characterId ?? null,
        modelId: form.modelId || null,
        rvcPitch: form.rvcPitch,
        rvcIndexRate: form.rvcIndexRate,
        rvcProtect: form.rvcProtect,
        format: form.format,
      });
      applyItem(item, false);
      toast("success", "Audio generado", selectedModel ? `Voz base TTS + conversión RVC con «${selectedModel.name}» (${form.format.toUpperCase()}).` : `Voz TTS generada con ${currentEngineInfo?.name} (${form.format.toUpperCase()}).`);
    } catch (e) {
      const msg = api.errorMessage(e);
      setLastGenError(msg);
      toast("error", "No se pudo generar el audio", msg);
      void loadHistory();
      if (/motor|voz|sapi|piper|disponible|instalad/i.test(msg)) void loadVoices(true);
    } finally {
      generatingRef.current = false;
      setGenerating(false);
    }
  };

  const exportAudio = async (path: string | null | undefined, suggestedName?: string) => {
    if (!path) return;
    const ext = (path.split(".").pop() || form.format).toLowerCase();
    const dest = await api.pickSavePath(suggestedName ?? baseName(path), [{ name: `Audio ${ext.toUpperCase()}`, extensions: [ext] }]);
    if (!dest) return;
    try {
      const saved = await api.copyFile(path, dest);
      toast("success", "Audio exportado", saved);
    } catch (e) {
      toast("error", "No se pudo exportar el audio", api.errorMessage(e));
    }
  };

  const confirmDeleteItem = async () => {
    if (!confirmDelete) return;
    setDeleting(true);
    try {
      await api.deleteTtsItem(confirmDelete.id, deleteFiles);
      setHistory((prev) => prev.filter((h) => h.id !== confirmDelete.id));
      if (currentIdRef.current === confirmDelete.id) {
        currentIdRef.current = null;
        setCurrentId(null);
        setForm((prev) => ({ ...prev, text: "" }));
      }
      setConfirmDelete(null);
      toast("success", "Elemento TTS eliminado", deleteFiles ? "Se eliminaron el texto y sus audios." : "Se conservaron los archivos de audio.");
    } catch (e) {
      toast("error", "No se pudo eliminar el elemento", api.errorMessage(e));
    } finally {
      setDeleting(false);
    }
  };

  const textLen = form.text.length;
  const overLimit = textLen > 10000;
  const unavailableEngines = engines.filter((e) => !e.available);
  const noVoicesAtAll = !voicesLoading && voices.length === 0;

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <div className="eyebrow">Dos etapas · TTS local + RVC</div>
          <h1 className="page-title">Texto a voz</h1>
          <p className="page-subtitle">Escribe un texto, genéralo con un motor TTS local (Windows SAPI o Piper) y, si lo deseas, conviértelo a la voz de tu personaje con RVC. Se guardan el texto, la voz base y el audio convertido.</p>
        </div>
        <div className="page-actions">
          <Badge tone="accent" icon={<Sparkles size={12} />}>TTS local · sin nube</Badge>
          <button className="btn btn-sm" onClick={() => void refreshVoicesAndHistory(true)} disabled={generating || voicesLoading}><RefreshCw size={14} /> Actualizar voces</button>
        </div>
      </div>

      {ttsNotice && (
        <div className="alert alert-info mb-16" role="status">
          <Info size={17} />
          <div className="grow break">{ttsNotice}</div>
          <button className="btn btn-xs btn-ghost" onClick={() => setTtsNotice(null)}>Entendido</button>
        </div>
      )}

      {noVoicesAtAll ? (
        <div className="card card-pad">
          <Alert tone={voicesError ? "danger" : "warning"} title={voicesError ? "No se pudieron detectar los motores TTS" : "No hay ningún motor TTS disponible"}>
            <div className="break">
              {voicesError ? `Error consultando el catálogo TTS: ${voicesError}` : "No se detectaron voces utilizables en ningún motor TTS."}
              <div className="mt-8">
                {engines.map((e) => (
                  <div key={e.id}><b>{e.name}:</b> {engineStatusText(e)}{e.reason ? ` — ${e.reason}` : ""}</div>
                ))}
              </div>
              <div className="mt-8">No se simulará ninguna generación: instala las voces de idioma en Windows (Configuración → Hora e idioma → Voz) o ejecuta <span className="code-block" style={{ display: "inline-block", padding: "1px 6px" }}>powershell -ExecutionPolicy Bypass -File scripts\setup_engine.ps1</span> para instalar Piper y sus voces locales. También puedes pulsar «Actualizar voces» tras corregir la instalación.</div>
            </div>
          </Alert>
        </div>
      ) : (
        <div className="grid" style={{ gridTemplateColumns: "minmax(0, 1.06fr) minmax(0, 0.94fr)" }}>
          {/* Editor y configuración */}
          <div className="flex-col gap-16">
            <div className="card card-pad">
              <div className="card-header">
                <div>
                  <h3 className="card-title"><FileText size={16} /> 1 · Texto a sintetizar</h3>
                  <div className="card-subtitle">El borrador se guarda automáticamente en la base de datos y se conserva al cerrar la aplicación.</div>
                </div>
                <div className="row gap-8">
                  <Badge tone={saveState === "error" ? "danger" : saveState === "saving" ? "warning" : saveState === "saved" ? "success" : "neutral"} icon={saveState === "saving" ? <Loader2 size={11} className="spin" /> : saveState === "saved" ? <CheckCircle2 size={11} /> : saveState === "error" ? <XCircle size={11} /> : <Save size={11} />}>
                    {saveState === "saving" ? "Guardando…" : saveState === "saved" ? `Guardado${savedAt ? ` ${savedAt}` : ""}` : saveState === "error" ? "Error al guardar" : currentId ? "Guardado" : "Borrador nuevo"}
                  </Badge>
                  <button className="btn btn-sm" onClick={newText} disabled={generating}><Plus size={14} /> Nuevo texto</button>
                </div>
              </div>
              <textarea
                className="textarea"
                style={{ minHeight: 250, fontSize: 14.5 }}
                value={form.text}
                onChange={(e) => update("text", e.target.value)}
                placeholder="Escribe aquí el texto que quieres convertir en voz… Por ejemplo: «Hola, bienvenidos a mi canal. Hoy vamos a hablar de…»"
                disabled={generating}
                maxLength={10000}
                spellCheck
              />
              <div className="row-between mt-8">
                <span className="small faint">Puedes escribir hasta 10.000 caracteres. El texto original se guarda con cada elemento del historial.</span>
                <span className={`mono small ${overLimit ? "err" : "faint"}`}>{textLen} / 10000</span>
              </div>
            </div>

            <div className="card card-pad">
              <div className="card-header">
                <div>
                  <h3 className="card-title"><Wand2 size={16} /> 2 · Motor TTS y conversión RVC</h3>
                  <div className="card-subtitle">Etapa 1: el motor TTS crea la voz base. Etapa 2 (opcional): RVC la convierte al personaje.</div>
                </div>
              </div>
              <div className="form-grid">
                <div className="field">
                  <label className="field-label">Motor TTS</label>
                  <div className="row gap-8">
                    <select className="select grow" value={form.engine} onChange={(e) => changeEngine(e.target.value)} disabled={generating || voicesLoading}>
                      {engines.map((e) => (
                        <option key={e.id} value={e.id} disabled={!e.available}>{e.name} — {engineStatusText(e)}{e.available ? ` (${e.voices} voz${String(e.voices) === "1" ? "" : "es"})` : ""}</option>
                      ))}
                    </select>
                    {currentEngineInfo && (
                      <Badge tone={currentEngineInfo.available ? "success" : currentEngineInfo.status === "error" ? "danger" : "warning"}>{engineStatusText(currentEngineInfo)}</Badge>
                    )}
                  </div>
                  {currentEngineInfo && <div className="field-hint">{currentEngineInfo.description}</div>}
                  {currentEngineInfo && !currentEngineInfo.available && currentEngineInfo.reason && (
                    <div className="field-hint err break">{currentEngineInfo.reason}</div>
                  )}
                </div>
                <div className="field">
                  <label className="field-label">Voz TTS ({voiceOptions.length} disponibles)</label>
                  <select className="select" value={form.voice} onChange={(e) => update("voice", e.target.value)} disabled={generating || voicesLoading || !currentEngineInfo?.available || voiceOptions.length === 0}>
                    {voiceOptions.length === 0 && <option value="">{currentEngineInfo?.available ? "Sin voces para este motor" : "Motor no disponible"}</option>}
                    {voiceOptions.map((v) => <option key={`${v.engine}:${v.id}`} value={v.id}>{v.name}{v.gender ? ` · ${v.gender}` : ""}</option>)}
                  </select>
                  <div className="field-hint">
                    {selectedVoice?.description ?? (currentEngineInfo?.available ? "Selecciona una voz." : "El motor seleccionado no está disponible; revisa el motivo indicado arriba.")}
                  </div>
                </div>
                <div className="field">
                  <label className="field-label">Idioma</label>
                  <select className="select" value={form.language} onChange={(e) => changeLanguage(e.target.value)} disabled={generating || voicesLoading || engineVoicesAll.length === 0}>
                    {languages.map((l) => <option key={l} value={l}>{languageLabel(l)} ({l})</option>)}
                  </select>
                  <div className="field-hint">Solo se muestran los idiomas con voces instaladas para el motor seleccionado.</div>
                </div>
                <div className="field">
                  <label className="field-label">Formato de salida</label>
                  <select className="select" value={form.format} onChange={(e) => update("format", e.target.value)} disabled={generating}>
                    <option value="wav">WAV · PCM 16 bits</option>
                    <option value="mp3">MP3 · 192 kbps</option>
                    <option value="flac">FLAC · sin pérdida</option>
                  </select>
                  <div className="field-hint">La voz base TTS se guarda siempre como WAV; el resultado final se codifica a este formato.</div>
                </div>
                <SliderField label="Velocidad de habla" value={form.rate} min={0.5} max={2.0} step={0.05} onChange={(v) => update("rate", v)} format={(v) => `${v.toFixed(2)}×`} hint="1.00× = velocidad normal del motor TTS." disabled={generating} />
                <SliderField label="Entonación TTS (pitch)" value={form.pitch} min={-12} max={12} step={1} onChange={(v) => update("pitch", v)} format={(v) => `${v > 0 ? "+" : ""}${v} st`} hint="Depende del motor: SAPI y Piper no permiten cambiar el pitch TTS; usa el pitch RVC de abajo." disabled />
              </div>

              <div className="divider" />
              <div className="row-between mb-8">
                <span className="small soft bold row gap-6"><Speech size={14} /> Etapa 2 · Conversión con personaje RVC (opcional)</span>
                {selectedModel ? <Badge tone="accent">{selectedModel.ownerName}</Badge> : <Badge tone="neutral">Solo TTS</Badge>}
              </div>
              <div className="field mb-12">
                <label className="field-label">Personaje / modelo RVC</label>
                <select className="select" value={form.modelId} onChange={(e) => changeModel(e.target.value)} disabled={generating}>
                  <option value="">Sin conversión RVC — guardar solo la voz base del motor TTS</option>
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
                <div className="field-hint">
                  {selectedModel ? `Se generará la voz base con ${currentEngineInfo?.name ?? "TTS"} y después RVC la convertirá a «${selectedModel.name}». Se guardan ambas.` : "RVC es un sistema de conversión de voz, no un TTS: sin un modelo RVC seleccionado solo se genera la voz sintética del motor TTS."}
                </div>
              </div>
              <div className="grid grid-3 gap-12">
                <SliderField label="Pitch RVC" value={form.rvcPitch} min={-24} max={24} step={1} onChange={(v) => update("rvcPitch", v)} format={(v) => `${v > 0 ? "+" : ""}${v} st`} disabled={generating || !selectedModel} />
                <SliderField label="Índice RVC" value={form.rvcIndexRate} min={0} max={1} step={0.01} onChange={(v) => update("rvcIndexRate", v)} format={(v) => `${Math.round(v * 100)}%`} disabled={generating || !selectedModel || (!!selectedModel && !selectedModel.indexPath)} hint={selectedModel && !selectedModel.indexPath ? "Modelo sin índice." : undefined} />
                <SliderField label="Protección RVC" value={form.rvcProtect} min={0} max={0.5} step={0.01} onChange={(v) => update("rvcProtect", v)} format={(v) => `${Math.round(v * 100)}%`} disabled={generating || !selectedModel} />
              </div>

              {unavailableEngines.length > 0 && (
                <div className="alert alert-warning mt-12">
                  <AlertTriangle size={17} />
                  <div>
                    <b>Motores TTS no disponibles:</b>
                    {unavailableEngines.map((e) => (
                      <div key={e.id} className="small">{e.name} — {engineStatusText(e)}{e.reason ? `: ${e.reason}` : ` (${e.description})`}</div>
                    ))}
                  </div>
                </div>
              )}

              {lastGenError && !generating && (
                <div className="alert alert-danger mt-12"><XCircle size={17} /><div className="break"><b>Error de generación:</b> {lastGenError}</div></div>
              )}

              <button className="btn btn-primary btn-lg btn-block mt-16" onClick={() => void generate()} disabled={!canGenerate}>
                {generating ? <Loader2 size={17} className="spin" /> : <Wand2 size={17} />}
                {generating ? (selectedModel ? "Sintetizando y convirtiendo con RVC…" : "Sintetizando voz…") : selectedModel ? "Generar voz con TTS + RVC" : "Generar voz (solo TTS)"}
              </button>
              {generating && <div className="field-hint center mt-8">La generación se ejecuta en el motor local. En CPU, la conversión RVC puede tardar bastante; puedes seguir usando otras secciones mientras tanto.</div>}
              {!generating && !canGenerate && (
                <div className="field-hint mt-8">
                  {!form.text.trim() ? "Escribe un texto para habilitar la generación." : !currentEngineInfo?.available ? `El motor TTS seleccionado no está disponible (${engineStatusText(currentEngineInfo)}${currentEngineInfo?.reason ? `: ${currentEngineInfo.reason}` : ""}).` : !selectedVoice ? "Selecciona una voz TTS válida para el motor e idioma activos." : "Revisa la configuración RVC seleccionada."}
                </div>
              )}
            </div>
          </div>

          {/* Resultado e historial */}
          <div className="flex-col gap-16">
            <div className="card card-pad">
              <div className="card-header">
                <div>
                  <h3 className="card-title"><Volume2 size={16} /> Resultado</h3>
                  <div className="card-subtitle">{currentItem ? `${formatDateTime(currentItem.updatedAt)} · ${currentEngineInfo?.name ?? currentItem.engine}` : "Sin elemento seleccionado"}</div>
                </div>
                {currentItem && <Badge tone={statusTone(currentItem.status)}>{statusLabel(currentItem.status)}</Badge>}
              </div>
              {!currentItem ? (
                <EmptyState icon={<Speech size={22} />} title="Aún no hay audio generado" text="Escribe un texto y pulsa «Generar voz». Aquí verás la voz base del TTS y, si eliges un personaje, el audio convertido con RVC." />
              ) : (
                <div className="flex-col gap-12">
                  {currentItem.status === "edited" && (
                    <div className="alert alert-warning"><AlertTriangle size={17} /><div>El texto o la configuración cambiaron después de la última generación. Pulsa «Generar voz» para actualizar el audio; abajo puedes escuchar la versión anterior.</div></div>
                  )}
                  {currentItem.error && (
                    <div className="alert alert-danger"><XCircle size={17} /><div className="break"><b>Error:</b> {currentItem.error}</div></div>
                  )}
                  <div className="card-inset">
                    <div className="xsmall faint mb-4">TEXTO ORIGINAL</div>
                    <div className="small soft selectable" style={{ maxHeight: 86, overflowY: "auto", whiteSpace: "pre-wrap" }}>{currentItem.text}</div>
                  </div>
                  <div>
                    <div className="row-between mb-6">
                      <span className="small soft bold row gap-6"><Badge tone="neutral">1</Badge> Voz base TTS · {currentItem.engine === "piper" ? "Piper" : "Windows SAPI"}</span>
                      {currentItem.rawAudioPath && <button className="btn btn-xs" onClick={() => void exportAudio(currentItem.rawAudioPath, `voz_base_${currentItem.id.slice(0, 8)}.wav`)}><Download size={12} /> Exportar base</button>}
                    </div>
                    {currentItem.rawAudioPath ? <AudioPlayer path={currentItem.rawAudioPath} title={`Voz sintética · ${currentItem.voice}`} /> : <div className="small faint">Sin audio base.</div>}
                  </div>
                  <div>
                    <div className="row-between mb-6">
                      <span className="small soft bold row gap-6"><Badge tone="accent">2</Badge> {currentItem.modelId ? "Voz convertida con RVC" : "Voz final (solo TTS)"}</span>
                      <div className="row gap-6">
                        {currentItem.outputPath && <Badge tone="ai">IA</Badge>}
                        {currentItem.outputPath && <button className="btn btn-xs btn-primary" onClick={() => void exportAudio(currentItem.outputPath)}><Download size={12} /> Exportar audio</button>}
                      </div>
                    </div>
                    {currentItem.outputPath ? (
                      <>
                        <AudioPlayer path={currentItem.outputPath} title={`${currentItem.modelId ? currentItem.characterName ?? "RVC" : "TTS"} · ${formatDuration(currentItem.duration)} · ${baseName(currentItem.outputPath)}`} />
                        <div className="row-between wrap gap-8 mt-8">
                          <span className="xsmall faint">{currentItem.modelId ? "Generado con TTS + RVC" : "Generado con TTS"} · metadatos de IA incrustados · guardado también en Grabaciones</span>
                          <button className="btn btn-xs" onClick={() => void api.revealPath(currentItem.outputPath!).catch(() => toast("warning", "No se pudo abrir la carpeta"))}>Abrir carpeta</button>
                        </div>
                      </>
                    ) : (
                      <div className="small faint">{generating ? "Generando audio final…" : currentItem.error ? "No se generó el audio final." : "Sin audio final todavía."}</div>
                    )}
                  </div>
                  <div className="kv-grid">
                    <div className="kv"><div className="kv-label">Motor</div><div className="kv-value">{currentItem.engine === "piper" ? "Piper" : "Windows SAPI"}</div></div>
                    <div className="kv"><div className="kv-label">Voz</div><div className="kv-value">{currentItem.voice || "—"}</div></div>
                    <div className="kv"><div className="kv-label">Personaje RVC</div><div className="kv-value">{currentItem.characterName ?? "Sin conversión RVC"}</div></div>
                    <div className="kv"><div className="kv-label">Duración</div><div className="kv-value">{currentItem.duration > 0 ? formatDuration(currentItem.duration) : "—"}</div></div>
                  </div>
                </div>
              )}
            </div>

            <div className="card card-pad">
              <div className="card-header">
                <div>
                  <h3 className="card-title"><HistoryIcon size={16} /> Historial de textos y audios</h3>
                  <div className="card-subtitle">Se guardan el texto original, la voz base TTS y el audio convertido. Haz clic para volver a abrir un elemento.</div>
                </div>
                <Badge tone="neutral">{history.length}</Badge>
              </div>
              {historyLoading ? (
                <LoadingBlock label="Cargando historial…" />
              ) : history.length === 0 ? (
                <EmptyState icon={<HistoryIcon size={20} />} title="Sin historial todavía" text="Cada texto que escribas se guarda como borrador; al generar se añaden los audios y el resultado final." />
              ) : (
                <div className="list-stack" style={{ maxHeight: 420, overflowY: "auto", paddingRight: 2 }}>
                  {history.map((item) => (
                    <div key={item.id} className={`list-item clickable ${item.id === currentId ? "selected" : ""}`} onClick={() => { if (!generating) applyItem(item, true); }}>
                      <div className="list-item-icon"><Speech size={16} /></div>
                      <div className="list-item-main">
                        <div className="list-item-title" title={item.text}>{truncate(item.text || "(borrador vacío)", 78)}</div>
                        <div className="list-item-sub">
                          {item.createdAt ? formatDateTime(item.updatedAt) : ""} · {item.engine === "piper" ? "Piper" : "SAPI"}{item.modelId ? ` + RVC (${item.modelId.slice(0, 6)}…)` : " · solo TTS"}{item.duration > 0 ? ` · ${formatDuration(item.duration)}` : ""}
                        </div>
                      </div>
                      <Badge tone={statusTone(item.status)}>{statusLabel(item.status)}</Badge>
                      <button className="btn btn-xs btn-ghost btn-icon" disabled={generating} onClick={(e) => { e.stopPropagation(); setDeleteFiles(true); setConfirmDelete(item); }} title="Eliminar del historial"><Trash2 size={13} /></button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
        </div>
      )}

      <ConfirmDialog
        open={!!confirmDelete}
        title="¿Eliminar este elemento del historial TTS?"
        tone="danger"
        confirmLabel="Eliminar"
        busy={deleting}
        onConfirm={() => void confirmDeleteItem()}
        onCancel={() => setConfirmDelete(null)}
      >
        <p className="muted">Se quitará el texto «{truncate(confirmDelete?.text ?? "", 80)}» del historial. Los audios ya guardados en Grabaciones son independientes.</p>
        <label className="checkbox">
          <input type="checkbox" checked={deleteFiles} onChange={(e) => setDeleteFiles(e.target.checked)} />
          <span>Eliminar también el texto y los archivos de audio (base TTS y convertido) de la carpeta TTS.</span>
        </label>
      </ConfirmDialog>
    </div>
  );
}
