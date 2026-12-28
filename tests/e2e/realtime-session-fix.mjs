// Prueba E2E focalizada de sesiones reales de tiempo real en la app (CPAL + worker TCP).
// Precondición: app abierta con CDP 9222, almacén y seguridad temporales ya activados.
// Comprueba:
//  - sesión en modo automático con captura real, grabación WAV y sin duplicados;
//  - configuración y métricas del worker expuestas en realtime_status;
//  - parada limpia y grabación registrada;
//  - sesión en modo manual respetando bloque/contexto/pitch manuales y sin cambios automáticos.
import { chromium } from "playwright-core";
import fs from "node:fs";
import path from "node:path";

const CDP_URL = process.env.PAR2RVC_CDP_URL || "http://127.0.0.1:9222";
const OUT_JSON = process.env.PAR2RVC_RT_E2E_JSON || "test-output/realtime-session-fix-results.json";
const ROOT = process.cwd();
const MODEL = process.env.PAR2RVC_E2E_MODEL || path.join(ROOT, "engines", "rvc", "assets", "weights", "par2_smoke_v1.pth");
const INDEX = process.env.PAR2RVC_E2E_INDEX || path.join(ROOT, "engines", "rvc", "assets", "indices", "par2_smoke_v1_added_IVF46_Flat_nprobe_1_par2_smoke_v1_v2.index");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
fs.mkdirSync("test-output", { recursive: true });
const results = [];
function log(m) { console.log(`[rt-e2e ${new Date().toISOString().slice(11, 19)}] ${m}`); }
function assert(c, m) { if (!c) throw new Error(m); }

