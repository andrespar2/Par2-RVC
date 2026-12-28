// Prueba E2E sobre la aplicación real (Tauri WebView2) mediante CDP y Playwright.
// Requisitos:
//   1. La app debe estar abierta con WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222
//   2. Para no tocar la seguridad real del equipo, lanzar la app con PAR2RVC_SECURITY_DIR apuntando a
//      una carpeta temporal vacía. La prueba inicializa el administrador local desde la interfaz
//      con credenciales aleatorias efímeras (nunca se guardan ni se imprimen).
// Uso: node tests/e2e/ui-smoke.mjs [--skip-realtime] [--skip-tts] [--only-shots]
import { chromium } from "playwright-core";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..", "..");
const SHOTS = path.join(ROOT, "docs", "capturas");
const OUT_DIR = path.join(ROOT, "test-output");
fs.mkdirSync(SHOTS, { recursive: true });
fs.mkdirSync(OUT_DIR, { recursive: true });

const args = new Set(process.argv.slice(2));
const CDP_URL = process.env.PAR2RVC_CDP_URL || "http://127.0.0.1:9222";
const SMOKE_DIR = process.env.PAR2RVC_SMOKE_DIR || "C:\\Users\\Usuario\\AppData\\Local\\Temp\\opencode\\par2-smoke";
const MODEL_PATH = process.env.PAR2RVC_E2E_MODEL || path.join(ROOT, "engines", "rvc", "assets", "weights", "par2_smoke_v1.pth");
const INDEX_PATH = process.env.PAR2RVC_E2E_INDEX || path.join(ROOT, "engines", "rvc", "assets", "indices", "par2_smoke_v1_added_IVF46_Flat_nprobe_1_par2_smoke_v1_v2.index");
// Credenciales efímeras solo para la carpeta de seguridad temporal de la prueba.
const TEST_ADMIN_USER = "e2e_admin";
let testAdminPassword = `E2e!${crypto.randomBytes(8).toString("hex")}Aa`;

const results = [];
const consoleErrors = [];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function log(msg) { console.log(`[e2e ${new Date().toISOString().slice(11, 19)}] ${msg}`); }

async function step(name, fn, { optional = false } = {}) {
  const started = Date.now();
  try {
    log(`▶ ${name}`);
    const detail = await fn();
    results.push({ step: name, ok: true, ms: Date.now() - started, detail: detail ?? null });
    log(`✔ ${name} (${((Date.now() - started) / 1000).toFixed(1)} s)`);
    return detail;
  } catch (e) {
    const message = String(e?.message || e).slice(0, 1500);
    results.push({ step: name, ok: false, ms: Date.now() - started, error: message, optional });
    log(`✖ ${name}: ${message.split("\n")[0]}`);
    if (!optional) throw e;
    return null;
  }
}

