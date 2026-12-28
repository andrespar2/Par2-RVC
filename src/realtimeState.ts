import type {
  RealtimeConfigSnapshot,
  RealtimeInfo,
  RealtimeParams,
  RealtimeSettings,
  RealtimeStats,
} from "./types";

/** Opciones manuales de bloque (ms); incluye bloques grandes para CPU. */
export const REALTIME_BLOCK_OPTIONS = [100, 160, 250, 400, 600, 800, 1000, 1200, 1600, 2000];

/** Algoritmos F0 realmente disponibles en este motor. RMVPE/FCPE no vienen en el runtime. */
export const REALTIME_F0_OPTIONS = [
  { value: "auto", label: "Automático (AstraF0)" },
  { value: "astraf0", label: "AstraF0" },
];
export const REALTIME_F0_AVAILABLE = ["astraf0"];

function clamp(value: number, min: number, max: number, fallback: number): number {
  const n = Number(value);
  if (!Number.isFinite(n)) return fallback;
  return Math.min(max, Math.max(min, n));
}

/**
 * Normaliza rangos permitidos sin tocar los valores manuales guardados.
 * El modo automático no sobrescribe `blockMs`, `extraMs`, `crossfadeMs`, `pitch` ni
 * `pitchAuto`: el worker decide su configuracion de ejecucion y el usuario conserva
 * sus controles manuales para cuando regrese a Manual.
 */
export function normalizeRealtimeParams(params: RealtimeParams): RealtimeParams {
  const f0 = String(params.f0Method || "auto").toLowerCase();
  return {
    ...params,
    pitch: Math.round(clamp(params.pitch, -24, 24, 0)),
    indexRate: clamp(params.indexRate, 0, 1, 0.5),
    protect: clamp(params.protect, 0, 0.5, 0.33),
    rmsMixRate: clamp(params.rmsMixRate, 0, 1, 1),
    volume: clamp(params.volume, 0, 2, 1),
    blockMs: Math.round(clamp(params.blockMs, 100, 2000, 250)),
    crossfadeMs: Math.round(clamp(params.crossfadeMs, 20, 200, 50)),
    extraMs: Math.round(clamp(params.extraMs, 500, 5000, 2500)),
    autoConfig: params.autoConfig !== false,
    vadEnabled: params.vadEnabled !== false,
    pitchAuto: params.pitchAuto === true,
    f0Method: f0 === "astraf0" ? "astraf0" : "auto",
  };
}

/** Cambia entre modo automatico y manual conservando intactos los valores manuales. */
export function setRealtimeConfigMode(params: RealtimeParams, autoConfig: boolean): RealtimeParams {
  return { ...params, autoConfig };
}

/** Activa/desactiva la recomendacion automatica de pitch sin borrar el semitono manual. */
export function setRealtimePitchMode(params: RealtimeParams, pitchAuto: boolean): RealtimeParams {
  return { ...params, pitchAuto };
}

/** Construye los parametros iniciales a partir de los ajustes persistidos y dispositivos. */
export function buildRealtimeInitialParams(
  settings: RealtimeSettings | undefined,
  devices: Array<{ id: string; isInput: boolean; isDefault?: boolean }>,
  presetModelId = "",
): RealtimeParams {
  const inputs = devices.filter((d) => d.isInput);
  const outputs = devices.filter((d) => !d.isInput);
  const pickInput = inputs.find((d) => d.id === settings?.inputDevice) ?? inputs.find((d) => d.isDefault) ?? inputs[0];
  const pickOutput = outputs.find((d) => d.id === settings?.outputDevice) ?? outputs.find((d) => d.isDefault) ?? outputs[0];
  return normalizeRealtimeParams({
    inputDevice: pickInput?.id ?? "",
    outputDevice: pickOutput?.id ?? "",
    modelId: presetModelId || settings?.modelId || "",
    pitch: settings?.pitch ?? 0,
    indexRate: settings?.indexRate ?? 0.5,
    protect: settings?.protect ?? 0.33,
    rmsMixRate: settings?.rmsMixRate ?? 1,
    volume: settings?.volume ?? 1,
    blockMs: settings?.blockMs ?? 250,
    crossfadeMs: settings?.crossfadeMs ?? 50,
    extraMs: settings?.extraMs ?? 2500,
    monitor: settings?.monitor ?? true,
    record: false,
    autoConfig: settings?.autoConfig ?? true,
    vadEnabled: settings?.vadEnabled ?? true,
    pitchAuto: settings?.pitchAuto ?? false,
    f0Method: settings?.f0Method ?? "auto",
  });
}

export interface RealtimeConfigUsed {
  blockMs: number;
  extraMs: number;
  crossfadeMs: number;
  source: "live" | "info" | "manual";
}