async function main() {
  const browser = await chromium.connectOverCDP(CDP_URL);
  let page = null;
  for (const ctx of browser.contexts()) for (const p of ctx.pages()) if (!p.url().startsWith("devtools://")) { page = p; break; }
  assert(page, "No se encontro la app en CDP");
  const invoke = (cmd, payload = {}) => page.evaluate(async ({ cmd, payload }) => {
    // eslint-disable-next-line no-undef
    return await window.__TAURI_INTERNALS__.invoke(cmd, payload);
  }, { cmd, payload });

  const activeStatus = await invoke("get_activation_status");
  assert(activeStatus.usable, "La app temporal debe estar activada antes de esta prueba");

  const devices = await invoke("list_audio_devices");
  const inputs = devices.filter((d) => d.isInput);
  const outputs = devices.filter((d) => !d.isInput);
  const input = inputs.find((d) => d.isDefault) || inputs[0];
  const output = outputs.find((d) => d.isDefault) || outputs[0];
  assert(input, "No hay dispositivo de entrada de audio");
  assert(output, "No hay dispositivo de salida de audio");
  log(`Entrada: ${input.name} | Salida: ${output.name}`);

  // Modelo demo real importado en el almacén temporal.
  let model = (await invoke("list_characters")).flatMap((c) => c.models).find((m) => m.name === "Demo v2 40 kHz");
  if (!model) {
    await invoke("import_model", { input: { characterName: "Voz RT E2E", description: "Modelo RVC para prueba E2E temporal.", modelPath: MODEL, indexPath: fs.existsSync(INDEX) ? INDEX : null, name: "Demo v2 40 kHz", notes: "Prueba E2E aislada." } });
    model = (await invoke("list_characters")).flatMap((c) => c.models).find((m) => m.name === "Demo v2 40 kHz");
  }
  assert(model, "No se pudo preparar el modelo RVC de prueba");
  const settings = await invoke("get_settings");
  if (settings.engineMode !== "cpu") await invoke("save_settings", { settings: { ...settings, engineMode: "cpu" } });

  // --- Sesión 1: modo automático + VAD + pitch automático + grabación ---
  const started1 = Date.now();
  const paramsAuto = {
    inputDevice: input.id,
    outputDevice: output.id,
    modelId: model.id,
    pitch: 0,
    indexRate: model.indexPath ? 0.5 : 0,
    protect: 0.33,
    rmsMixRate: 1,
    volume: 0.6,
    blockMs: 600,
    crossfadeMs: 50,
    extraMs: 700,
    monitor: true,
    record: true,
    autoConfig: true,
    vadEnabled: true,
    pitchAuto: true,
    f0Method: "auto",
  };
  const infoAuto = await invoke("realtime_start", { params: paramsAuto });
  log(`Sesion auto iniciada en ${((Date.now() - started1) / 1000).toFixed(1)} s: ${infoAuto.engineDevice} · bloque ${infoAuto.blockMsEffective} ms`);
  assert(infoAuto.blockMsEffective === 1200, "La configuracion automatica inicial en CPU debe ser 1200 ms: " + infoAuto.blockMsEffective);
  assert(infoAuto.extraMs === 500, "El contexto automatico inicial en CPU debe ser 500 ms: " + infoAuto.extraMs);
  assert(infoAuto.f0Method === "astraf0" && Array.isArray(infoAuto.f0MethodsAvailable) && infoAuto.f0MethodsAvailable.join(",") === "astraf0", "F0 esperado AstraF0");
  assert(infoAuto.autoConfig?.enabled === true, "autoConfig no consta activo en info");
  assert(infoAuto.pitchAuto === true && infoAuto.vadEnabled === true, "pitchAuto/vadEnabled no constan en info");

  // Esperar bloques reales de captura/worker (CPU lenta: ~3.5 s por bloque de 1200 ms).
  let mid = null;
  for (let i = 0; i < 24; i++) {
    await sleep(1500);
    const st = await invoke("realtime_status");
    if (st.active) mid = st;
    const frames = st.stats?.frames ?? 0;
    const blocksSent = st.stats?.blocksSent ?? 0;
    const workerBlocks = st.stats?.worker?.blocks ?? 0;
    if (frames >= 3 && blocksSent >= 3 && workerBlocks >= 3) break;
  }
  assert(mid?.active, "La sesion automatica no permanecio activa");
  const stMid = mid.stats;
  log(`Auto stats: frames=${stMid.frames} sent=${stMid.blocksSent} workerBlocks=${stMid.worker?.blocks} dropped=${stMid.dropped} dup=${stMid.duplicates ?? 0} lat=${Math.round(stMid.latencyMs)} ms infer=${Math.round(stMid.inferMs)} ms rtf=${stMid.worker?.avg_realtime_factor}`);
  assert(stMid.duplicates === 0, "Se detectaron duplicados en la sesion automatica: " + stMid.duplicates);
  assert(stMid.frames >= 2, "No se entregaron bloques convertidos en la sesion automatica");
  assert(stMid.overruns >= 0 && stMid.dropped >= 0, "Contadores negativos");
  assert(stMid.worker, "No hay estadisticas agregadas del worker");
  assert(stMid.worker.auto_config?.enabled === true && stMid.worker.auto_config.device_kind === "cpu", "auto_config del worker incoherente");
  assert(stMid.worker.f0_method === "astraf0", "El worker no informa AstraF0");
  assert(stMid.worker.pitch?.enabled === true, "El pitch automatico no consta activo en el worker");
  assert(typeof stMid.worker.avg_infer_ms === "number" && stMid.worker.avg_infer_ms > 0, "Sin medicion de inferencia");
  assert(stMid.worker.breakdown_avg_ms && Object.keys(stMid.worker.breakdown_avg_ms).length >= 6, "Sin desglose de tiempos del worker");
  assert(stMid.latencyMs > 0 && Number.isFinite(stMid.latencyMs), "Latencia medida invalida: " + stMid.latencyMs);
  assert(stMid.latencyPeakMs >= stMid.latencyMs * 0.5, "Pico de latencia incoherente");
  assert(stMid.config && stMid.config.auto_config && stMid.config.block_ms >= 1200, "Config viva del worker ausente");
  const droppedInput = stMid.droppedInput ?? 0;
  const autoChanges = stMid.worker.auto_config.changes ?? 0;
  const workerStatsAuto = stMid.worker;

  const summaryAuto = await invoke("realtime_stop");
  log(`Sesion auto detenida: duracion=${summaryAuto.stats.elapsedSeconds?.toFixed(1)} s frames=${summaryAuto.stats.frames} dropped=${summaryAuto.stats.dropped}`);
  assert(summaryAuto.active === false, "La sesion no quedo inactiva");
  assert(summaryAuto.stats.elapsedSeconds > 4, "Duracion de sesion demasiado corta");
  assert(summaryAuto.stats.duplicates === 0, "Duplicados al cerrar");
  const rec = summaryAuto.recorded;
  assert(rec && rec.filePath && fs.existsSync(rec.filePath), "No se guardo la grabacion de la sesion");
  const recSize = fs.statSync(rec.filePath).size;
  assert(recSize > 1000 && rec.duration > 0, `Grabacion invalida: ${recSize} bytes, ${rec.duration} s`);
  const wav = fs.readFileSync(rec.filePath);
  let nonFinite = 0;
  // Muestras PCM16: comprobar que el archivo no es solo cabecera y tiene datos.
  assert(wav.subarray(0, 4).toString("ascii") === "RIFF" && wav.subarray(8, 12).toString("ascii") === "WAVE", "WAV de grabacion invalido");
  if (recSize > 44) nonFinite = wav.subarray(44).length;
  assert(nonFinite > 0, "Grabacion sin datos PCM");

  // --- Sesión 2: modo manual (respeta bloque/contexto/pitch manuales) ---
  const paramsManual = {
    ...paramsAuto,
    blockMs: 600,
    crossfadeMs: 60,
    extraMs: 700,
    pitch: 3,
    pitchAuto: false,
    autoConfig: false,
    vadEnabled: true,
    record: false,
    monitor: true,
  };
  const started2 = Date.now();
  const infoManual = await invoke("realtime_start", { params: paramsManual });
  log(`Sesion manual iniciada en ${((Date.now() - started2) / 1000).toFixed(1)} s: bloque ${infoManual.blockMsEffective} ms`);
  assert(infoManual.blockMsEffective === 600, "El modo manual no respeto el bloque de 600 ms: " + infoManual.blockMsEffective);
  assert(infoManual.extraMs === 700, "El modo manual no respeto el contexto de 700 ms: " + infoManual.extraMs);
  assert(infoManual.autoConfig?.enabled === false, "autoConfig no consta desactivado en manual");
  assert(infoManual.pitch?.enabled === false && infoManual.pitch?.manual_pitch === 3, "El pitch manual no se respeto: " + JSON.stringify(infoManual.pitch));
  assert(infoManual.pitch?.applied_semitones === 3, "Pitch aplicado distinto del manual");
  let manualMid = null;
  for (let i = 0; i < 16; i++) {
    await sleep(1200);
    const st = await invoke("realtime_status");
    if (st.active) manualMid = st;
    if ((st.stats?.frames ?? 0) >= 2) break;
  }
  assert(manualMid?.active, "La sesion manual no permanecio activa");
  const sm = manualMid.stats;
  log(`Manual stats: frames=${sm.frames} sent=${sm.blocksSent} workerBlocks=${sm.worker?.blocks} dropped=${sm.dropped} dup=${sm.duplicates ?? 0} lat=${Math.round(sm.latencyMs)} ms block=${sm.config?.block_ms ?? "?"} changes=${sm.worker?.auto_config?.changes ?? 0}`);
  assert(sm.worker?.auto_config?.changed === undefined || (sm.worker.auto_config.changes ?? 0) === 0, "El modo manual cambio parametros automaticamente");
  assert(sm.worker?.auto_config?.enabled === false, "auto_config activo en modo manual");
  assert(sm.config && sm.config.block_ms === 600 && sm.config.extra_ms === 700 && sm.config.crossfade_ms === 60, "Config viva manual incorrecta: " + JSON.stringify(sm.config));
  assert((sm.duplicates ?? 0) === 0, "Duplicados en modo manual");
  assert(sm.frames >= 1, "Sin bloques en modo manual");
  const summaryManual = await invoke("realtime_stop");
  assert(summaryManual.active === false, "La sesion manual no quedo inactiva");
  assert(summaryManual.stats.duplicates === 0, "Duplicados al cerrar manual");
  const endedStatus = await invoke("realtime_status");
  assert(endedStatus.active === false, "Realtime sigue activo tras detener");

  const report = {
    ok: true,
    devices: { input: input.name, output: output.name },
    auto: {
      info: { engineDevice: infoAuto.engineDevice, blockMsEffective: infoAuto.blockMsEffective, extraMs: infoAuto.extraMs, f0Method: infoAuto.f0Method, f0MethodsAvailable: infoAuto.f0MethodsAvailable },
      midStats: {
        frames: stMid.frames, blocksSent: stMid.blocksSent, dropped: stMid.dropped, droppedInput: stMid.droppedInput, droppedPlayback: stMid.droppedPlayback,
        duplicates: stMid.duplicates, underruns: stMid.underruns, overruns: stMid.overruns, latencyMs: stMid.latencyMs, latencyPeakMs: stMid.latencyPeakMs,
        inferMs: stMid.inferMs, elapsedSeconds: stMid.elapsedSeconds, config: stMid.config,
        worker: {
          blocks: workerStatsAuto.blocks, frames: workerStatsAuto.frames, silence_skipped: workerStatsAuto.silence_skipped,
          avg_infer_ms: workerStatsAuto.avg_infer_ms, p50_infer_ms: workerStatsAuto.p50_infer_ms, p95_infer_ms: workerStatsAuto.p95_infer_ms,
          avg_process_ms: workerStatsAuto.avg_process_ms, avg_realtime_factor: workerStatsAuto.avg_realtime_factor,
          breakdown_avg_ms: workerStatsAuto.breakdown_avg_ms, auto_config: workerStatsAuto.auto_config,
          pitch: workerStatsAuto.pitch, f0_method: workerStatsAuto.f0_method, seq_duplicates_ignored: workerStatsAuto.seq_duplicates_ignored,
        },
      },
      autoChanges,
      droppedInput,
      recorded: { path: rec.filePath, size: recSize, duration: rec.duration },
      summaryStats: { elapsedSeconds: summaryAuto.stats.elapsedSeconds, frames: summaryAuto.stats.frames, dropped: summaryAuto.stats.dropped, duplicates: summaryAuto.stats.duplicates, underruns: summaryAuto.stats.underruns },
    },
    manual: {
      info: { blockMsEffective: infoManual.blockMsEffective, extraMs: infoManual.extraMs, pitch: infoManual.pitch, autoConfig: infoManual.autoConfig },
      config: sm.config,
      stats: { frames: sm.frames, dropped: sm.dropped, duplicates: sm.duplicates, latencyMs: sm.latencyMs, workerAuto: sm.worker?.auto_config },
    },
  };
  fs.writeFileSync(OUT_JSON, JSON.stringify(report, null, 2), "utf8");
  log(`OK. Resultados en ${OUT_JSON}`);
  await browser.close().catch(() => undefined);
}

main().catch((e) => {
  fs.writeFileSync(OUT_JSON, JSON.stringify({ ok: false, results, fatal: String(e?.stack || e) }, null, 2), "utf8");
  console.error("FALLO E2E TIEMPO REAL:", e?.stack || e);
  process.exit(1);
});
