import type { AudioToolMode, AudioToolModel, AudioToolsInfo } from "./types";

/** Limita la intensidad de reducción de ruido al rango 0..max (por defecto 100). */
export function clampNoiseIntensity(value: number, max = 100): number {
  const limit = Number.isFinite(max) && max > 0 ? max : 100;
  const n = Number(value);
  if (!Number.isFinite(n)) return Math.round(limit);
  return Math.round(Math.min(limit, Math.max(0, n)));
}

/** Reparto seco/húmedo de la mezcla de RNNoise a partir de la intensidad 0..100. */
export function noiseMix(value: number): { wetPercent: number; dryPercent: number } {
  const wet = clampNoiseIntensity(value, 100);
  return { wetPercent: wet, dryPercent: 100 - wet };
}

/** Modos de separación disponibles para un modelo concreto (nunca ofrece 6 pistas si no las soporta). */
export function modesForModel(info: AudioToolsInfo | null, modelId: string): AudioToolMode[] {
  const model: AudioToolModel | undefined = info?.separation.models.find((m) => m.id === modelId);
  return model?.modes ?? [];
}

/** Modo por defecto para un modelo: 4 pistas si existe, si no el primero. */
export function defaultModeForModel(info: AudioToolsInfo | null, modelId: string): string {
  const modes = modesForModel(info, modelId);
  return modes.find((m) => m.id === "four_stems")?.id ?? modes[0]?.id ?? "";
}

/** Etiqueta legible de cada etapa de progreso de los workers de audio. */
export function audioStageLabel(stage: string): string {
  const map: Record<string, string> = {
    preparing: "Preparando audio",
    loading: "Cargando modelo",
    separating: "Separando pistas",
    saving: "Guardando resultados",
    denoising: "Reduciendo ruido",
    completed: "Completado",
  };
  return map[stage] ?? stage;
}

export function formatAudioToolElapsed(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || (seconds as unknown) === "") return "—";
  const value = Number(seconds);
  if (!Number.isFinite(value) || value < 0) return "—";
  if (value < 60) return `${value.toFixed(1)} s`;
  const mins = Math.floor(value / 60);
  const secs = Math.round(value - mins * 60);
  return `${mins} min ${secs.toString().padStart(2, "0")} s`;
}

export function percentText(value: number | null | undefined): string {
  const n = Number(value);
  if (!Number.isFinite(n)) return "0 %";
  return `${Math.max(0, Math.min(100, n)).toFixed(0)} %`;
}
