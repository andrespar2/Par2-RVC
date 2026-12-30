import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { convertFileSrc } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import { openPath, revealItemInDir } from "@tauri-apps/plugin-opener";
import type {
  ActivationStatus,
  Activity,
  AdminAuthResponse,
  AudioDevice,
  AudioInfo,
  AudioToolsInfo,
  Character,
  ConversionBatch,
  ConversionParams,
  Dataset,
  DenoiseInput,
  DenoiseResult,
  Model,
  ModelIntegrity,
  ProcessRecord,
  Recording,
  RealtimeInfo,
  RealtimeParams,
  RealtimeStatus,
  SeparationInput,
  SeparationResult,
  Settings,
  SystemStatus,
  TrainingJob,
  TtsItem,
  TtsVoicesResponse,
  Waveform,
} from "./types";

export function fileUrl(path: string): string {
  return convertFileSrc(path);
}

export async function listenEvent<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  return listen<T>(event, (e) => handler(e.payload));
}

// ---------------------------------------------------------------------------
// Dialogos y utilidades de archivos
// ---------------------------------------------------------------------------
function asPaths(result: string | string[] | null): string[] {
  if (!result) return [];
  return Array.isArray(result) ? result : [result];
}

export const AUDIO_EXTENSIONS = ["wav", "mp3", "flac", "m4a", "ogg", "opus", "aac", "wma", "mp4", "mkv", "webm"];

export async function pickAudioFiles(): Promise<string[]> {
  const res = await open({
    multiple: true,
    directory: false,
    title: "Seleccionar audios",
    filters: [{ name: "Audio compatible", extensions: AUDIO_EXTENSIONS }],
  });
  return asPaths(res as string | string[] | null);
}

export async function pickPthFile(): Promise<string | null> {
  const res = await open({ multiple: false, directory: false, title: "Seleccionar modelo RVC (.pth)", filters: [{ name: "Modelo RVC", extensions: ["pth"] }] });
  return asPaths(res as string | string[] | null)[0] ?? null;
}

export async function pickIndexFile(): Promise<string | null> {
  const res = await open({ multiple: false, directory: false, title: "Seleccionar índice FAISS (.index)", filters: [{ name: "Índice FAISS", extensions: ["index"] }] });
  return asPaths(res as string | string[] | null)[0] ?? null;
}

export async function pickImageFile(): Promise<string | null> {
  const res = await open({ multiple: false, directory: false, title: "Seleccionar imagen", filters: [{ name: "Imagen", extensions: ["png", "jpg", "jpeg", "webp", "gif", "bmp"] }] });
  return asPaths(res as string | string[] | null)[0] ?? null;
}

export async function pickFolder(title = "Seleccionar carpeta"): Promise<string | null> {
  const res = await open({ multiple: false, directory: true, title });
  return asPaths(res as string | string[] | null)[0] ?? null;
}

export async function pickSavePath(defaultName: string, filters: Array<{ name: string; extensions: string[] }>): Promise<string | null> {
  const res = await save({ defaultPath: defaultName, filters });
  return (res as string | null) ?? null;
}

export async function revealPath(path: string): Promise<void> {
  try {
    await revealItemInDir(path);
  } catch {
    const dir = path.replace(/[\\/][^\\/]*$/, "");
    await openPath(dir || path);
  }
}

export async function openFolder(path: string): Promise<void> {
  await openPath(path);
}

// ---------------------------------------------------------------------------
// Sistema y configuracion
// ---------------------------------------------------------------------------
export const getSettings = () => invoke<Settings>("get_settings");
export const saveSettings = (settings: Settings) => invoke<Settings>("save_settings", { settings });
export const getSystemStatus = () => invoke<SystemStatus>("get_system_status");
export const listAudioDevices = () => invoke<AudioDevice[]>("list_audio_devices");
export const getWaveform = (path: string, buckets = 900) => invoke<Waveform>("get_waveform", { path, buckets });
export const getAudioInfo = (path: string) => invoke<AudioInfo>("get_audio_info", { path });
export const copyFile = (src: string, dest: string) => invoke<string>("copy_file", { src, dest });
export const refreshEngineProbe = () => invoke<Record<string, unknown>>("refresh_engine_probe");
export const getEngineProbe = () => invoke<Record<string, unknown>>("get_engine_probe");
export const changeStorageRoot = (newRoot: string) => invoke<Settings>("change_storage_root", { newRoot });

