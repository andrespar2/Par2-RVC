// Prueba E2E focalizada de la reparación TTS y de la interfaz de tiempo real.
// Se ejecuta sobre la app real abierta con CDP y un almacén/seguridad temporales
// (PAR2RVC_SECURITY_DIR + bootstrap.json sin BOM). Credenciales aleatorias efímeras.
// Sintetiza voces reales (SAPI y Piper) sin RVC para validar motor/voz/catálogo/errores.
import { chromium } from "playwright-core";
import crypto from "node:crypto";
import fs from "node:fs";

const CDP_URL = process.env.PAR2RVC_CDP_URL || "http://127.0.0.1:9222";
const OUT_JSON = process.env.PAR2RVC_TTS_E2E_JSON || "test-output/tts-realtime-fix-results.json";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
fs.mkdirSync("test-output", { recursive: true });

const results = [];
const consoleErrors = [];
function log(msg) { console.log(`[tts-e2e ${new Date().toISOString().slice(11, 19)}] ${msg}`); }
async function step(name, fn) {
  const started = Date.now();
  try {
    log(`-> ${name}`);
    const detail = await fn();
    results.push({ step: name, ok: true, ms: Date.now() - started, detail: detail ?? null });
    log(`ok ${name} (${((Date.now() - started) / 1000).toFixed(1)} s)`);
    return detail;
  } catch (e) {
    const message = String(e?.message || e).slice(0, 1500);
    results.push({ step: name, ok: false, ms: Date.now() - started, error: message });
    log(`FALLO ${name}: ${message.split("\n")[0]}`);
    throw e;
  }
}
function assert(cond, msg) { if (!cond) throw new Error(msg); }
function verifyWav(path) {
  assert(fs.existsSync(path), `No existe el archivo generado: ${path}`);
  const st = fs.statSync(path);
  assert(st.size > 1000, `Archivo demasiado pequeno: ${st.size} bytes`);
  const buf = fs.readFileSync(path);
  const riff = buf.subarray(0, 4).toString("ascii");
  const wave = buf.subarray(8, 12).toString("ascii");
  assert(riff === "RIFF" && wave === "WAVE", "Cabecera WAV invalida");
  return { size: st.size, path };
}