async function main() {
  const browser = await chromium.connectOverCDP(CDP_URL);
  const contexts = browser.contexts();
  let page = null;
  for (const ctx of contexts) {
    for (const p of ctx.pages()) {
      if (!p.url().startsWith("devtools://")) { page = p; break; }
    }
    if (page) break;
  }
  if (!page) throw new Error("No se encontro la pagina de la aplicacion en el endpoint CDP " + CDP_URL);
  page.setDefaultTimeout(30000);
  page.on("console", (m) => { if (m.type() === "error") consoleErrors.push(m.text().slice(0, 500)); });
  page.on("pageerror", (e) => consoleErrors.push("pageerror: " + String(e).slice(0, 500)));
  log(`Conectado a ${page.url()}`);

  const invoke = (cmd, payload = {}) => page.evaluate(async ({ cmd, payload }) => {
    // eslint-disable-next-line no-undef
    return await window.__TAURI_INTERNALS__.invoke(cmd, payload);
  }, { cmd, payload });

  const shot = async (name) => {
    const file = path.join(SHOTS, name);
    await page.screenshot({ path: file });
    log(`  captura ${path.relative(ROOT, file)}`);
  };
  const nav = async (label, title) => {
    await page.locator(".nav-item", { hasText: label }).first().click();
    if (title) await page.locator(".page-title", { hasText: title }).first().waitFor({ timeout: 10000 });
    await sleep(450);
  };
  const field = (labelRegex) => page.locator(".field", { has: page.locator(".field-label", { hasText: labelRegex }) }).first();
  const fieldSelect = (labelRegex) => field(labelRegex).locator("select").first();

  // -----------------------------------------------------------------------
  // 0. Activación local: pantalla inicial, alta del administrador desde la
  //    interfaz (entrada local segura), activación, cambio de contraseña,
  //    cierre de sesión y nuevo inicio con la contraseña nueva.
  // -----------------------------------------------------------------------
  await step("activacion: pantalla de producto no activado y backend bloqueado", async () => {
    await page.locator(".gate-screen").waitFor({ timeout: 30000 });
    const title = (await page.locator(".gate-title").innerText()).trim();
    if (!/no activado/i.test(title)) throw new Error("Titulo de gate inesperado: " + title);
    const st = await invoke("get_activation_status");
    if (st.usable) throw new Error("La app deberia empezar sin activar en una carpeta de seguridad nueva");
    let blocked = "";
    try {
      const s = await invoke("get_settings");
      await invoke("save_settings", { settings: s });
    } catch (e) {
      blocked = String(e?.message ?? e);
    }
    if (!/activaci/i.test(blocked)) throw new Error("El backend no bloqueo save_settings sin activacion: " + blocked);
    await shot("12-activacion.png");
    return { gateTitle: title, backendBlocked: true };
  });

  await step("admin UI: atajo Ctrl+Alt+Shift+A, alta local, activacion y cambio de contrasena", async () => {
    await page.keyboard.press("Control+Alt+Shift+A");
    await page.locator(".modal-title", { hasText: "Administración local" }).waitFor({ timeout: 10000 });
    await page.locator("#admin-username").fill(TEST_ADMIN_USER);
    await page.locator("#admin-password").fill(testAdminPassword);
    await page.locator("#admin-password2").fill(testAdminPassword);
    await page.getByRole("button", { name: "Inicializar administrador" }).click();
    await page.getByText("Activación temporal").first().waitFor({ timeout: 20000 });

    // Activar 15 días desde la UI
    const daysInput = page.locator('input[aria-label="Duración personalizada en días"]');
    await daysInput.fill("15");
    await page.getByRole("button", { name: "Activar", exact: true }).click();
    let st = null;
    for (let i = 0; i < 30; i++) {
      st = await invoke("get_activation_status");
      if (st.usable && st.durationDays === 15) break;
      await sleep(300);
    }
    if (!st?.usable || st.durationDays !== 15) throw new Error("La activacion de 15 dias no se aplico: " + JSON.stringify(st));
    await shot("13-admin.png");

    // Cambiar contraseña desde la UI
    const newPassword = `E2e!Nueva${crypto.randomBytes(8).toString("hex")}Aa`;
    await page.locator("#admin-current-password").fill(testAdminPassword);
    await page.locator("#admin-new-password").fill(newPassword);
    await page.locator("#admin-new-password2").fill(newPassword);
    await page.getByRole("button", { name: "Actualizar contraseña" }).click();
    await sleep(900);
    testAdminPassword = newPassword;

    // Cerrar sesión y comprobar contraseña antigua (falla) y nueva (funciona)
    await page.getByRole("button", { name: "Cerrar sesión" }).click();
    await page.locator("#admin-username").waitFor({ timeout: 10000 });
    await page.locator("#admin-username").fill(TEST_ADMIN_USER);
    await page.locator("#admin-password").fill("ClaveIncorrectaDePrueba123");
    await page.getByRole("button", { name: "Iniciar sesión" }).click();
    await page.locator(".modal .alert-danger").waitFor({ timeout: 15000 });
    await page.locator("#admin-password").fill(testAdminPassword);
    await page.getByRole("button", { name: "Iniciar sesión" }).click();
    await page.getByText("Activación temporal").first().waitFor({ timeout: 20000 });

    // La lista de procesos debe estar visible en el panel
    await page.getByText("Procesos secundarios").waitFor({ timeout: 10000 });
    await shot("13-admin.png");
    await page.locator(".modal-header button[aria-label='Cerrar']").click();
    await page.locator(".modal").waitFor({ state: "detached", timeout: 10000 });
    return { activatedDays: st.durationDays, expiresAt: st.expiresAt, passwordChanged: true, wrongPasswordRejected: true, sessionRelogin: true };
  });

  await step("inicio: interfaz cargada en espanol y sin GitHub en la navegacion", async () => {
    await page.locator(".hero-title").waitFor({ timeout: 30000 });
    const title = await page.locator(".hero-title").innerText();
    if (!/estudio de voz/i.test(title)) throw new Error("Titulo inesperado: " + title);
    const navText = await page.locator(".sidebar").innerText();
    if (/github|sincronizaci/i.test(navText)) throw new Error("La navegacion aun menciona GitHub/sincronizacion: " + navText);
    if (!/Desarrollado por: andrespar2/.test(navText)) throw new Error("Falta el credito en la barra lateral");
    return title.replace(/\s+/g, " ");
  });
  await step("inicio: sonda del motor completa", async () => {
    // Esperar a que la sonda deje de estar "Analizando..." (hasta 150 s; la primera vez con DirectML puede tardar).
    for (let i = 0; i < 150; i++) {
      const label = await page.locator(".engine-mini-title").innerText().catch(() => "");
      if (label && !/Analizando/i.test(label)) return { engineLabel: label.trim(), sub: (await page.locator(".engine-mini-sub").innerText()).trim() };
      await sleep(1000);
    }
    throw new Error("La sonda del motor no termino en 150 s");
  }, { optional: true });
  await sleep(900);
  await shot("01-inicio.png");

  // -----------------------------------------------------------------------
  // 1. Semilla: importar modelo real y dataset mediante comandos del backend
  // -----------------------------------------------------------------------
  const onlyShots = args.has("--only-shots");
  let importedCharacter = null;
  if (!onlyShots) {
    await step("backend: importar modelo RVC real en la biblioteca", async () => {
      const characters = await invoke("list_characters");
      const existing = characters.find((c) => c.name === "Voz Demo RVC");
      if (existing) return { reused: true, characterId: existing.id };
      if (!fs.existsSync(MODEL_PATH)) throw new Error("No existe el modelo de prueba: " + MODEL_PATH);
      const ch = await invoke("import_model", {
        input: {
          characterName: "Voz Demo RVC",
          description: "Modelo RVC v2 40 kHz entrenado de verdad en la prueba de humo (12 clips, 1 época efectiva en CPU).",
          modelPath: MODEL_PATH,
          indexPath: fs.existsSync(INDEX_PATH) ? INDEX_PATH : null,
          name: "Demo v2 40 kHz",
          notes: "Importado por la prueba E2E; uso responsable y con consentimiento.",
        },
      });
      return { characterId: ch.id, models: ch.modelsCount, activeModelId: ch.activeModelId };
    });
    importedCharacter = (await invoke("list_characters")).find((c) => c.name === "Voz Demo RVC") ?? null;

    await step("backend: importar dataset desde audios TTS reales", async () => {
      const ds = await invoke("list_datasets");
      if (ds.length > 0) return { reused: true, datasetId: ds[0].id, audioCount: ds[0].audioCount };
      const ttsFiles = [0, 1, 2, 3].map((i) => path.join(SMOKE_DIR, "tts", `muestra${i}.wav`)).filter((p) => fs.existsSync(p));
      if (ttsFiles.length < 2) throw new Error("No se encontraron los audios de prueba en " + path.join(SMOKE_DIR, "tts"));
      const dataset = await invoke("import_dataset_files", { name: "Dataset demo (voces TTS reales)", files: ttsFiles, consent: true });
      return { datasetId: dataset.id, audioCount: dataset.audioCount, totalDuration: dataset.totalDuration, rejected: dataset.rejected.length };
    });
  }

  // -----------------------------------------------------------------------
  // 2. Capturas y comprobaciones de todas las secciones
  // -----------------------------------------------------------------------
  await step("biblioteca: personaje importado visible", async () => {
    await nav("Biblioteca", "Biblioteca de voces");
    await sleep(1200);
    if (!onlyShots) {
      const hasCard = await page.locator(".character-card", { hasText: "Voz Demo RVC" }).count();
      if (hasCard === 0) throw new Error("No se ve la tarjeta del personaje importado");
      await page.locator(".character-card", { hasText: "Voz Demo RVC" }).first().click({ position: { x: 20, y: 20 } }).catch(() => undefined);
      await page.locator(".character-card", { hasText: "Voz Demo RVC" }).getByRole("button", { name: /Detalles/ }).first().click();
      await page.locator(".modal-title", { hasText: "Voz Demo RVC" }).waitFor({ timeout: 10000 });
      await sleep(500);
      await shot("03-biblioteca.png");
      await page.locator(".modal-header button[aria-label='Cerrar']").click();
      await sleep(250);
      return { cardVisible: true };
    }
    await shot("03-biblioteca.png");
    return { onlyShots: true };
  });

  await step("entrenamiento: dataset listado y formulario funcional", async () => {
    await nav("Entrenamiento", "Entrenamiento de voces");
    await sleep(900);
    if (!onlyShots) {
      const text = await page.locator(".content").innerText();
      if (!/Dataset demo/.test(text)) throw new Error("El dataset importado no aparece en Entrenamiento");
      const episodes = field(/Épocas totales/).locator("input");
      await episodes.fill("5");
      const val = await episodes.inputValue();
      if (val !== "5") throw new Error("No se pudo editar el campo de epocas");
      await episodes.fill("20");
    }
    await shot("02-entrenamiento.png");
    return { datasetVisible: true };
  });

  await step("tiempo real: pagina y dispositivos", async () => {
    await nav("Tiempo real", "Conversión en tiempo real");
    await sleep(1200);
    const selects = await page.locator("select").count().catch(() => 0);
    await shot("04-tiempo-real.png");
    return { selectCount: selects };
  });

  await step("conversion: pagina lista", async () => {
    await nav("Conversión", "Conversión de grabaciones");
    await sleep(900);
    await shot("05-conversion.png");
    return { title: (await page.locator(".page-title").innerText()).trim() };
  });

  await step("historial y grabaciones: capturas", async () => {
    await nav("Grabaciones", "Grabaciones");
    await sleep(1200);
    await shot("07-grabaciones.png");
    await nav("Historial", "Historial de actividades");
    await sleep(900);
    await shot("08-historial.png");
    return { ok: true };
  });

  await step("configuracion: sonda y almacenamiento visibles", async () => {
    await nav("Configuración", "Configuración");
    await sleep(900);
    const text = await page.locator(".content").innerText();
    if (!/Carpeta principal de almacenamiento/.test(text)) throw new Error("No se ve la tarjeta de almacenamiento");
    await shot("10-configuracion.png");
    return { storage: (await invoke("get_settings")).storageRoot };
  });

  if (onlyShots) {
    await browser.close().catch(() => undefined);
    finish();
    return;
  }

  // -----------------------------------------------------------------------
  // 3. TTS real (Piper + conversion RVC) desde la interfaz
  // -----------------------------------------------------------------------
  if (!args.has("--skip-tts")) {
    await step("ajustes: forzar motor CPU para las pruebas de inferencia", async () => {
      const s = await invoke("get_settings");
      if (s.engineMode !== "cpu") await invoke("save_settings", { settings: { ...s, engineMode: "cpu" } });
      return { engineMode: "cpu" };
    });
    await step("TTS+RVC: generar voz con Piper y convertirla con el modelo demo", async () => {
      const text = "Hola, esta es una prueba real de texto a voz con Piper y conversion RVC en Par2 RVC.";
      await nav("Texto a voz", "Texto a voz");
      await page.locator(".textarea").first().waitFor({ timeout: 10000 });
      // Reutilizar un resultado ya generado en una ejecucion anterior (idempotencia de la prueba).
      const previous = (await invoke("list_tts_items")).find((it) => it.text === text && it.status === "completed" && it.outputPath && it.rawAudioPath && fs.existsSync(it.outputPath) && fs.existsSync(it.rawAudioPath));
      if (previous) {
        // Esperar a que la pagina termine de detectar motores/voces (SAPI/Piper) antes de capturar.
        for (let i = 0; i < 40; i++) {
          const n = await fieldSelect(/Motor TTS/).locator("option").count().catch(() => 0);
          if (n >= 2) break;
          await sleep(400);
        }
        await sleep(500);
        await page.locator(".list-item", { hasText: text.slice(0, 40) }).first().click({ timeout: 10000 }).catch(() => undefined);
        await sleep(1500);
        await shot("06-texto-a-voz.png");
        return { reused: true, id: previous.id, engine: previous.engine, voice: previous.voice, modelId: previous.modelId, raw: previous.rawAudioPath, output: previous.outputPath, duration: previous.duration, text };
      }
      // Esperar a que se carguen las voces.
      for (let i = 0; i < 40; i++) {
        const opts = await fieldSelect(/Motor TTS/).locator("option").count();
        if (opts > 0) break;
        await sleep(500);
      }
      await fieldSelect(/Motor TTS/).selectOption("piper");
      await sleep(700);
      const voiceSelect = fieldSelect(/Voz TTS/);
      const voiceValues = await voiceSelect.locator("option").evaluateAll((opts) => opts.map((o) => o.value));
      const esVoice = voiceValues.find((v) => v.startsWith("es_ES")) || voiceValues[0];
      if (!esVoice) throw new Error("No hay voces Piper disponibles");
      await voiceSelect.selectOption(esVoice);
      const modelSelect = fieldSelect(/Personaje \/ modelo RVC/);
      const modelOptions = await modelSelect.locator("option").evaluateAll((opts) => opts.map((o) => ({ value: o.value, text: o.textContent || "" })));
      const demoModel = modelOptions.find((o) => /Demo v2/i.test(o.text));
      if (!demoModel) throw new Error("No se encontro el modelo demo en el selector TTS");
      await modelSelect.selectOption(demoModel.value);
      await sleep(300);
      await page.locator(".textarea").first().fill(text);
      await sleep(900); // autosave
      const genBtn = page.getByRole("button", { name: /Generar voz con TTS \+ RVC/ });
      await genBtn.waitFor({ timeout: 10000 });
      for (let i = 0; i < 30; i++) { if (await genBtn.isEnabled()) break; await sleep(300); }
      if (!(await genBtn.isEnabled())) throw new Error("El boton de generar no esta habilitado");
      await genBtn.click();
      let item = null;
      for (let i = 0; i < 360; i++) {
        const items = await invoke("list_tts_items");
        item = items.find((it) => it.text === text);
        if (item && (item.status === "completed" || item.status === "error")) break;
        await sleep(1500);
      }
      if (!item) throw new Error("No se creo el elemento TTS");
      if (item.status !== "completed") throw new Error("TTS fallo: " + (item.error || item.status));
      if (!fs.existsSync(item.rawAudioPath || "")) throw new Error("No existe la voz base TTS");
      if (!fs.existsSync(item.outputPath || "")) throw new Error("No existe el audio convertido");
      await sleep(800);
      await shot("06-texto-a-voz.png");
      return { id: item.id, engine: item.engine, voice: item.voice, modelId: item.modelId, raw: item.rawAudioPath, output: item.outputPath, duration: item.duration, text };
    });
  }

  // -----------------------------------------------------------------------
  // 4. Conversion offline real por lotes (backend, mismo comando que usa la UI)
  // -----------------------------------------------------------------------
  let converted = null;
  await step("conversion offline: archivo WAV -> MP3 con modelo RVC real", async () => {
    // Reutilizar una conversion MP3 ya existente si la prueba se ejecuta de nuevo.
    const existing = (await invoke("list_recordings")).find((rec) => rec.source === "conversion" && rec.exists && rec.filePath.toLowerCase().endsWith(".mp3"));
    if (existing && fs.existsSync(existing.filePath)) {
      converted = { outputPath: existing.filePath, title: existing.title, duration: existing.duration, elapsedMs: null, recordingId: existing.id, format: "mp3" };
      return { reused: true, output: existing.filePath, title: existing.title, duration: existing.duration };
    }
    const characters = await invoke("list_characters");
    const model = characters.flatMap((c) => c.models).find((m) => m.name === "Demo v2 40 kHz") ?? characters.flatMap((c) => c.models)[0];
    if (!model) throw new Error("No hay modelo para convertir");
    const input = path.join(SMOKE_DIR, "tts", "muestra1.wav");
    if (!fs.existsSync(input)) throw new Error("No existe " + input);
    const batch = await invoke("convert_files", {
      input: { files: [input], modelId: model.id, params: { pitch: 0, indexRate: 0.5, protect: 0.33, rmsMixRate: 1.0 }, format: "mp3", outputDir: null, suffix: "e2e" },
    });
    if (batch.completed !== 1) throw new Error("La conversion fallo: " + JSON.stringify(batch.results?.[0]?.error));
    const r = batch.results[0];
    if (!fs.existsSync(r.outputPath)) throw new Error("No existe el MP3 convertido");
    converted = { ...r, title: path.basename(r.outputPath) };
    return { output: r.outputPath, duration: r.duration, elapsedMs: r.elapsedMs, recordingId: r.recordingId };
  });

  await step("grabaciones: conversion visible en la lista", async () => {
    await nav("Grabaciones", "Grabaciones");
    await sleep(1500);
    const text = await page.locator(".content").innerText();
    const shown = converted && (text.includes(converted.title) || text.includes(path.basename(converted.outputPath)));
    if (converted && !shown) throw new Error("La conversion no aparece en Grabaciones (titulo esperado: " + converted.title + ")");
    await shot("07-grabaciones.png");
    return { listed: !!converted, title: converted?.title };
  });

  // -----------------------------------------------------------------------
  // 5. Conversion en tiempo real real (CPU) con grabacion
  // -----------------------------------------------------------------------
  if (!args.has("--skip-realtime")) {
    await step("tiempo real: iniciar sesion, monitorizar y detener", async () => {
      await nav("Tiempo real", "Conversión en tiempo real");
      await sleep(1000);
      // Modelo demo
      const modelSelect = field(/Modelo RVC/).locator("select").first();
      const modelOptions = await modelSelect.locator("option").evaluateAll((opts) => opts.map((o) => ({ value: o.value, text: o.textContent || "" })));
      const demo = modelOptions.find((o) => /Demo v2/i.test(o.text));
      if (!demo) throw new Error("No se encontro el modelo demo en tiempo real");
      await modelSelect.selectOption(demo.value);
      await sleep(300);
      // El modo automatico decide el bloque; pasar a Manual para fijar 1200 ms en CPU.
      const manualBtn = page.getByRole("button", { name: "Manual", exact: true });
      if ((await manualBtn.count()) > 0 && (await manualBtn.isEnabled())) {
        await manualBtn.click();
        await sleep(200);
      }
      // Bloque grande para CPU
      await field(/Tamaño de bloque/).locator("select").selectOption("1200");
      // Activar grabacion
      const recSwitch = page.locator(".switch", { hasText: /Grabar el audio convertido/ }).first();
      const checkbox = recSwitch.locator("input[type=checkbox]");
      if (!(await checkbox.isChecked())) await recSwitch.click();
      await sleep(200);
      const startBtn = page.getByRole("button", { name: /Iniciar conversión en tiempo real/ });
      await startBtn.waitFor({ timeout: 10000 });
      if (!(await startBtn.isEnabled())) throw new Error("El boton de iniciar tiempo real no esta habilitado");
      await startBtn.click();
      // Esperar a que la sesion este activa (carga de HuBERT/AstraF0/modelo en CPU)
      let active = false;
      let lastError = "";
      for (let i = 0; i < 200; i++) {
        const st = await invoke("realtime_status");
        if (st.active) { active = true; break; }
        const errText = await page.locator(".alert-danger").last().innerText().catch(() => "");
        if (errText) lastError = errText;
        const stopVisible = await page.getByRole("button", { name: /Detener conversión/ }).count().catch(() => 0);
        if (stopVisible > 0) { active = true; break; }
        await sleep(1000);
      }
      if (!active) throw new Error("La sesion de tiempo real no se activo: " + lastError.slice(0, 400));
      await sleep(14000);
      const statusMid = await invoke("realtime_status");
      await shot("04-tiempo-real.png");
      const stopBtn = page.getByRole("button", { name: /Detener conversión/ });
      await stopBtn.click();
      for (let i = 0; i < 80; i++) {
        const summary = await page.locator(".card-title", { hasText: "Resumen de la última sesión" }).count().catch(() => 0);
        if (summary > 0) break;
        await sleep(750);
      }
      await sleep(600);
      await shot("11-tiempo-real-resumen.png");
      const stAfter = await invoke("realtime_status");
      return { statusMid, statusAfter: stAfter, active };
    }, { optional: true });
  }

  // -----------------------------------------------------------------------
  // 6. Activacion: vencimiento real, bloqueo, desactivacion, renovacion y datos
  // -----------------------------------------------------------------------
  await step("activacion: vencimiento, bloqueo de gate, desactivacion, renovacion y datos intactos", async () => {
    const login = await invoke("admin_login", { username: TEST_ADMIN_USER, password: testAdminPassword });
    const token = login.token;
    const before = await invoke("list_characters");
    // Duracion fraccionaria minima solo para pruebas internas (~1,7 s).
    await invoke("admin_activate", { token, days: 0.00002 });
    let expired = null;
    for (let i = 0; i < 40; i++) {
      expired = await invoke("get_activation_status");
      if (expired.state === "expired" && !expired.usable) break;
      await sleep(400);
    }
    if (expired?.state !== "expired" || expired.usable) throw new Error("No vencio la activacion: " + JSON.stringify(expired));
    await page.locator(".gate-screen").waitFor({ timeout: 15000 });
    const gateTitle = (await page.locator(".gate-title").innerText()).trim();
    if (!/vencid/i.test(gateTitle)) throw new Error("Titulo de vencimiento inesperado: " + gateTitle);
    await shot("14-activacion-vencida.png");
    let blocked = "";
    try {
      await invoke("tts_generate", { input: { text: "x", language: "es", engine: "sapi", voice: "", rate: 1, pitch: 0, rvcPitch: 0, rvcIndexRate: 0, rvcProtect: 0.33, format: "wav" } });
    } catch (e) {
      blocked = String(e?.message ?? e);
    }
    if (!/activaci/i.test(blocked)) throw new Error("El backend no bloqueo TTS al vencer: " + blocked);
    const after = await invoke("list_characters");
    if (after.length < before.length) throw new Error("Se perdieron personajes al vencer la activacion");

    const inactive = await invoke("admin_deactivate", { token });
    if (inactive.usable || inactive.state !== "inactive") throw new Error("La desactivacion fallo: " + JSON.stringify(inactive));
    let gateInactive = "";
    for (let i = 0; i < 30; i++) {
      gateInactive = (await page.locator(".gate-title").innerText().catch(() => "")).trim();
      if (/desactivada/i.test(gateInactive)) break;
      await sleep(400);
    }
    if (!/desactivada/i.test(gateInactive)) throw new Error("El gate no mostro la activacion desactivada: " + gateInactive);

    const renewed = await invoke("admin_activate", { token, days: 30 });
    if (!renewed.usable) throw new Error("La renovacion fallo: " + JSON.stringify(renewed));
    // Al renovar, la app vuelve al shell en la ultima pagina visitada (puede no ser Inicio).
    await page.locator(".app-shell").waitFor({ timeout: 20000 });
    await invoke("admin_logout", { token });
    return {
      expiryGateTitle: gateTitle,
      ttsBlockedWhenExpired: true,
      inactiveGateTitle: gateInactive,
      renewedDays: renewed.durationDays,
      charactersBefore: before.length,
      charactersAfter: after.length,
    };
  });

  // Historial final con actividad
  await step("historial final con actividad registrada", async () => {
    await nav("Historial", "Historial de actividades");
    await sleep(1000);
    await shot("08-historial.png");
    const items = await invoke("list_activity_log", { limit: 100, category: null, level: null });
    return { activityCount: items.length, last: items.slice(0, 3).map((a) => a.action + ": " + a.detail.slice(0, 120)) };
  });
  await step("inicio final con contadores actualizados", async () => {
    await nav("Inicio");
    await page.locator(".hero-title").waitFor({ timeout: 10000 });
    await sleep(1200);
    await shot("01-inicio.png");
    const st = await invoke("get_system_status");
    return { counts: st.counts, engineReady: st.engineReady };
  });

  await browser.close().catch(() => undefined);
  finish();
}

function finish() {
  const ok = results.filter((r) => r.ok).length;
  const failed = results.filter((r) => !r.ok && !r.optional).length;
  const optionalFailed = results.filter((r) => !r.ok && r.optional).length;
  const summary = { finishedAt: new Date().toISOString(), ok, failed, optionalFailed, consoleErrors: [...new Set(consoleErrors)].slice(0, 30), results };
  fs.writeFileSync(path.join(OUT_DIR, "e2e-results.json"), JSON.stringify(summary, null, 2), "utf8");
  console.log(`\n[e2e] RESULTADO: ${ok} correctos, ${failed} fallidos, ${optionalFailed} opcionales fallidos. Errores de consola: ${summary.consoleErrors.length}`);
  for (const e of summary.consoleErrors.slice(0, 10)) console.log("  console:", e);
  process.exit(failed > 0 ? 1 : 0);
}

main().catch((e) => {
  console.error("[e2e] Error fatal:", e);
  results.push({ step: "fatal", ok: false, error: String(e?.stack || e).slice(0, 2000) });
  finish();
});