/** Configuracion realmente en uso en la sesion activa (prioriza la notificada por el worker). */
export function realtimeConfigUsed(stats: RealtimeStats | null, info: RealtimeInfo | null): RealtimeConfigUsed {
  const cfg: RealtimeConfigSnapshot | undefined = stats?.config;
  const auto = cfg?.auto_config ?? stats?.worker?.auto_config ?? info?.autoConfig;
  const workerCfg = stats?.worker?.config as Record<string, unknown> | undefined;
  const block =
    cfg?.block_ms_effective ??
    auto?.block_ms ??
    (typeof workerCfg?.block_ms_effective === "number" ? workerCfg.block_ms_effective : undefined) ??
    stats?.worker?.block_ms_effective ??
    info?.blockMsEffective ??
    info?.blockMs;
  const extra =
    cfg?.extra_ms ??
    auto?.extra_ms ??
    (typeof workerCfg?.extra_ms === "number" ? workerCfg.extra_ms : undefined) ??
    info?.extraMs;
  const crossfade =
    cfg?.crossfade_ms ??
    auto?.crossfade_ms ??
    (typeof workerCfg?.crossfade_ms === "number" ? workerCfg.crossfade_ms : undefined) ??
    info?.crossfadeMs;
  if (cfg || auto || workerCfg) {
    return {
      blockMs: block ?? 0,
      extraMs: extra ?? 0,
      crossfadeMs: crossfade ?? 0,
      source: "live",
    };
  }
  if (info) {
    return {
      blockMs: block ?? 0,
      extraMs: extra ?? 0,
      crossfadeMs: crossfade ?? 0,
      source: "info",
    };
  }
  return { blockMs: 0, extraMs: 0, crossfadeMs: 0, source: "manual" };
}

export type RealtimeStabilityLevel = "idle" | "waiting" | "stable" | "warning" | "critical";

export interface RealtimeStability {
  level: RealtimeStabilityLevel;
  title: string;
  detail: string;
  hardwareInsufficient: boolean;
  inferSlow: boolean;
  underruns: number;
  autoMode: boolean;
}

/**
 * Resumen honesto de estabilidad para la interfaz: distingue hardware insuficiente,
 * inestabilidad, cortes y funcionamiento estable sin prometer tiempo real en CPU.
 */
export function summarizeRealtimeStability(
  stats: RealtimeStats | null,
  info: RealtimeInfo | null,
  paramsAutoConfig: boolean,
): RealtimeStability {
  const worker = stats?.worker;
  const auto = worker?.auto_config ?? stats?.config?.auto_config ?? info?.autoConfig;
  const autoMode = auto?.enabled ?? info?.autoConfig?.enabled ?? paramsAutoConfig;
  const cfg = realtimeConfigUsed(stats, info);
  const blockMs = cfg.blockMs || info?.blockMsEffective || info?.blockMs || 0;
  const rtf = worker?.avg_realtime_factor && worker.avg_realtime_factor > 0 ? worker.avg_realtime_factor : 0;
  const inferMs = stats?.inferMs ?? 0;
  const inferSlow = rtf > 0.95 || (rtf === 0 && inferMs > 0 && blockMs > 0 && inferMs > blockMs * 0.9);
  const underruns = stats?.underruns ?? 0;
  const frames = stats?.frames ?? 0;
  const hardwareInsufficient = auto?.hardware_insufficient === true;
  const stableFlag = auto?.stable !== false;
  const base = { hardwareInsufficient, inferSlow, underruns, autoMode };

  if (!info) {
    return { ...base, level: "idle", title: "Sin sesión activa", detail: "" };
  }
  if (!stats || frames === 0) {
    return {
      ...base,
      level: "waiting",
      title: "Esperando primeros bloques",
      detail: auto?.reason || "Midiendo el rendimiento real del motor…",
    };
  }
  if (hardwareInsufficient) {
    return {
      ...base,
      level: "critical",
      title: "Hardware insuficiente para tiempo real",
      detail:
        auto?.reason ||
        "La inferencia supera el tiempo real incluso con bloques grandes. Se descarta audio obsoleto para no acumular latencia; usa una GPU compatible o un modelo más ligero.",
    };
  }
  if (!stableFlag) {
    return {
      ...base,
      level: "warning",
      title: "Reproducción inestable",
      detail: auto?.reason || "Se detectaron cortes sostenidos; el hardware no mantiene el tiempo real de forma estable.",
    };
  }
  if (underruns > 0) {
    return {
      ...base,
      level: "warning",
      title: `Se detectaron ${underruns} corte(s) de audio`,
      detail: autoMode
        ? "El modo automático ajustará el tamaño de bloque si hay margen; también puedes cambiar a Manual, usar la GPU o cerrar aplicaciones que consuman CPU/RAM."
        : "Aumenta el tamaño de bloque, usa la GPU si está disponible o cierra aplicaciones que consuman CPU/RAM.",
    };
  }
  if (inferSlow) {
    return {
      ...base,
      level: "warning",
      title: `La inferencia (${inferMs.toFixed(0)} ms) es más lenta que el bloque (${blockMs.toFixed(0)} ms)`,
      detail: autoMode
        ? "El modo automático aumentará el bloque si es posible; si el hardware no alcanza el tiempo real lo indicará con claridad y descartará audio obsoleto para evitar latencia acumulada."
        : "En modo manual el sistema respeta tus valores; aumenta el bloque a 600–2000 ms o usa una GPU compatible. La conversión funciona, pero la latencia será mayor y puede haber cortes.",
    };
  }
  if (frames <= 3) {
    return {
      ...base,
      level: "waiting",
      title: "Midiendo estabilidad",
      detail: auto?.reason || "Recopilando mediciones de los primeros bloques…",
    };
  }
  return {
    ...base,
    level: "stable",
    title: "Audio estable",
    detail: `${frames} bloques procesados sin cortes detectados${autoMode && auto?.reason ? ` · ${auto.reason}` : ""}.`,
  };
}

export function f0AlgorithmLabel(method: string | undefined): string {
  const value = (method || "auto").toLowerCase();
  if (value === "astraf0") return "AstraF0";
  return "Automático (AstraF0)";
}

export function pitchInfoFromStats(stats: RealtimeStats | null, info: RealtimeInfo | null) {
  return stats?.config?.pitch ?? stats?.worker?.pitch ?? info?.pitch ?? null;
}
