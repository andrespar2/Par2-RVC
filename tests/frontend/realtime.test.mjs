import test from "node:test";
import assert from "node:assert/strict";
import {
  buildRealtimeInitialParams,
  f0AlgorithmLabel,
  normalizeRealtimeParams,
  realtimeConfigUsed,
  setRealtimeConfigMode,
  setRealtimePitchMode,
  summarizeRealtimeStability,
} from "../../src/realtimeState.ts";

const baseParams = {
  inputDevice: "mic",
  outputDevice: "spk",
  modelId: "m1",
  pitch: -4,
  indexRate: 0.5,
  protect: 0.33,
  rmsMixRate: 1,
  volume: 1,
  blockMs: 600,
  crossfadeMs: 80,
  extraMs: 900,
  monitor: true,
  record: false,
  autoConfig: true,
  vadEnabled: true,
  pitchAuto: false,
  f0Method: "auto",
};

test("normalize conserva los valores manuales aunque el modo automatico este activo", () => {
  const n = normalizeRealtimeParams(baseParams);
  assert.equal(n.autoConfig, true);
  assert.equal(n.blockMs, 600);
  assert.equal(n.crossfadeMs, 80);
  assert.equal(n.extraMs, 900);
  assert.equal(n.pitch, -4);
  assert.equal(n.pitchAuto, false);
  assert.equal(n.f0Method, "auto");
});

test("normalize limita rangos invalidos sin romper el modo", () => {
  const n = normalizeRealtimeParams({
    ...baseParams,
    blockMs: 99999,
    crossfadeMs: 1,
    extraMs: 99999,
    pitch: 100,
    volume: -3,
    indexRate: 5,
    protect: 1,
    f0Method: "rmvpe",
  });
  assert.equal(n.blockMs, 2000);
  assert.equal(n.crossfadeMs, 20);
  assert.equal(n.extraMs, 5000);
  assert.equal(n.pitch, 24);
  assert.equal(n.volume, 0);
  assert.equal(n.indexRate, 1);
  assert.equal(n.protect, 0.5);
  // Algoritmos no disponibles no se simulan: se normaliza a auto (AstraF0).
  assert.equal(n.f0Method, "auto");
});

test("cambiar entre automatico y manual no borra los controles manuales", () => {
  const manual = setRealtimeConfigMode(baseParams, false);
  assert.equal(manual.autoConfig, false);
  assert.equal(manual.blockMs, 600);
  assert.equal(manual.crossfadeMs, 80);
  assert.equal(manual.extraMs, 900);
  const backAuto = setRealtimeConfigMode(manual, true);
  assert.equal(backAuto.autoConfig, true);
  assert.equal(backAuto.blockMs, 600);
  assert.equal(backAuto.crossfadeMs, 80);
  assert.equal(backAuto.extraMs, 900);
  assert.equal(backAuto.pitch, -4);
});

test("activar o desactivar pitch automatico conserva el semitono manual", () => {
  const auto = setRealtimePitchMode(baseParams, true);
  assert.equal(auto.pitchAuto, true);
  assert.equal(auto.pitch, -4);
  const manual = setRealtimePitchMode({ ...auto, pitch: 5 }, false);
  assert.equal(manual.pitchAuto, false);
  assert.equal(manual.pitch, 5);
});

test("buildRealtimeInitialParams usa ajustes persistidos y defaults compatibles", () => {
  const devices = [
    { id: "mic2", isInput: true, isDefault: false },
    { id: "spk2", isInput: false, isDefault: true },
  ];
  const restored = buildRealtimeInitialParams(
    {
      inputDevice: "mic2",
      outputDevice: "spk-old",
      modelId: "modelo-x",
      pitch: 3,
      indexRate: 0.2,
      protect: 0.4,
      rmsMixRate: 1,
      volume: 0.8,
      blockMs: 1000,
      crossfadeMs: 60,
      extraMs: 1200,
      monitor: false,
      monitorGain: 0,
      autoConfig: false,
      vadEnabled: false,
      pitchAuto: true,
      f0Method: "astraf0",
    },
    devices,
  );
  assert.equal(restored.inputDevice, "mic2");
  assert.equal(restored.outputDevice, "spk2"); // dispositivo inexistente -> default
  assert.equal(restored.modelId, "modelo-x");
  assert.equal(restored.autoConfig, false);
  assert.equal(restored.vadEnabled, false);
  assert.equal(restored.pitchAuto, true);
  assert.equal(restored.f0Method, "astraf0");
  assert.equal(restored.blockMs, 1000);
  assert.equal(restored.monitor, false);

  // Ajustes ausentes (instalacion nueva): automatico activo, pitch automatico desactivado.
  const defaults = buildRealtimeInitialParams(undefined, devices);
  assert.equal(defaults.autoConfig, true);
  assert.equal(defaults.vadEnabled, true);
  assert.equal(defaults.pitchAuto, false);
  assert.equal(defaults.pitch, 0);
  assert.equal(defaults.f0Method, "auto");
  assert.equal(defaults.modelId, "");

  const withPreset = buildRealtimeInitialParams(undefined, devices, "preset-model");
  assert.equal(withPreset.modelId, "preset-model");
});

