// E2E de las nuevas herramientas de audio (Separación de pistas y Reducción de ruido)
// sobre la app real (release o portable) con CDP y almacén/seguridad temporales.
// Precondición: app abierta con --remote-debugging-port=9222 y bootstrap temporal
// ({"storage_root": "..."} sin BOM); si la seguridad temporal está vacía, el script
// inicializa y activa un administrador efímero aleatorio (nunca lo imprime ni lo guarda).
import { chromium } from "playwright-core";
import crypto from "node:crypto";
import fs from "node:fs";

const CDP_URL = process.env.PAR2RVC_CDP_URL || "http://127.0.0.1:9222";
const OUT_JSON = process.env.PAR2RVC_AUDIO_E2E_JSON || "test-output/audio-tools-e2e-results.json";
const INPUT = process.env.PAR2RVC_AUDIO_E2E_INPUT || "C:\\Users\\Usuario\\AppData\\Local\\Temp\\opencode\\par2-smoke\\tts\\muestra0.wav";
const EXPECT_STORE = process.env.PAR2RVC_EXPECT_STORE || "";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const results = [];
const consoleErrors = [];
function log(m) { console.log(`[audio-e2e ${new Date().toISOString().slice(11, 19)}] ${m}`); }
function assert(c, m) { if (!c) throw new Error(m); }

