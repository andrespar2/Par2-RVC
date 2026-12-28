// Comprobación E2E de compatibilidad: importar modelo/dataset y convertir un WAV real a MP3.
// Precondición: app temporal activada (seguridad temporal + bootstrap aislado).
import { chromium } from "playwright-core";
import fs from "node:fs";
import path from "node:path";

const CDP_URL = process.env.PAR2RVC_CDP_URL || "http://127.0.0.1:9222";
const OUT_JSON = process.env.PAR2RVC_COMPAT_JSON || "test-output/compat-fix-results.json";
const ROOT = process.cwd();
const MODEL = path.join(ROOT, "engines", "rvc", "assets", "weights", "par2_smoke_v1.pth");
const INDEX = path.join(ROOT, "engines", "rvc", "assets", "indices", "par2_smoke_v1_added_IVF46_Flat_nprobe_1_par2_smoke_v1_v2.index");
const SMOKE = "C:\\Users\\Usuario\\AppData\\Local\\Temp\\opencode\\par2-smoke";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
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
  const status = await invoke("get_activation_status");
  assert(status.usable, "La app temporal debe estar activada");
  const settings = await invoke("get_settings");
  if (settings.engineMode !== "cpu") await invoke("save_settings", { settings: { ...settings, engineMode: "cpu" } });

  const ch = await invoke("import_model", { input: { characterName: "Compat E2E", description: "Prueba temporal de compatibilidad.", modelPath: MODEL, indexPath: fs.existsSync(INDEX) ? INDEX : null, name: "Demo Compat 40k", notes: "Prueba aislada." } });
  assert(ch && ch.id, "import_model fallo");
  const chars = await invoke("list_characters");
  const model = chars.flatMap((c) => c.models).find((m) => m.name === "Demo Compat 40k");
  assert(model, "El modelo importado no aparece en la biblioteca");

  const files = [0, 1, 2, 3].map((i) => path.join(SMOKE, "tts", `muestra${i}.wav`)).filter((p) => fs.existsSync(p));
  assert(files.length >= 2, "Faltan WAV de muestra para el dataset");
  const ds = await invoke("import_dataset_files", { name: "Dataset compat E2E", files, consent: true });
  assert(ds && ds.id && ds.audioCount >= 2, "import_dataset_files fallo o rechazo todo");
  const datasets = await invoke("list_datasets");
  assert(datasets.some((d) => d.id === ds.id), "El dataset no aparece listado");

  const input = path.join(SMOKE, "tts", "muestra1.wav");
  const batch = await invoke("convert_files", { input: { files: [input], modelId: model.id, params: { pitch: 0, indexRate: model.indexPath ? 0.5 : 0, protect: 0.33, rmsMixRate: 1.0 }, format: "mp3", outputDir: null, suffix: "compat" } });
  assert(batch.completed === 1, "La conversion fallo: " + JSON.stringify(batch.results?.[0]?.error || batch));
  const r = batch.results[0];
  assert(r.outputPath && fs.existsSync(r.outputPath) && fs.statSync(r.outputPath).size > 1000, "No se genero el MP3 convertido");
  assert(r.duration > 0.5, "Duracion convertida invalida");
  const recs = await invoke("list_recordings");
  assert(recs.some((rec) => rec.id === r.recordingId), "La conversion no quedo registrada en Grabaciones");
  const out = { ok: true, modelId: model.id, datasetId: ds.id, audioCount: ds.audioCount, converted: { outputPath: r.outputPath, duration: r.duration, elapsedMs: r.elapsedMs, format: "mp3" } };
  fs.writeFileSync(OUT_JSON, JSON.stringify(out, null, 2), "utf8");
  console.log(JSON.stringify(out));
  await browser.close().catch(() => undefined);
}
main().catch((e) => { console.error("FALLO COMPAT:", e?.stack || e); fs.writeFileSync(OUT_JSON, JSON.stringify({ ok: false, error: String(e?.message || e) }, null, 2), "utf8"); process.exit(1); });
