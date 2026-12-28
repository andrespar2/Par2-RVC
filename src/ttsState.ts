import type { TtsEngineInfo, TtsVoice } from "./types";

export interface TtsSelection {
  engine: string;
  voice: string;
  language: string;
}

export interface TtsReconcileResult {
  selection: TtsSelection;
  changed: boolean;
  notices: string[];
}

export function engineStatusText(engine: TtsEngineInfo | null | undefined): string {
  if (!engine) return "No disponible";
  if (engine.available) return "Listo";
  return engine.statusLabel || "No disponible";
}

/**
 * Reconcilia la selección persistida de motor/voz/idioma con el catálogo real detectado.
 * - Si el motor guardado no existe o no está disponible, selecciona el primer motor usable
 *   y lo notifica (nunca cambia en silencio).
 * - Si la voz no pertenece al motor/idioma activo, elige una voz válida y lo notifica.
 * - Si no hay ningún motor disponible, conserva el motor guardado y deja la voz vacía para
 *   que la interfaz muestre el motivo real sin bloquear la aplicación.
 */
export function reconcileTtsSelection(
  engines: TtsEngineInfo[],
  voices: TtsVoice[],
  current: TtsSelection,
): TtsReconcileResult {
  const notices: string[] = [];
  const usableEngines = engines.filter(
    (e) => e.available && voices.some((v) => v.engine === e.id),
  );
  const currentEngine = engines.find((e) => e.id === current.engine) ?? null;
  let engine = current.engine;

  if (!usableEngines.some((e) => e.id === engine)) {
    const target = usableEngines[0];
    if (!target) {
      const reason = currentEngine
        ? currentEngine.reason || engineStatusText(currentEngine)
        : "no está registrado en el catálogo de motores";
      if (currentEngine || current.voice) {
        notices.push(`El motor TTS seleccionado no está disponible (${reason}).`);
      }
      return {
        selection: { engine, voice: "", language: current.language || "es" },
        changed: current.voice !== "",
        notices,
      };
    }
    const oldName = currentEngine?.name ?? (current.engine || "(vacío)");
    const reason = currentEngine
      ? currentEngine.reason || engineStatusText(currentEngine)
      : "ya no existe en este catálogo";
    notices.push(
      `El motor TTS guardado «${oldName}» no está disponible (${reason}). Se seleccionó «${target.name}».`,
    );
    engine = target.id;
  }

  const engineInfo = engines.find((e) => e.id === engine) ?? null;
  const engineVoices = voices.filter((v) => v.engine === engine);
  let language = current.language || "es";
  let languageVoices = engineVoices.filter((v) => v.language === language);

  if (languageVoices.length === 0 && engineVoices.length > 0) {
    const fallback =
      engineVoices.find((v) => v.id === current.voice) ?? engineVoices[0];
    const previousLanguage = language;
    language = fallback.language || "es";
    languageVoices = engineVoices.filter((v) => v.language === language);
    notices.push(
      `No hay voces de «${engineInfo?.name ?? engine}» para el idioma seleccionado (${previousLanguage.toUpperCase()}). Se cambió a ${language.toUpperCase()} con la voz «${fallback.name}».`,
    );
  }

  const choices = languageVoices.length > 0 ? languageVoices : engineVoices;
  let voice = current.voice;
  if (!choices.some((v) => v.id === voice)) {
    const chosen = choices[0];
    if (chosen) {
      if (voice) {
        notices.push(
          `La voz TTS guardada «${voice}» no está disponible en «${engineInfo?.name ?? engine}». Se seleccionó «${chosen.name}».`,
        );
      }
      voice = chosen.id;
      language = chosen.language || language;
    } else {
      voice = "";
    }
  }

  return {
    selection: { engine, voice, language },
    changed:
      engine !== current.engine ||
      voice !== current.voice ||
      language !== current.language,
    notices,
  };
}