async function main() {
  assert(fs.existsSync(INPUT), `No existe el audio de prueba: ${INPUT}`);
  const browser = await chromium.connectOverCDP(CDP_URL);
  let page = null;
  for (const ctx of browser.contexts()) for (const p of ctx.pages()) if (!p.url().startsWith("devtools://")) { page = p; break; }
  assert(page, "No se encontro la pagina de la app en CDP");
  page.setDefaultTimeout(30000);
  page.on("console", (m) => { if (m.type() === "error") consoleErrors.push(m.text().slice(0, 300)); });
  page.on("pageerror", (e) => consoleErrors.push("pageerror: " + String(e).slice(0, 300)));
  const invoke = (cmd, payload = {}) => page.evaluate(async ({ cmd, payload }) => {
    // eslint-disable-next-line no-undef
    return await window.__TAURI_INTERNALS__.invoke(cmd, payload);
  }, { cmd, payload });

  const settings = await invoke("get_settings");
  if (EXPECT_STORE) {
    assert(settings.storageRoot.toLowerCase().includes(EXPECT_STORE.toLowerCase()), `Aislamiento incorrecto: storageRoot=${settings.storageRoot}`);
  }
  log(`storageRoot=${settings.storageRoot}`);

  let status = await invoke("get_activation_status");
  if (!status.usable) {
    if (!status.adminInitialized) {
      const user = `e2e_audio_${crypto.randomBytes(4).toString("hex")}`;
      const password = `E2e!${crypto.randomBytes(8).toString("hex")}Aa`;
      const setup = await invoke("admin_setup", { username: user, password });
      status = await invoke("admin_activate", { token: setup.token, days: 5 });
    }
    assert(status.usable, "La app temporal no pudo activarse: " + JSON.stringify(status));
    await page.reload().catch(() => undefined);
    await sleep(1800);
  }
  await page.locator(".nav-item").first().waitFor({ timeout: 20000 });

  const nav = async (label, title) => {
    await page.locator(".nav-item", { hasText: label }).first().click();
    await page.locator(".page-title", { hasText: title }).first().waitFor({ timeout: 15000 });
    await sleep(500);
  };
  const field = (re) => page.locator(".field", { has: page.locator(".field-label", { hasText: re }) }).first();

  // --- Información de motores y modelos ---
  const info = await invoke("get_audio_tools_info");
  assert(info.separation?.available === true, "Separacion no disponible: " + (info.separation?.reason || ""));
  assert(info.denoise?.available === true, "Reduccion de ruido no disponible: " + (info.denoise?.reason || ""));
  assert(info.separation.models.length === 2, "Se esperaban 2 modelos Demucs");
  assert(info.separation.models.some((m) => m.id === "htdemucs" && m.available), "Falta htdemucs");
  assert(info.separation.models.some((m) => m.id === "htdemucs_6s" && m.available), "Falta htdemucs_6s");
  const sixModes = info.separation.models.find((m) => m.id === "htdemucs_6s").modes.map((m) => m.id);
  const fourModes = info.separation.models.find((m) => m.id === "htdemucs").modes.map((m) => m.id);
  assert(sixModes.includes("six_stems") && sixModes.includes("four_stems") && sixModes.includes("two_stems"), "Modos 6s incompletos: " + sixModes);
  assert(!fourModes.includes("six_stems") && fourModes.includes("two_stems") && fourModes.includes("four_stems"), "Modos htdemucs incorrectos: " + fourModes);
  results.push({ step: "info motores y modelos", ok: true, detail: { sep: `${info.separation.engine} ${info.separation.version}`, den: `${info.denoise.engine}`, models: info.separation.models.map((m) => m.id) } });
  log("info motores OK");

  // --- UI Separación de pistas ---
  await nav("Separación de pistas", "Separación de pistas");
  await page.waitForFunction(() => {
    const sel = document.querySelector(".page select");
    return !!sel && sel.options.length >= 2;
  }, null, { timeout: 30000 });
  const modelSelect = field(/Modelo de separación/).locator("select").first();
  assert((await modelSelect.locator("option").count()) === 2, "La UI no lista los 2 modelos Demucs");
  const modeSelect = field(/Tipo de separación/).locator("select").first();
  const fourOptions = await modeSelect.locator("option").evaluateAll((opts) => opts.map((o) => o.value));
  assert(fourOptions.includes("two_stems") && fourOptions.includes("four_stems") && !fourOptions.includes("six_stems"), "La UI ofrece modos incorrectos para htdemucs: " + fourOptions);
  await modelSelect.selectOption("htdemucs_6s");
  await sleep(300);
  const sixOptions = await modeSelect.locator("option").evaluateAll((opts) => opts.map((o) => o.value));
  assert(sixOptions.includes("six_stems"), "La UI no ofrece 6 pistas para htdemucs_6s: " + sixOptions);
  await modelSelect.selectOption("htdemucs");
  await sleep(300);
  await field(/Archivo de audio/).locator("input").first().fill(INPUT);
  await modeSelect.selectOption("two_stems");
  await field(/Calidad/).locator("select").first().selectOption("fast");
  await field(/Formato de salida/).locator("select").first().selectOption("wav");
  await sleep(300);
  const sepStart = Date.now();
  await page.getByRole("button", { name: /Separar pistas/ }).click();
  await page.locator(".card-title", { hasText: "Pistas separadas" }).waitFor({ timeout: 240000 });
  const sepElapsed = Math.round((Date.now() - sepStart) / 1000);
  const sepText = await page.locator(".content").innerText();
  assert(/Voz/.test(sepText) && /Instrumental/.test(sepText), "Resultados de separacion no muestran Voz e Instrumental");
  const sepRecordings = (await invoke("list_recordings")).filter((r) => r.source === "separation");
  assert(sepRecordings.length >= 2, "No se registraron 2 pistas de separacion en Grabaciones: " + sepRecordings.length);
  for (const rec of sepRecordings.slice(0, 2)) {
    assert(fs.existsSync(rec.filePath), "No existe la pista separada: " + rec.filePath);
    assert(fs.statSync(rec.filePath).size > 1000, "Pista separada vacia: " + rec.filePath);
    assert(rec.aiGenerated === true, "La pista separada no esta marcada como IA");
  }
  results.push({ step: "UI separacion de pistas (2 pistas, CPU)", ok: true, elapsedSeconds: sepElapsed, recordings: sepRecordings.slice(0, 2).map((r) => ({ title: r.title, source: r.source, size: r.sizeBytes, duration: r.duration, path: r.filePath })) });
  log(`Separacion UI OK en ${sepElapsed}s (${sepRecordings.length} pistas registradas)`);

  // --- UI Reducción de ruido ---
  await nav("Reducción de ruido", "Reducción de ruido");
  await page.waitForFunction(() => document.querySelectorAll(".page select").length >= 2, null, { timeout: 30000 });
  await field(/Archivo de audio/).locator("input").first().fill(INPUT);
  await field(/Formato de salida/).locator("select").first().selectOption("wav");
  const noiseStart = Date.now();
  await page.getByRole("button", { name: /Reducir ruido/ }).click();
  await page.locator(".card-title", { hasText: "Audio procesado" }).waitFor({ timeout: 120000 });
  const noiseElapsed = Math.round((Date.now() - noiseStart) / 1000);
  const noiseText = await page.locator(".content").innerText();
  assert(/ORIGINAL/.test(noiseText) && /PROCESADO/.test(noiseText), "La UI no muestra comparacion original/procesado");
  const denRecordings = (await invoke("list_recordings")).filter((r) => r.source === "denoise");
  assert(denRecordings.length >= 1, "No se registro el audio sin ruido en Grabaciones");
  const denRec = denRecordings[0];
  assert(fs.existsSync(denRec.filePath) && fs.statSync(denRec.filePath).size > 1000, "Audio procesado inexistente o vacio: " + denRec.filePath);
  const infoIn = await invoke("get_audio_info", { path: INPUT });
  const infoOut = await invoke("get_audio_info", { path: denRec.filePath });
  const durDiff = Math.abs(infoIn.duration - infoOut.duration);
  assert(durDiff < 0.05, `La duracion cambio demasiado: ${infoIn.duration} -> ${infoOut.duration}`);
  assert(infoIn.sampleRate === infoOut.sampleRate && infoIn.channels === infoOut.channels, `Cambiaron frecuencia/canales: ${JSON.stringify({ infoIn, infoOut })}`);
  results.push({ step: "UI reduccion de ruido (mono/estereo según original)", ok: true, elapsedSeconds: noiseElapsed, input: { duration: infoIn.duration, sampleRate: infoIn.sampleRate, channels: infoIn.channels }, output: { duration: infoOut.duration, sampleRate: infoOut.sampleRate, channels: infoOut.channels, size: denRec.sizeBytes }, path: denRec.filePath });
  log(`Reduccion de ruido UI OK en ${noiseElapsed}s (${infoOut.sampleRate} Hz, ${infoOut.channels} canales, ${durDiff.toFixed(3)}s de diferencia)`);

  // --- El motor y el trabajo no dejan procesos bloqueados y se puede repetir ---
  const after = await invoke("get_audio_tools_info");
  assert(after.busy === false, "Las herramientas de audio siguen marcadas como ocupadas tras terminar");
  const report = { ok: true, results, consoleErrors, input: INPUT, storageRoot: settings.storageRoot };
  fs.writeFileSync(OUT_JSON, JSON.stringify(report, null, 2), "utf8");
  log(`OK. Resultados en ${OUT_JSON}`);
  await browser.close().catch(() => undefined);
}

main().catch((e) => {
  console.error("FALLO E2E AUDIO:", e?.stack || e);
  fs.writeFileSync(OUT_JSON, JSON.stringify({ ok: false, results, consoleErrors, fatal: String(e?.message || e) }, null, 2), "utf8");
  process.exit(1);
});