// ---------------------------------------------------------------------------
// Biblioteca
// ---------------------------------------------------------------------------
export const listCharacters = () => invoke<Character[]>("list_characters");
export const listModels = () => invoke<Model[]>("list_models");
export const createCharacter = (name: string, description: string) => invoke<Character>("create_character", { name, description });
export const updateCharacter = (id: string, name: string, description: string, tags: string[]) =>
  invoke<Character>("update_character", { id, name, description, tags });
export const deleteCharacter = (id: string, deleteFiles: boolean) => invoke<void>("delete_character", { id, deleteFiles });
export const duplicateCharacter = (id: string) => invoke<Character>("duplicate_character", { id });
export const setCharacterAvatar = (id: string, sourcePath: string) => invoke<Character>("set_character_avatar", { id, sourcePath });
export const setActiveModel = (characterId: string, modelId: string) => invoke<Character>("set_active_model", { characterId, modelId });
export const deleteModel = (modelId: string, deleteFiles: boolean) => invoke<void>("delete_model", { modelId, deleteFiles });
export const verifyModelIntegrity = (modelId: string) => invoke<ModelIntegrity>("verify_model_integrity", { modelId });

export interface ImportModelPayload {
  characterId?: string | null;
  characterName: string;
  description?: string | null;
  modelPath: string;
  indexPath?: string | null;
  name?: string | null;
  notes?: string | null;
}
export const importModel = (input: ImportModelPayload) => invoke<Character>("import_model", { input });
export const exportModel = (modelId: string, destZip: string, includeCheckpoints: boolean) =>
  invoke<{ path: string; sizeBytes: number }>("export_model", { modelId, destZip, includeCheckpoints });
export const exportCharacter = (characterId: string, destZip: string) =>
  invoke<{ path: string; sizeBytes: number }>("export_character", { characterId, destZip });

// ---------------------------------------------------------------------------
// Datasets y entrenamiento
// ---------------------------------------------------------------------------
export const scanAudioFolder = (path: string) => invoke<string[]>("scan_audio_folder", { path });
export const importDatasetFiles = (name: string, files: string[], consent: boolean) =>
  invoke<Dataset>("import_dataset_files", { name, files, consent });
export const listDatasets = () => invoke<Dataset[]>("list_datasets");
export const deleteDataset = (id: string, deleteFiles: boolean) => invoke<void>("delete_dataset", { id, deleteFiles });

export interface StartTrainingPayload {
  characterId?: string | null;
  characterName: string;
  description?: string | null;
  datasetId: string;
  epochs: number;
  batchSize: number;
  sampleRate: number;
  saveEvery: number;
  keepLatest: boolean;
  cacheGpu: boolean;
  device: string;
  segmentSeconds: number;
  numWorkers: number;
  gpuIndex: number;
}

export const startTrainingJob = (input: StartTrainingPayload) => invoke<TrainingJob>("start_training_job", { input });
export const getTrainingState = () => invoke<{ jobs: TrainingJob[]; activeJobId: string | null; maxEpochs: number }>("get_training_state");
export const trainingControl = (jobId: string, command: "pause" | "resume" | "cancel") => invoke<void>("training_control", { jobId, command });
export const resumeTrainingJob = (jobId: string) => invoke<TrainingJob>("resume_training_job", { jobId });
export const getTrainingLog = (jobId: string, maxLines = 400) => invoke<string[]>("get_training_log", { jobId, maxLines });

// ---------------------------------------------------------------------------
// Conversion de grabaciones
// ---------------------------------------------------------------------------
export interface ConvertPayload {
  files: string[];
  modelId: string;
  params: ConversionParams;
  format: string;
  outputDir?: string | null;
  suffix?: string | null;
}
export const convertFiles = (input: ConvertPayload) => invoke<ConversionBatch>("convert_files", { input });

