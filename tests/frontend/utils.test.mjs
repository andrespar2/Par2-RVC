import test from "node:test";
import assert from "node:assert/strict";
import {
  baseName,
  categoryLabel,
  clamp,
  formatBytes,
  formatDuration,
  formatDurationLong,
  formatEta,
  rmsPercent,
  rmsToDb,
  safeJsonParse,
  sourceLabel,
  stageLabel,
  statusLabel,
  statusTone,
  truncate,
} from "../../src/utils.ts";

test("formatDuration formatea minutos y horas", () => {
  assert.equal(formatDuration(0), "0:00");
  assert.equal(formatDuration(59.4), "0:59");
  assert.equal(formatDuration(61), "1:01");
  assert.equal(formatDuration(3661), "1:01:01");
  assert.equal(formatDuration(undefined), "0:00");
});

test("formatDurationLong y formatEta son legibles en espanol", () => {
  assert.equal(formatDurationLong(0), "0 s");
  assert.equal(formatDurationLong(8.4), "8.4 s");
  assert.equal(formatDurationLong(9.6), "9.6 s");
  assert.equal(formatDurationLong(10.2), "10 s");
  assert.equal(formatDurationLong(125), "2 min 5 s");
  assert.equal(formatDurationLong(3720), "1 h 2 min");
  assert.equal(formatEta(null), "Calculando…");
  assert.equal(formatEta(45), "45 s");
  assert.equal(formatEta(125), "2 min 5 s");
});

test("formatBytes usa unidades binarias", () => {
  assert.equal(formatBytes(0), "0 B");
  assert.equal(formatBytes(1024), "1.00 KB");
  assert.equal(formatBytes(1536), "1.50 KB");
  assert.match(formatBytes(10 * 1024 * 1024), /^10\.0 MB$/);
  assert.match(formatBytes(3 * 1024 ** 3), /^3\.00 GB$/);
});

test("rmsToDb y rmsPercent convierten niveles correctamente", () => {
  assert.equal(rmsToDb(0), -60);
  assert.ok(Math.abs(rmsToDb(0.5) - -6.0206) < 0.01);
  assert.ok(Math.abs(rmsToDb(1) - 0) < 0.001);
  assert.equal(rmsPercent(0), 0);
  assert.ok(rmsPercent(1) > 98);
});

test("utilidades de rutas y texto", () => {
  assert.equal(baseName("C:\\audios\\toma 1.wav"), "toma 1.wav");
  assert.equal(baseName("/home/user/voz.mp3"), "voz.mp3");
  assert.equal(baseName(""), "");
  assert.equal(truncate("hola mundo", 6), "hola…");
  assert.equal(truncate("hola", 10), "hola");
  assert.equal(clamp(5, 0, 3), 3);
  assert.equal(clamp(-1, 0, 3), 0);
  assert.deepEqual(safeJsonParse("[1,2]", []), [1, 2]);
  assert.deepEqual(safeJsonParse("no-json", ["x"]), ["x"]);
});

test("etiquetas y tonos de estado", () => {
  assert.equal(statusLabel("running"), "En curso");
  assert.equal(statusLabel("interrupted"), "Interrumpido");
  assert.equal(statusLabel("otro"), "otro");
  assert.equal(statusTone("completed"), "success");
  assert.equal(statusTone("failed"), "danger");
  assert.equal(statusTone("paused"), "warning");
  assert.equal(sourceLabel("microphone"), "Micrófono · tiempo real");
  assert.equal(stageLabel("train"), "Entrenamiento de la red");
  assert.equal(stageLabel("export"), "Exportación");
  assert.equal(categoryLabel("admin"), "Administración");
});