async function main() {
  const browser = await chromium.connectOverCDP(CDP_URL);
  let page = null;
  for (const ctx of browser.contexts()) {
    for (const p of ctx.pages()) {
      if (!p.url().startsWith("devtools://")) { page = p; break; }
    }
    if (page) break;
  }
  assert(page, "No se encontro la pagina de la app en CDP");
  page.setDefaultTimeout(30000);
  page.on("console", (m) => { if (m.type() === "error") consoleErrors.push(m.text().slice(0, 300)); });
  page.on("pageerror", (e) => consoleErrors.push("pageerror: " + String(e).slice(0, 300)));
  const invoke = (cmd, payload = {}) => page.evaluate(async ({ cmd, payload }) => {
    // eslint-disable-next-line no-undef
    return await window.__TAURI_INTERNALS__.invoke(cmd, payload);
  }, { cmd, payload });
  const nav = async (label, title) => {
    await page.locator(".nav-item", { hasText: label }).first().click();
    if (title) await page.locator(".page-title", { hasText: title }).first().waitFor({ timeout: 10000 });
    await sleep(500);
  };
  const field = (re) => page.locator(".field", { has: page.locator(".field-label", { hasText: re }) }).first();
  const fieldSelect = (re) => field(re).locator("select").first();

  // 1. Activación local con credenciales aleatorias efímeras (seguridad temporal).
  const user = "e2e_tts_admin";
  const password = `E2e!${crypto.randomBytes(8).toString("hex")}Aa`;
  await step("activacion local temporal", async () => {
    await page.locator(".gate-screen").waitFor({ timeout: 30000 });
    const setup = await invoke("admin_setup", { username: user, password });
    assert(setup.token, "admin_setup no devolvio token");
    const act = await invoke("admin_activate", { token: setup.token, days: 5 });
    assert(act.usable, "La activacion temporal no quedo usable");
    await page.reload().catch(() => undefined);
    await sleep(1500);
    return { usable: act.usable, days: act.durationDays ?? 5 };
  });

  // 2. Catálogo real de motores y estados.
  let catalog;
  await step("catalogo TTS real con estados y motivos", async () => {
    catalog = await invoke("get_tts_voices", { refresh: true });
    assert(Array.isArray(catalog.voices) && catalog.voices.length >= 2, "No se detectaron voces reales");
    const sapi = catalog.engines.find((e) => e.id === "sapi");
    const piper = catalog.engines.find((e) => e.id === "piper");
    assert(sapi && piper, "Faltan motores SAPI/Piper en el catalogo");
    assert(sapi.available && typeof sapi.statusLabel === "string" && sapi.statusLabel.length > 0, "SAPI no disponible o sin estado");
    assert(piper.available && typeof piper.statusLabel === "string" && piper.statusLabel.length > 0, "Piper no disponible o sin estado");
    const sapiVoices = catalog.voices.filter((v) => v.engine === "sapi");
    const piperVoices = catalog.voices.filter((v) => v.engine === "piper");
    assert(sapiVoices.length >= 1 && piperVoices.length >= 1, "Faltan voces por motor");
    return { sapi: { status: sapi.status, label: sapi.statusLabel, voices: sapiVoices.length }, piper: { status: piper.status, label: piper.statusLabel, voices: piperVoices.length } };
  });

  // 3. Síntesis real: SAPI texto corto y largo.
  const sapiVoice = catalog.voices.find((v) => v.engine === "sapi" && v.language === "es")?.id || catalog.voices.find((v) => v.engine === "sapi").id;
  const sapiShort = await step("SAPI: texto corto real", async () => {
    const item = await invoke("tts_generate", { input: { text: "Prueba corta de voz SAPI en Par2 RVC.", language: "es", engine: "sapi", voice: sapiVoice, rate: 1, pitch: 0, format: "wav" } });
    assert(item.status === "completed", `SAPI corto fallo: ${item.status} ${item.error || ""}`);
    assert(item.duration > 0.2, "Duracion SAPI corta invalida: " + item.duration);
    assert(item.engine === "sapi" && item.voice === sapiVoice, "Motor/voz ejecutados no coinciden con lo seleccionado");
    verifyWav(item.outputPath);
    const raw = await invoke("list_tts_items");
    assert(raw.some((x) => x.id === item.id), "El elemento no aparece en el historial");
    return { id: item.id, engine: item.engine, voice: item.voice, duration: item.duration, outputPath: item.outputPath };
  });

  const longText = "Esta es una prueba de sintesis de voz con un texto largo para comprobar que el motor SAPI genera un archivo de audio completo, con duracion coherente y sin errores ni cortes artificiales. " + "La conversion debe conservar la configuracion seleccionada por el usuario y registrar el resultado en el historial local. ".repeat(3);
  const sapiLong = await step("SAPI: texto largo real", async () => {
    const item = await invoke("tts_generate", { input: { text: longText, language: "es", engine: "sapi", voice: sapiVoice, rate: 1, pitch: 0, format: "wav" } });
    assert(item.status === "completed", `SAPI largo fallo: ${item.status} ${item.error || ""}`);
    assert(item.duration > sapiShort.duration, "El texto largo no dura mas que el corto");
    verifyWav(item.outputPath);
    return { id: item.id, duration: item.duration, size: fs.statSync(item.outputPath).size };
  });

  // 4. Piper real: texto corto, cambio de voz y formato MP3 (ffmpeg).
  const piperEs = catalog.voices.find((v) => v.engine === "piper" && v.language === "es");
  const piperEn = catalog.voices.find((v) => v.engine === "piper" && v.language === "en");
  assert(piperEs && piperEn, "Faltan voces Piper es/en");
  const piperItem = await step("Piper: texto corto real y voz es", async () => {
    const item = await invoke("tts_generate", { input: { text: "Hola, prueba real de Piper en espanol.", language: "es", engine: "piper", voice: piperEs.id, rate: 1, pitch: 0, format: "wav" } });
    assert(item.status === "completed", `Piper fallo: ${item.status} ${item.error || ""}`);
    assert(item.engine === "piper" && item.voice === piperEs.id, "Motor/voz Piper no coinciden");
    assert(item.duration > 0.3, "Duracion Piper invalida");
    verifyWav(item.outputPath);
    return { id: item.id, voice: item.voice, duration: item.duration };
  });
  await step("Piper: cambio de voz (en) y salida MP3 real", async () => {
    const item = await invoke("tts_generate", { input: { text: "Hello, this is a real Piper voice change test in English.", language: "en", engine: "piper", voice: piperEn.id, rate: 1.1, pitch: 0, format: "mp3" } });
    assert(item.status === "completed", `Piper MP3 fallo: ${item.status} ${item.error || ""}`);
    assert(item.engine === "piper" && item.voice === piperEn.id, "La voz Piper seleccionada no se ejecuto");
    assert(item.outputPath.toLowerCase().endsWith(".mp3") && fs.statSync(item.outputPath).size > 1000, "MP3 invalido");
    return { id: item.id, voice: item.voice, format: "mp3", duration: item.duration };
  });

  // 5. Errores claros: motor/ voz inexistente no cambian silenciosamente de motor.
  await step("errores claros: motor invalido y voz inexistente", async () => {
    let e1 = "";
    try { await invoke("tts_generate", { input: { text: "x", language: "es", engine: "motor_inexistente", voice: "v", rate: 1, pitch: 0, format: "wav" } }); } catch (e) { e1 = String(e?.message ?? e); }
    assert(/no esta disponible|no soportado|compatibles/i.test(e1), "Error de motor invalido poco claro: " + e1);
    let e2 = "";
    try { await invoke("tts_generate", { input: { text: "x", language: "es", engine: "sapi", voice: "voz_que_no_existe_xyz", rate: 1, pitch: 0, format: "wav" } }); } catch (e) { e2 = String(e?.message ?? e); }
    assert(/no esta instalada|no existe|disponibles/i.test(e2), "Error de voz inexistente poco claro: " + e2);
    let e3 = "";
    try { await invoke("tts_generate", { input: { text: "x", language: "es", engine: "piper", voice: "voz_inexistente.onnx", rate: 1, pitch: 0, format: "wav" } }); } catch (e) { e3 = String(e?.message ?? e); }
    assert(/no existe|no esta disponible/i.test(e3), "Error de voz Piper inexistente poco claro: " + e3);
    return { unknownEngine: e1, missingSapiVoice: e2.slice(0, 160), missingPiperVoice: e3.slice(0, 160) };
  });

  // 6. Recuperación de id huérfano en autosave y generate (causa del error original).
  await step("recuperacion de id huerfano en borrador y generacion", async () => {
    const draft = await invoke("tts_autosave", { draft: { id: "id-huerfano-que-no-existe", text: "Borrador recuperado tras huerfano.", language: "es", engine: "sapi", voice: sapiVoice, rate: 1 } });
    assert(draft && draft.id && draft.id !== "id-huerfano-que-no-existe", "No se recupero el id huerfano en autosave");
    assert(draft.text === "Borrador recuperado tras huerfano.", "No se conservo el texto al recuperar");
    const item = await invoke("tts_generate", { input: { id: "otro-id-huerfano-inexistente", text: "Generacion con id huerfano recuperada.", language: "es", engine: "sapi", voice: sapiVoice, rate: 1, pitch: 0, format: "wav" } });
    assert(item.status === "completed" && item.id !== "otro-id-huerfano-inexistente", "No se recupero la generacion con id huerfano");
    verifyWav(item.outputPath);
    return { draftId: draft.id, generatedId: item.id, status: item.status };
  });

  // 7. Persistencia en interfaz + reconciliación de selección inválida y aviso visible.
  await step("UI TTS: seleccion invalida persistida se reconcilia con aviso y sintetiza", async () => {
    // Sembrar localStorage con una selección inválida como la que provocaba el error.
    await page.evaluate(() => {
      window.localStorage.setItem("par2rvc.tts.currentId.v2", JSON.stringify("borrador-huerfano-persistido"));
      window.localStorage.setItem("par2rvc.tts.form.v2", JSON.stringify({ text: "Prueba desde la interfaz con seleccion recuperada.", language: "fr", engine: "motor_inexistente", voice: "voz_inexistente", rate: 1, pitch: 0, modelId: "", rvcPitch: 0, rvcIndexRate: 0, rvcProtect: 0.33, format: "wav" }));
    });
    await page.reload();
    await sleep(1500);
    await nav("Texto a voz", "Texto a voz");
    await page.locator(".textarea").first().waitFor({ timeout: 10000 });
    // Esperar a que cargue el catálogo y aparezca el aviso de reconciliación.
    await sleep(2200);
    const text = await page.locator(".content").innerText();
    assert(/no está disponible|no existe en este catálogo|se seleccionó/i.test(text), "No se mostro aviso de motor/selección no disponible");
    const engineVal = await fieldSelect(/Motor TTS/).inputValue();
    const voiceVal = await fieldSelect(/Voz TTS/).inputValue();
    assert(engineVal && engineVal !== "motor_inexistente", "El motor inválido persistido no se reconcilió");
    assert(voiceVal && voiceVal !== "voz_inexistente", "La voz inválida persistida no se reconcilió");
    // Generar desde la UI con el motor reconciliado (sin RVC).
    await page.locator(".textarea").first().fill("Prueba desde la interfaz con seleccion recuperada.");
    await sleep(700);
    const genBtn = page.getByRole("button", { name: /Generar voz/ }).first();
    assert(await genBtn.isEnabled(), "El boton de generar no esta habilitado tras reconciliar");
    await genBtn.click();
    let item = null;
    for (let i = 0; i < 120; i++) {
      const items = await invoke("list_tts_items");
      item = items.find((it) => it.text === "Prueba desde la interfaz con seleccion recuperada." && (it.status === "completed" || it.status === "error"));
      if (item) break;
      await sleep(1000);
    }
    assert(item, "La UI no genero el elemento TTS");
    assert(item.status === "completed", "La UI TTS fallo: " + (item.error || item.status));
    verifyWav(item.outputPath);
    const persisted = await page.evaluate(() => window.localStorage.getItem("par2rvc.tts.currentId.v2"));
    assert(persisted && persisted.includes(item.id), "El id del borrador generado no se persistio en localStorage");
    return { engineVal, voiceVal, itemId: item.id, status: item.status, persistedId: true, outputPath: item.outputPath };
  });

  // 8. Persistencia tras recargar la app en la misma sesión de almacenamiento.
  await step("UI TTS: la seleccion valida persiste tras recargar", async () => {
    await page.reload();
    await sleep(1600);
    await nav("Texto a voz", "Texto a voz");
    await sleep(2000);
    const engineVal = await fieldSelect(/Motor TTS/).inputValue();
    const voiceVal = await fieldSelect(/Voz TTS/).inputValue();
    assert(engineVal && voiceVal, "La seleccion de motor/voz no se restauro tras recargar");
    const historyText = await page.locator(".content").innerText();
    assert(historyText.includes("Prueba desde la interfaz"), "El historial TTS no se restauro tras recargar");
    return { engineVal, voiceVal };
  });

  // 9. Interfaz de tiempo real: modo automatico/manual conserva valores y pitch separado del F0.
  await step("UI tiempo real: Automatico/Manual conserva controles, VAD y pitch", async () => {
    await nav("Tiempo real", "Conversión en tiempo real");
    await page.getByRole("button", { name: "Manual", exact: true }).click();
    await sleep(200);
    const blockSelect = field(/Tamaño de bloque/).locator("select");
    assert(await blockSelect.isEnabled(), "El bloque manual no se habilita en modo Manual");
    await blockSelect.selectOption("800");
    await field(/Contexto extra/).locator("input[type=range]").first().evaluate((el) => {
      const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value").set;
      setter.call(el, "1200");
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
    });
    await sleep(200);
    const pitchSwitch = page.locator(".switch", { hasText: /Pitch automático/ }).first();
    const pitchBox = pitchSwitch.locator("input[type=checkbox]");
    if (!(await pitchBox.isChecked())) await pitchSwitch.click();
    await sleep(200);
    // Volver a Automático: los valores manuales deben seguir siendo 800/1200.
    await page.getByRole("button", { name: "Automático", exact: true }).click();
    await sleep(250);
    assert(!(await blockSelect.isEnabled()), "El bloque manual deberia estar deshabilitado en Automatico");
    await page.getByRole("button", { name: "Manual", exact: true }).click();
    await sleep(250);
    assert((await blockSelect.inputValue()) === "800", "El bloque manual se perdio al cambiar de modo");
    const extraVal = await field(/Contexto extra/).locator("input[type=range]").first().inputValue();
    assert(Number(extraVal) === 1200, "El contexto manual se perdio al cambiar de modo: " + extraVal);
    const text = await page.locator(".content").innerText();
    assert(/AstraF0/.test(text), "La UI no muestra el algoritmo F0 compatible AstraF0");
    assert(/RMVPE y FCPE no están incluidos/i.test(text), "La UI no explica que RMVPE/FCPE no estan disponibles");
    assert(/VAD por energía/i.test(text), "Falta el control VAD");
    // Desactivar pitch automático restaura el control manual de semitonos.
    if (await pitchBox.isChecked()) await pitchSwitch.click();
    await sleep(200);
    const pitchRange = field(/Tono \(pitch\)/).locator("input[type=range]").first();
    assert(await pitchRange.isEnabled(), "El pitch manual no esta disponible al desactivar el automatico");
    return { blockManual: await blockSelect.inputValue(), extraManual: extraVal, f0: "AstraF0", vad: true, pitchManualEnabled: true };
  });

  const failed = results.filter((r) => !r.ok);
  const report = { ok: failed.length === 0, results, consoleErrors };
  fs.writeFileSync(OUT_JSON, JSON.stringify(report, null, 2), "utf8");
  await browser.close().catch(() => undefined);
  if (failed.length > 0) process.exit(1);
}

main().catch((e) => {
  console.error("FALLO E2E TTS:", e?.stack || e);
  fs.writeFileSync(OUT_JSON, JSON.stringify({ ok: false, results, consoleErrors, fatal: String(e?.message || e) }, null, 2), "utf8");
  process.exit(1);
});
