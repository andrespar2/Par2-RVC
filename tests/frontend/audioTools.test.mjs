import test from "node:test";
import assert from "node:assert/strict";
import {
  audioStageLabel,
  clampNoiseIntensity,
  defaultModeForModel,
  formatAudioToolElapsed,
  modesForModel,
  noiseMix,
  percentText,
} from "../../src/audioToolsState.ts";

const info = {
  separation: {
    models: [
      {
        id: "htdemucs",
        name: "HTDemucs",
        modes: [
          { id: "two_stems", label: "2 pistas", description: "", stems: ["vocals", "instrumental"] },
          { id: "four_stems", label: "4 pistas", description: "", stems: ["vocals", "drums", "bass", "other"] },
        ],
      },
      {
        id: "htdemucs_6s",
        name: "6s",
        modes: [
          { id: "two_stems", label: "2 pistas", description: "", stems: ["vocals", "instrumental"] },
          { id: "four_stems", label: "4 pistas", description: "", stems: ["vocals", "drums", "bass", "other"] },
          { id: "six_stems", label: "6 pistas", description: "", stems: ["vocals", "drums", "bass", "other", "guitar", "piano"] },
        ],
      },
    ],
  },
};

test("modos por modelo no ofrecen 6 pistas en htdemucs", () => {
  assert.deepEqual(modesForModel(info, "htdemucs").map((m) => m.id), ["two_stems", "four_stems"]);
  assert.deepEqual(modesForModel(info, "htdemucs_6s").map((m) => m.id), ["two_stems", "four_stems", "six_stems"]);
  assert.equal(modesForModel(info, "inexistente").length, 0);
  assert.equal(modesForModel(null, "htdemucs").length, 0);
});

test("modo por defecto prefiere 4 pistas y cae al primero si no existe", () => {
  assert.equal(defaultModeForModel(info, "htdemucs"), "four_stems");
  assert.equal(defaultModeForModel(info, "htdemucs_6s"), "four_stems");
  assert.equal(defaultModeForModel(info, "inexistente"), "");
  const onlyTwo = {
    separation: { models: [{ id: "m", name: "M", modes: [{ id: "two_stems", label: "2", description: "", stems: [] }] }] },
  };
  assert.equal(defaultModeForModel(onlyTwo, "m"), "two_stems");
});

test("intensidad de ruido se limita a 0..100 y se reparte seco/humedo", () => {
  assert.equal(clampNoiseIntensity(-20), 0);
  assert.equal(clampNoiseIntensity(150), 100);
  assert.equal(clampNoiseIntensity(42.6), 43);
  assert.equal(clampNoiseIntensity(Number.NaN), 100);
  assert.deepEqual(noiseMix(0), { wetPercent: 0, dryPercent: 100 });
  assert.deepEqual(noiseMix(100), { wetPercent: 100, dryPercent: 0 });
  assert.deepEqual(noiseMix(35), { wetPercent: 35, dryPercent: 65 });
});

test("etiquetas de etapa y tiempos legibles", () => {
  assert.equal(audioStageLabel("separating"), "Separando pistas");
  assert.equal(audioStageLabel("denoising"), "Reduciendo ruido");
  assert.equal(audioStageLabel("otra"), "otra");
  assert.equal(formatAudioToolElapsed(31.25), "31.3 s");
  assert.equal(formatAudioToolElapsed(75), "1 min 15 s");
  assert.equal(formatAudioToolElapsed(null), "—");
  assert.equal(percentText(33.4), "33 %");
  assert.equal(percentText(150), "100 %");
});
