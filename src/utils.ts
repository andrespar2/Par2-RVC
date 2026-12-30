export function cn(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(" ");
}

export function formatDuration(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return "0:00";
  const total = Math.round(seconds);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}` : `${m}:${String(s).padStart(2, "0")}`;
}

export function formatDurationLong(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds <= 0) return "0 s";
  if (seconds < 60) return `${seconds < 10 ? seconds.toFixed(1) : Math.round(seconds)} s`;
  const total = Math.round(seconds);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h} h ${m} min`;
  return `${m} min ${s} s`;
}

export function formatEta(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds <= 0) return "Calculando…";
  if (seconds < 60) return `${Math.ceil(seconds)} s`;
  const m = Math.floor(seconds / 60);
  const s = Math.round(seconds % 60);
  if (m < 60) return `${m} min ${s} s`;
  const h = Math.floor(m / 60);
  return `${h} h ${m % 60} min`;
}

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)));
  const value = bytes / Math.pow(1024, i);
  return `${value.toFixed(i === 0 ? 0 : value >= 100 ? 0 : value >= 10 ? 1 : 2)} ${units[i]}`;
}

export function formatDate(iso: string | null | undefined): string {
  if (!iso) return "—";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleDateString("es-ES", { day: "2-digit", month: "short", year: "numeric" });
}

export function formatDateTime(iso: string | null | undefined): string {
  if (!iso) return "—";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString("es-ES", { day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function formatTime(iso: string | null | undefined): string {
  if (!iso) return "—";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleTimeString("es-ES", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function timeAgo(iso: string | null | undefined): string {
  if (!iso) return "—";
  const d = new Date(iso).getTime();
  if (Number.isNaN(d)) return iso;
  const diff = Math.max(0, (Date.now() - d) / 1000);
  if (diff < 45) return "hace unos segundos";
  if (diff < 3600) return `hace ${Math.round(diff / 60)} min`;
  if (diff < 86400) return `hace ${Math.round(diff / 3600)} h`;
  if (diff < 86400 * 7) return `hace ${Math.round(diff / 86400)} d`;
  return formatDate(iso);
}

export function rmsToDb(rms: number): number {
  if (!Number.isFinite(rms) || rms <= 0.000001) return -60;
  return Math.max(-60, Math.min(0, 20 * Math.log10(rms)));
}

export function rmsPercent(rms: number): number {
  const db = rmsToDb(rms);
  return Math.max(0, Math.min(100, ((db + 60) / 60) * 100));
}

export function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

export function baseName(path: string | null | undefined): string {
  if (!path) return "";
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

export function dirName(path: string | null | undefined): string {
  if (!path) return "";
  const idx = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/"));
  return idx > 0 ? path.slice(0, idx) : path;
}

export function truncate(text: string, max: number): string {
  if (text.length <= max) return text;
  return `${text.slice(0, Math.max(0, max - 1)).trimEnd()}…`;
}

export function statusLabel(status: string): string {
  const map: Record<string, string> = {
    queued: "En cola",
    preparing: "Preparando",
    running: "En curso",
    paused: "Pausado",
    cancelling: "Cancelando",
    interrupted: "Interrumpido",
    exporting: "Exportando",
    completed: "Completado",
    done: "Completado",
    failed: "Con error",
    error: "Con error",
    cancelled: "Cancelado",
    draft: "Borrador",
    edited: "Editado",
    generating: "Generando",
    pending: "Pendiente",
    ready: "Listo",
    training: "Entrenando",
    corrupt: "Corrupto",
    ok: "Correcto",
  };
  return map[status] ?? status;
}

export function statusTone(status: string): "success" | "warning" | "danger" | "info" | "neutral" | "accent" {
  switch (status) {
    case "completed":
    case "done":
    case "ready":
    case "ok":
      return "success";
    case "running":
    case "preparing":
    case "exporting":
    case "generating":
    case "training":
      return "accent";
    case "paused":
    case "queued":
    case "pending":
    case "interrupted":
    case "cancelled":
    case "draft":
    case "edited":
    case "cancelling":
      return "warning";
    case "failed":
    case "error":
    case "corrupt":
      return "danger";
    default:
      return "neutral";
  }
}

export function sourceLabel(source: string): string {
  switch (source) {
    case "microphone":
      return "Micrófono · tiempo real";
    case "conversion":
      return "Conversión de archivo";
    case "tts":
      return "Texto a voz";
    case "separation":
      return "Separación de pistas";
    case "denoise":
      return "Reducción de ruido";
    default:
      return source;
  }
}

export function categoryLabel(category: string): string {
  const map: Record<string, string> = {
    all: "Todo",
    training: "Entrenamiento",
    conversion: "Conversión",
    tts: "Texto a voz",
    recording: "Grabaciones",
    realtime: "Tiempo real",
    library: "Biblioteca",
    dataset: "Datasets",
    audio: "Audio",
    admin: "Administración",
    settings: "Configuración",
    system: "Sistema",
  };
  return map[category] ?? category;
}

export function stageLabel(stage: string): string {
  const map: Record<string, string> = {
    queued: "En cola",
    preparing: "Preparando",
    starting: "Iniciando motor",
    preprocess: "Preprocesado de audio",
    pitch: "Extracción de pitch (AstraF0)",
    hubert: "Extracción de características (HuBERT)",
    prepare: "Preparando lista y configuración",
    train: "Entrenamiento de la red",
    index: "Índice FAISS",
    verify: "Verificación y exportación",
    completed: "Completado",
    export: "Exportación",
  };
  return map[stage] ?? stage;
}

export function formatElapsedClock(seconds: number | null | undefined): string {
  return formatDuration(seconds ?? 0);
}

export function safeJsonParse<T>(raw: string | null, fallback: T): T {
  if (!raw) return fallback;
  try {
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}
