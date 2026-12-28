// Tipos compartidos con el backend Rust (serde camelCase).
export type PageId =
  | "home"
  | "training"
  | "library"
  | "realtime"
  | "convert"
  | "tts"
  | "recordings"
  | "history"
  | "sync"
  | "settings";

export interface RealtimeSettings {
  inputDevice: string;
  outputDevice: string;
  modelId: string;
  pitch: number;
  indexRate: number;
  protect: number;
  rmsMixRate: number;
  volume: number;
  blockMs: number;
  crossfadeMs: number;
  extraMs: number;
  monitor: boolean;
  monitorGain: number;
}

export interface TtsDefaults {
  engine: string;
  voice: string;
  language: string;
  rate: number;
}

export interface SyncConfig {
  enabled: boolean;
  autoSync: boolean;
  owner: string;
  repo: string;
  branch: string;
  include: string[];
  largeFileThresholdMb: number;
  releaseTag: string;
}

export interface TrainingDefaults {
  characterName: string;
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

export interface Settings {
  storageRoot: string;
  language: string;
  theme: string;
  engineMode: string;
  realtime: RealtimeSettings;
  tts: TtsDefaults;
  training: TrainingDefaults;
  sync: SyncConfig;
}

export interface AudioDevice {
  id: string;
  name: string;
  isInput: boolean;
  isDefault: boolean;
  channels: number;
  sampleRate: number;
  isVirtual: boolean;
  host: string;
}

export interface SystemStatus {
  appVersion: string;
  osName: string;
  osVersion: string;
  arch: string;
  cpuName: string;
  cpuCores: number;
  cpuUsage: number;
  ramTotalMb: number;
  ramUsedMb: number;
  gpus: Array<{
    name: string;
    type: string;
    memoryTotalMb?: number | null;
    memoryUsedMb?: number | null;
    utilization?: number | null;
    driver?: string;
  }>;
  engine: {
    probe: EngineProbe;
    engineDir: string;
    rvcDir: string;
    python: string;
    ffmpeg: string | null;
  };
  engineReady: boolean;
  storageRoot: string;
  counts: {
    characters: number;
    models: number;
    recordings: number;
    ttsItems: number;
    datasets: number;
    trainingRunning: number;
    [key: string]: number;
  };
  webview2: boolean;
  ffmpegPath: string | null;
}

export interface EngineProbe {
  ok: boolean | null;
  probing?: boolean;
  message?: string;
  error?: string;
  python?: string;
  torch?: string;
  cudaAvailable?: boolean;
  cuda_available?: boolean;
  cudaDevices?: Array<{ index: number; name: string; memory_mb: number }>;
  cuda_devices?: Array<{ index: number; name: string; memory_mb: number }>;
  directml_available?: boolean;
  directmlAvailable?: boolean;
  directml_device_name?: string;
  directml_error?: string;
  inference_device?: string;
  inference_precision?: string;
  ffmpeg?: string | null;
  ffprobe?: string | null;
  assets?: Record<string, boolean>;
  missing_assets?: string[];
  engine_dir?: string;
  rvc_present?: boolean;
  probe_stderr_tail?: string;
}

export interface Model {
  id: string;
  characterId: string | null;
  name: string;
  version: string;
  architecture: string;
  sampleRate: number;
  f0: boolean;
  filePath: string;
  indexPath: string | null;
  sha256: string | null;
  indexSha256: string | null;
  sizeBytes: number;
  indexSizeBytes: number;
  engineVersion: string | null;
  trainingParams: Record<string, unknown>;
  datasetInfo: Record<string, unknown>;
  info: string;
  speakerCount: number;
  source: string;
  status: string;
  notes: string;
  createdAt: string;
  updatedAt: string;
  characterName: string | null;
  filesOk: boolean;
}

export interface Character {
  id: string;
  name: string;
  description: string;
  avatarPath: string | null;
  tags: string[];
  activeModelId: string | null;
  status: string;
  createdAt: string;
  updatedAt: string;
  activeModel: Model | null;
  modelsCount: number;
  models: Model[];
}

export interface Dataset {
  id: string;
  name: string;
  folderPath: string;
  audioCount: number;
  totalDuration: number;
  sampleRate: number;
  rejected: Array<{ file: string; reason: string }>;
  consent: boolean;
  createdAt: string;
  status: string;
}

export interface TrainingJob {
  id: string;
  characterId: string | null;
  datasetId: string | null;
  name: string;
  expName: string;
  params: Record<string, unknown>;
  status: string;
  stage: string;
  currentEpoch: number;
  totalEpochs: number;
  progress: number;
  losses: Record<string, number>;
  etaSeconds: number | null;
  elapsedSeconds: number;
  message: string;
  logPath: string | null;
  modelId: string | null;
  error: string | null;
  createdAt: string;
  updatedAt: string;
  startedAt: string | null;
  finishedAt: string | null;
}

export interface Recording {
  id: string;
  title: string;
  filePath: string;
  duration: number;
  sampleRate: number;
  source: string;
  characterId: string | null;
  modelId: string | null;
  characterName: string | null;
  aiGenerated: boolean;
  sizeBytes: number;
  tags: string[];
  createdAt: string;
  exists: boolean;
}

export interface TtsItem {
  id: string;
  text: string;
  language: string;
  engine: string;
  voice: string;
  rate: number;
  pitch: number;
  characterId: string | null;
  modelId: string | null;
  characterName: string | null;
  rawAudioPath: string | null;
  outputPath: string | null;
  params: Record<string, unknown>;
  duration: number;
  status: string;
  error: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface TtsVoice {
  id: string;
  name: string;
  engine: string;
  language: string;
  culture: string;
  gender: string;
  description: string;
  available: boolean;
}

export interface TtsEngineInfo {
  id: string;
  name: string;
  available: boolean;
  voices: number;
  description: string;
}

export interface TtsVoicesResponse {
  voices: TtsVoice[];
  engines: TtsEngineInfo[];
}

export interface Activity {
  id: number;
  category: string;
  action: string;
  detail: string;
  level: string;
  createdAt: string;
}

export interface SyncJob {
  id: number;
  entityType: string;
  entityId: string;
  category: string;
  action: string;
  localPath: string;
  remotePath: string;
  sha256: string;
  sizeBytes: number;
  status: string;
  attempts: number;
  lastError: string | null;
  nextAttemptAt: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface SyncHistory {
  id: number;
  queueId: number | null;
  action: string;
  status: string;
  detail: string;
  createdAt: string;
  durationMs: number;
}

export interface SyncConnection {
  ok?: boolean;
  login?: string;
  repo?: string;
  private?: boolean;
  branch?: string;
  branchExists?: boolean;
  canPush?: boolean;
  scopes?: string;
  message?: string;
  checkedAt?: string;
}

export interface SyncState {
  config: SyncConfig;
  hasToken: boolean;
  tokenSource: string | null;
  counts: Record<string, number>;
  jobs: SyncJob[];
  history: SyncHistory[];
  activity: Activity[];
  runtime: {
    processing: boolean;
    message: string;
    lastError: string | null;
    lastSuccessAt: string | null;
    connection: SyncConnection | null;
    updatedAt: string | null;
  };
}

export interface Waveform {
  peaks: number[];
  duration: number;
  sampleRate: number;
  channels: number;
}

export interface AudioInfo {
  path: string;
  duration: number;
  sampleRate: number;
  channels: number;
  format: string;
  sizeBytes: number;
}

export interface ConversionParams {
  pitch: number;
  indexRate: number;
  protect: number;
  rmsMixRate: number;
}

export interface ConversionResult {
  inputPath: string;
  outputPath: string | null;
  format: string;
  status: "completed" | "failed";
  error: string | null;
  duration: number;
  elapsedMs: number;
  recordingId: string | null;
}

export interface ConversionBatch {
  batchId: string;
  completed: number;
  failed: number;
  total: number;
  results: ConversionResult[];
}

export interface RealtimeInfo {
  active: boolean;
  inputDevice: string;
  outputDevice: string;
  inputSampleRate: number;
  outputSampleRate: number;
  targetSampleRate: number;
  blockMs: number;
  blockMsEffective: number;
  blockFrame16k: number;
  latencyHintMs: number;
  engineDevice: string;
  monitor: boolean;
  record: boolean;
  recordingPath: string | null;
  modelId: string;
  modelName: string;
  characterId: string | null;
  startedAt: string;
  logPath: string;
}

export interface RealtimeStats {
  inputRms: number;
  outputRms: number;
  latencyMs: number;
  inferMs: number;
  underruns: number;
  overruns: number;
  dropped: number;
  frames: number;
  elapsedSeconds: number;
}

export interface RealtimeStatus {
  active: boolean;
  info?: RealtimeInfo;
  stats?: RealtimeStats;
  lastSummary?: Record<string, unknown> | null;
}

export interface RealtimeParams {
  inputDevice: string;
  outputDevice: string;
  modelId: string;
  pitch: number;
  indexRate: number;
  protect: number;
  rmsMixRate: number;
  volume: number;
  blockMs: number;
  crossfadeMs: number;
  extraMs: number;
  monitor: boolean;
  record: boolean;
}

export interface ModelIntegrity {
  ok: boolean;
  modelId: string;
  fileOk: boolean;
  shaOk: boolean;
  sizeOk: boolean;
  indexOk: boolean;
  expectedSha256: string | null;
  actualSha256: string | null;
  message: string;
  checkedAt: string;
}
