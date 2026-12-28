// Verificacion del paquete portable extraido: motor descubierto junto al .exe, Piper y RVC reales.
// Uso: node tests/e2e/portable-check.mjs   (con la app portable abierta y CDP en 9222)
import { chromium } from "playwright-core";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..", "..");
const OUT = path.join(ROOT, "test-output");
fs.mkdirSync(OUT, { recursive: true });
const CDP_URL = process.env.PAR2RVC_CDP_URL || "http://127.0.0.1:9222";
const PORTABLE_DIR = process.env.PAR2RVC_PORTABLE_DIR || "C:\\Users\\Usuario\\AppData\\Local\\Temp\\opencode\\par2-portable-test";
const SMOKE = process.env.PAR2RVC_SMOKE_DIR || "C:\\Users\\Usuario\\AppData\\Local\\Temp\\opencode\\par2-smoke";
const MODEL = process.env.PAR2RVC_E2E_MODEL || path.join(ROOT, "engines", "rvc", "assets", "weights", "par2_smoke_v1.pth");
const INDEX = process.env.PAR2RVC_E2E_INDEX || path.join(ROOT, "engines", "rvc", "assets", "indices", "par2_smoke_v1_added_IVF46_Flat_nprobe_1_par2_smoke_v1_v2.index");
const INPUT = process.env.PAR2RVC_PORTABLE_INPUT || path.join(SMOKE, "piper-test.wav");