test("realtimeConfigUsed prioriza la configuracion viva del worker", () => {
  const info = {
    active: true,
    inputDevice: "mic",
    outputDevice: "spk",
    inputSampleRate: 48000,
    outputSampleRate: 48000,
    targetSampleRate: 40000,
    blockMs: 1200,
    blockMsEffective: 1200,
    blockFrame16k: 19200,
    extraMs: 500,
    crossfadeMs: 50,
    latencyHintMs: 1260,
    engineDevice: "cpu",
    monitor: true,
    record: false,
    recordingPath: null,
    modelId: "m",
    modelName: "M",
    characterId: null,
    startedAt: "",
    logPath: "",
  };
  const stats = {
    inputRms: 0.1,
    outputRms: 0.1,
    latencyMs: 3000,
    inferMs: 3000,
    underruns: 0,
    overruns: 0,
    dropped: 0,
    frames: 5,
    elapsedSeconds: 10,
    config: {
      kind: "config",
      block_ms: 1600,
      block_ms_effective: 1600,
      extra_ms: 500,
      crossfade_ms: 50,
    },
  };
  const used = realtimeConfigUsed(stats, info);
  assert.equal(used.blockMs, 1600);
  assert.equal(used.extraMs, 500);
  assert.equal(used.crossfadeMs, 50);
  assert.equal(used.source, "live");
  assert.equal(realtimeConfigUsed(null, info).blockMs, 1200);
});

function statsWith(overrides) {
  return {
    inputRms: 0.1,
    outputRms: 0.1,
    latencyMs: 1500,
    inferMs: 1200,
    underruns: 0,
    overruns: 0,
    dropped: 0,
    frames: 8,
    elapsedSeconds: 20,
    worker: {
      avg_realtime_factor: 1.0,
      auto_config: {
        enabled: true,
        block_ms: 1200,
        extra_ms: 500,
        crossfade_ms: 50,
        changes: 0,
        stable: true,
        hardware_insufficient: false,
        reason: "CPU detectada",
      },
      pitch: {
        enabled: false,
        manual_pitch: 2,
        applied_semitones: 2,
        recommended_semitones: null,
        last_median_f0_hz: null,
        locked: false,
        reason: "Pitch manual",
      },
    },
    ...overrides,
  };
}

const activeInfo = {
  active: true,
  inputDevice: "mic",
  outputDevice: "spk",
  inputSampleRate: 48000,
  outputSampleRate: 48000,
  targetSampleRate: 40000,
  blockMs: 1200,
  blockMsEffective: 1200,
  blockFrame16k: 19200,
  latencyHintMs: 1260,
  engineDevice: "cpu",
  monitor: true,
  record: false,
  recordingPath: null,
  modelId: "m",
  modelName: "M",
  characterId: null,
  startedAt: "",
  logPath: "",
};

test("estabilidad: hardware insuficiente se informa como critico y no como estable", () => {
  const st = statsWith({
    worker: {
      avg_realtime_factor: 4.3,
      auto_config: {
        enabled: true,
        block_ms: 2000,
        extra_ms: 500,
        crossfade_ms: 50,
        changes: 4,
        stable: false,
        hardware_insufficient: true,
        reason: "La inferencia (5000 ms) supera el tiempo real disponible incluso con bloques de 2000 ms.",
      },
    },
  });
  const s = summarizeRealtimeStability(st, activeInfo, true);
  assert.equal(s.level, "critical");
  assert.equal(s.hardwareInsufficient, true);
  assert.match(s.title, /Hardware insuficiente/i);
  assert.match(s.detail, /2000 ms/);
});

test("estabilidad: inferencia lenta en automatico explica que se adaptara; en manual pide ajustar", () => {
  const autoStats = statsWith({ inferMs: 3200 });
  const sAuto = summarizeRealtimeStability(autoStats, activeInfo, true);
  assert.equal(sAuto.level, "warning");
  assert.equal(sAuto.inferSlow, true);
  assert.match(sAuto.detail, /automático/i);

  const manualStats = statsWith({
    inferMs: 3200,
    worker: {
      avg_realtime_factor: 2.6,
      auto_config: {
        enabled: false,
        block_ms: 1200,
        extra_ms: 500,
        crossfade_ms: 50,
        changes: 0,
        stable: true,
        hardware_insufficient: false,
        reason: "Modo manual",
      },
    },
  });
  const sManual = summarizeRealtimeStability(manualStats, activeInfo, false);
  assert.equal(sManual.level, "warning");
  assert.equal(sManual.autoMode, false);
  assert.match(sManual.detail, /manual/i);
});

test("estabilidad: cortes, espera y estable se distinguen", () => {
  const cut = summarizeRealtimeStability(
    statsWith({ underruns: 2, worker: { avg_realtime_factor: 0.5, auto_config: { enabled: true, block_ms: 250, extra_ms: 750, crossfade_ms: 50, changes: 0, stable: true, hardware_insufficient: false, reason: "" } } }),
    activeInfo,
    true,
  );
  assert.equal(cut.level, "warning");
  assert.match(cut.title, /2 corte/);

  const waiting = summarizeRealtimeStability(statsWith({ frames: 0, worker: undefined }), activeInfo, true);
  assert.equal(waiting.level, "waiting");

  const idle = summarizeRealtimeStability(null, null, true);
  assert.equal(idle.level, "idle");

  const stable = summarizeRealtimeStability(
    statsWith({ worker: { avg_realtime_factor: 0.5, auto_config: { enabled: true, block_ms: 250, extra_ms: 750, crossfade_ms: 50, changes: 0, stable: true, hardware_insufficient: false, reason: "CUDA" } } }),
    activeInfo,
    true,
  );
  assert.equal(stable.level, "stable");
  assert.match(stable.title, /Audio estable/);
});

test("etiqueta de F0 disponible: AstraF0 y no algoritmos simulados", () => {
  assert.equal(f0AlgorithmLabel("astraf0"), "AstraF0");
  assert.equal(f0AlgorithmLabel("auto"), "Automático (AstraF0)");
});
