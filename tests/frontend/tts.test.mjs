import test from "node:test";
import assert from "node:assert/strict";
import { engineStatusText, reconcileTtsSelection } from "../../src/ttsState.ts";

const sapi = { id: "sapi", name: "Windows SAPI", available: true, voices: 2, status: "ready", statusLabel: "Listo", reason: "", description: "" };
const piper = { id: "piper", name: "Piper (neuronal local)", available: true, voices: 1, status: "ready", statusLabel: "Listo", reason: "", description: "" };
const piperMissing = { id: "piper", name: "Piper (neuronal local)", available: false, voices: 0, status: "not_installed", statusLabel: "No instalado", reason: "Piper no esta instalado", description: "" };
const voices = [
  { id: "voz_es", name: "Voz ES", engine: "sapi", language: "es", culture: "es-ES", gender: "Female", description: "", available: true },
  { id: "voz_en", name: "Voz EN", engine: "sapi", language: "en", culture: "en-US", gender: "Female", description: "", available: true },
  { id: "es_ES-davefx-medium", name: "Davefx", engine: "piper", language: "es", culture: "es_ES", gender: "", description: "", available: true },
];

test("reconcile conserva una seleccion valida sin avisos", () => {
  const res = reconcileTtsSelection([sapi, piper], voices, { engine: "sapi", voice: "voz_es", language: "es" });
  assert.equal(res.changed, false);
  assert.deepEqual(res.notices, []);
  assert.deepEqual(res.selection, { engine: "sapi", voice: "voz_es", language: "es" });
});

test("reconcile cambia de motor no disponible y avisa (nunca en silencio)", () => {
  const res = reconcileTtsSelection([sapi, piperMissing], [voices[0], voices[1]], { engine: "piper", voice: "es_ES-davefx-medium", language: "es" });
  assert.equal(res.changed, true);
  assert.equal(res.selection.engine, "sapi");
  assert.equal(res.selection.voice, "voz_es");
  assert.equal(res.selection.language, "es");
  assert.match(res.notices.join(" "), /Piper.*no está disponible/i);
  assert.match(res.notices.join(" "), /Windows SAPI/i);
});

test("reconcile recupera un motor inexistente persistido", () => {
  const res = reconcileTtsSelection([sapi], voices.slice(0, 2), { engine: "motor_viejo", voice: "voz_vieja", language: "es" });
  assert.equal(res.selection.engine, "sapi");
  assert.equal(res.selection.voice, "voz_es");
  assert.equal(res.changed, true);
  assert.match(res.notices.join(" "), /no está disponible/i);
});

test("reconcile corrige voz que no pertenece al motor o idioma", () => {
  const wrongVoice = reconcileTtsSelection([sapi, piper], voices, { engine: "sapi", voice: "es_ES-davefx-medium", language: "es" });
  assert.equal(wrongVoice.selection.engine, "sapi");
  assert.equal(wrongVoice.selection.voice, "voz_es");
  assert.equal(wrongVoice.changed, true);
  assert.match(wrongVoice.notices.join(" "), /voz TTS guardada/i);

  const wrongLang = reconcileTtsSelection([sapi], voices.slice(0, 2), { engine: "sapi", voice: "voz_en", language: "fr" });
  assert.equal(wrongLang.selection.language, "en");
  assert.equal(wrongLang.selection.voice, "voz_en");
  assert.equal(wrongLang.changed, true);
  assert.match(wrongLang.notices.join(" "), /No hay voces/i);
});

test("reconcile sin motores disponibles conserva el motivo y limpia la voz", () => {
  const res = reconcileTtsSelection([piperMissing], [], { engine: "piper", voice: "voz_vieja", language: "es" });
  assert.equal(res.selection.engine, "piper");
  assert.equal(res.selection.voice, "");
  assert.equal(res.changed, true);
  assert.match(res.notices.join(" "), /no está disponible/i);
  assert.equal(engineStatusText(piperMissing), "No instalado");
  assert.equal(engineStatusText(sapi), "Listo");
  assert.equal(engineStatusText(null), "No disponible");
});