const results = [];
const log = (m) => console.log(`[portable ${new Date().toISOString().slice(11, 19)}] ${m}`);
const norm = (p) => (p || "").replace(/\//g, "\\").toLowerCase();

async function main() {
  const browser = await chromium.connectOverCDP(CDP_URL);
  const page = browser.contexts().flatMap((c) => c.pages()).find((p) => !p.url().startsWith("devtools://"));
  if (!page) throw new Error("No se encontro la pagina de la app portable");
  page.setDefaultTimeout(30000);
  const invoke = (cmd, payload = {}) => page.evaluate(async ({ cmd, payload }) => await window.__TAURI_INTERNALS__.invoke(cmd, payload), { cmd, payload });
  const step = async (name, fn) => {
    const t = Date.now();
    try {
      log(`▶ ${name}`);
      const detail = await fn();
      results.push({ step: name, ok: true, ms: Date.now() - t, detail: detail ?? null });
      log(`✔ ${name} (${((Date.now() - t) / 1000).toFixed(1)} s)`);
      return detail;
    } catch (e) {
      results.push({ step: name, ok: false, ms: Date.now() - t, error: String(e?.message || e).slice(0, 1500) });
      log(`✖ ${name}: ${String(e?.message || e).slice(0, 300)}`);
      throw e;
    }
  };

  await step("activacion local del paquete portable (carpeta de seguridad temporal)", async () => {
    let st = await invoke("get_activation_status");
    if (!st.usable) {
      if (st.adminInitialized) {
        throw new Error("La carpeta de seguridad temporal ya estaba inicializada y sin activar; usa una carpeta nueva para la prueba portable.");
      }
      const username = "portable_e2e_admin";
      const password = `Portable!${crypto.randomBytes(8).toString("hex")}Aa`;
      const setup = await invoke("admin_setup", { username, password });
      st = await invoke("admin_activate", { token: setup.token, days: 30 });
      await invoke("admin_logout", { token: setup.token });
    }
    if (!st.usable) throw new Error("No se pudo activar la app portable: " + JSON.stringify(st));
    return { state: st.state, usable: st.usable, days: st.durationDays };
  });

  await step("app portable carga la interfaz embebida", async () => {
    await page.locator(".hero-title").waitFor({ timeout: 30000 });
    const title = (await page.locator(".hero-title").innerText()).replace(/\s+/g, " ");
    const url = page.url();
    if (!/estudio de voz/i.test(title) || !url.startsWith("http://tauri.localhost")) throw new Error(`Interfaz inesperada: ${title} @ ${url}`);
    const navText = await page.locator(".sidebar").innerText();
    if (/github|sincronizaci/i.test(navText)) throw new Error("La navegacion portable aun menciona GitHub");
    return { title, url };
  });

  let storageRoot = "";
  await step("el motor se descubre dentro de la carpeta portable", async () => {
    let st = null;
    for (let i = 0; i < 90; i++) {
      st = await invoke("get_system_status");
      const probe = st.engine?.probe ?? {};
      if (probe.ok !== null && probe.ok !== undefined) break;
      await new Promise((r) => setTimeout(r, 1000));
    }
    const probe = st.engine.probe;
    if (!st.engineReady) throw new Error("engineReady=false: " + JSON.stringify({ ok: probe.ok, missing: probe.missing_assets, error: probe.error }));
    const dir = norm(PORTABLE_DIR);
    for (const field of ["engine_dir", "python_executable"]) {
      if (!norm(probe[field]).startsWith(dir)) throw new Error(`${field} no apunta a la carpeta portable: ${probe[field]}`);
    }
    if (norm(st.engine.engineDir) !== norm(path.join(PORTABLE_DIR, "engines"))) throw new Error("engineDir inesperado: " + st.engine.engineDir);
    storageRoot = st.storageRoot;
    return { engineDir: st.engine.engineDir, storageRoot, python: probe.python, pythonExecutable: probe.python_executable, torch: probe.torch, device: probe.inference_device, cuda: probe.cuda_available, directml: probe.directml_available, missing: probe.missing_assets };
  });

  await step("TTS Piper local funciona desde el runtime portable", async () => {
    const item = await invoke("tts_generate", { input: { text: "Prueba portable: la voz se genera sin conexion.", language: "es", engine: "piper", voice: "es_ES-davefx-medium", rate: 1.0, pitch: 0, rvcPitch: 0, rvcIndexRate: 0, rvcProtect: 0.33, format: "wav" } });
    if (item.status !== "completed" || !item.outputPath || !fs.existsSync(item.outputPath)) throw new Error("TTS Piper fallo: " + (item.error || item.status));
    if (!norm(item.outputPath).startsWith(norm(storageRoot))) throw new Error("La salida TTS no esta en el almacenamiento del usuario: " + item.outputPath);
    return { id: item.id, engine: item.engine, voice: item.voice, duration: item.duration, output: item.outputPath, bytes: fs.statSync(item.outputPath).size };
  });

  await step("RVC portable: importar modelo real y convertirlo (inspect_model + inferencia)", async () => {
    const character = await invoke("import_model", { input: { characterName: "Demo Portable", description: "Modelo RVC real para verificar el paquete portable.", modelPath: MODEL, indexPath: fs.existsSync(INDEX) ? INDEX : null, name: "Demo portable v2", notes: "Prueba portable" } });
    if (!character.activeModelId) throw new Error("No se activo el modelo importado");
    log(`  modelo importado y validado (${character.activeModelId})`);
    if (!fs.existsSync(INPUT)) throw new Error("No existe el audio de entrada: " + INPUT);
    const batch = await invoke("convert_files", { input: { files: [INPUT], modelId: character.activeModelId, params: { pitch: 0, indexRate: 0.5, protect: 0.33, rmsMixRate: 1.0 }, format: "wav", outputDir: null, suffix: "portable" } });
    if (batch.completed !== 1 || !batch.results?.[0]?.outputPath || !fs.existsSync(batch.results[0].outputPath)) throw new Error("Conversion portable fallida: " + JSON.stringify(batch.results?.[0]?.error));
    if (!norm(batch.results[0].outputPath).startsWith(norm(storageRoot))) throw new Error("La salida RVC no esta en el almacenamiento del usuario: " + batch.results[0].outputPath);
    const r = batch.results[0];
    return { output: r.outputPath, duration: r.duration, elapsedMs: r.elapsedMs, bytes: fs.statSync(r.outputPath).size, characterId: character.id, modelId: character.activeModelId };
  });

  await browser.close().catch(() => undefined);
  finish(0);
}

function finish(code) {
  const ok = results.filter((r) => r.ok).length;
  const failed = results.filter((r) => !r.ok).length;
  const summary = { finishedAt: new Date().toISOString(), ok, failed, results };
  fs.writeFileSync(path.join(OUT, "portable-results.json"), JSON.stringify(summary, null, 2), "utf8");
  console.log(`[portable] RESULTADO: ${ok} correctos, ${failed} fallidos`);
  process.exit(code || (failed > 0 ? 1 : 0));
}

main().catch((e) => {
  console.error("[portable] Error fatal:", String(e?.message || e));
  results.push({ step: "fatal", ok: false, error: String(e?.stack || e).slice(0, 1500) });
  finish(1);
});