// ---------------------------------------------------------------------------
// Tiempo real
// ---------------------------------------------------------------------------
export const realtimeStart = (params: RealtimeParams) => invoke<RealtimeInfo>("realtime_start", { params });

// Herramientas de audio offline: separacion de pistas (Demucs) y reduccion de ruido (RNNoise)
export const getAudioToolsInfo = () => invoke<AudioToolsInfo>("get_audio_tools_info");
export const separateAudio = (input: SeparationInput) => invoke<SeparationResult>("separate_audio", { input });
export const denoiseAudio = (input: DenoiseInput) => invoke<DenoiseResult>("denoise_audio", { input });
export const cancelAudioTool = () => invoke<{ cancelled: boolean; jobId?: string; tool?: string }>("cancel_audio_tool");
export const realtimeStop = () => invoke<Record<string, unknown>>("realtime_stop");
export const realtimeStatus = () => invoke<RealtimeStatus>("realtime_status");

// ---------------------------------------------------------------------------
// TTS
// ---------------------------------------------------------------------------
export const getTtsVoices = (refresh = false) =>
  invoke<TtsVoicesResponse>("get_tts_voices", { refresh });
export interface TtsDraftPayload {
  id?: string | null;
  text: string;
  language?: string | null;
  engine?: string | null;
  voice?: string | null;
  rate?: number | null;
  pitch?: number | null;
  characterId?: string | null;
  modelId?: string | null;
  params?: Record<string, unknown> | null;
}
export const ttsAutosave = (draft: TtsDraftPayload) => invoke<TtsItem>("tts_autosave", { draft });
export interface TtsGeneratePayload {
  id?: string | null;
  text: string;
  language: string;
  engine: string;
  voice: string;
  rate: number;
  pitch: number;
  characterId?: string | null;
  modelId?: string | null;
  rvcPitch: number;
  rvcIndexRate: number;
  rvcProtect: number;
  format: string;
}
export const ttsGenerate = (input: TtsGeneratePayload) => invoke<TtsItem>("tts_generate", { input });
export const listTtsItems = () => invoke<TtsItem[]>("list_tts_items");
export const deleteTtsItem = (id: string, deleteFiles: boolean) => invoke<void>("delete_tts_item", { id, deleteFiles });

// ---------------------------------------------------------------------------
// Grabaciones e historial
// ---------------------------------------------------------------------------
export const listRecordings = () => invoke<Recording[]>("list_recordings");
export const renameRecording = (id: string, title: string) => invoke<Recording>("rename_recording", { id, title });
export const deleteRecording = (id: string, deleteFile: boolean) => invoke<void>("delete_recording", { id, deleteFile });
export const listActivityLog = (limit?: number, category?: string, level?: string) =>
  invoke<Activity[]>("list_activity_log", { limit: limit ?? null, category: category ?? null, level: level ?? null });
export const clearActivityLog = () => invoke<void>("clear_activity_log");

// ---------------------------------------------------------------------------
// Administracion local y activacion temporal offline
// ---------------------------------------------------------------------------
export const getActivationStatus = () => invoke<ActivationStatus>("get_activation_status");
export const adminSetup = (username: string, password: string) =>
  invoke<AdminAuthResponse>("admin_setup", { username, password });
export const adminLogin = (username: string, password: string) =>
  invoke<AdminAuthResponse>("admin_login", { username, password });
export const adminLogout = (token: string) => invoke<{ ok: boolean }>("admin_logout", { token });
export const adminValidate = (token: string) => invoke<boolean>("admin_validate", { token });
export const adminChangePassword = (token: string, currentPassword: string, newPassword: string) =>
  invoke<{ ok: boolean; status: ActivationStatus }>("admin_change_password", { token, currentPassword, newPassword });
export const adminActivate = (token: string, days: number) => invoke<ActivationStatus>("admin_activate", { token, days });
export const adminDeactivate = (token: string) => invoke<ActivationStatus>("admin_deactivate", { token });
export const adminProcesses = (token: string) => invoke<ProcessRecord[]>("admin_processes", { token });

export function errorMessage(err: unknown): string {
  if (typeof err === "string") return err;
  if (err && typeof err === "object" && "message" in err) return String((err as { message: unknown }).message);
  return String(err);
}
