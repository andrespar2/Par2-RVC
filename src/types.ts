// Tipos compartidos con el backend Rust (serde camelCase).
export type PageId =
  | "home"
  | "training"
  | "library"
  | "realtime"
  | "convert"
  | "separation"
  | "denoise"
  | "tts"
  | "recordings"
  | "history"
  | "settings";

export interface AudioToolMode {
  id: string;
  label: string;
  description: string;
  stems: string[];
}

export interface AudioToolModel {
  id: string;
  name: string;
  description: string;
  sources: string[];
  available: boolean;
  reason: string;
  modes: AudioToolMode[];
  sizeBytes: number;
  license: string;
}

export interface AudioToolQuality {
  id: string;
  label: string;
  description: string;
}

export interface AudioToolMethod {
  id: string;
  label: string;
  description: string;
}

export interface AudioToolsInfo {
  separation: {
    available: boolean;
    engine: string;
    version: string;
    license: string;
    device: string;
    reason: string;
    models: AudioToolModel[];
    qualities: AudioToolQuality[];
    formats: string[];
    defaultOutputDir: string;
    atomicFiles?: Record<string, string>;
  };
  denoise: {
    available: boolean;
    engine: string;
    version: string;
    license: string;
    method: string;
    methods: AudioToolMethod[];
    reason: string;
    maxIntensity: number;
    defaultIntensity: number;
    formats: string[];
    defaultOutputDir: string;
  };
  busy: boolean;
  activeJob: null | {
    jobId: string;
    tool: string;
    input: string;
    startedAt: string;
    elapsedSeconds: number;
    pid?: number | null;
  };
  sharedResourcePolicy: string;
}

export interface AudioProgressEvent {
  type: "progress";
  jobId: string;
  tool: "separate" | "denoise";
  stage: string;
  percent: number;
  message: string;
  processed_seconds?: number;
  total_seconds?: number;
  block?: number;
  total_blocks?: number;
}

export interface SeparationInput {
  input: string;
  outputDir?: string | null;
  model: string;
  mode: string;
  quality?: string;
  format?: string;
}

export interface SeparationFile {
  stem: string;
  label: string;
  path: string;
  size: number;
  duration: number;
  recordingId?: string | null;
}

export interface SeparationResult {
  type: "result";
  jobId?: string;
  tool: "separate";
  engine: string;
  engineVersion: string;
  model: string;
  mode: string;
  quality: string;
  format: string;
  input: string;
  outputDir: string;
  sampleRate: number;
  duration: number;
  elapsedSeconds: number;
  files: SeparationFile[];
}

export interface DenoiseInput {
  input: string;
  outputDir?: string | null;
  intensity?: number;
  method?: string;
  format?: string;
}

export interface DenoiseResult {
  type: "result";
  jobId?: string;
  tool: "denoise";
  engine: string;
  engineVersion: string;
  method: string;
  model: string;
  input: string;
  outputPath: string;
  outputDir: string;
  format: string;
  intensity: number;
  duration: number;
  sampleRate: number;
  channels: number;
  elapsedSeconds: number;
  size: number;
  recordingId?: string | null;
}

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
  autoConfig: boolean;
  vadEnabled: boolean;
  pitchAuto: boolean;
  f0Method: string;
}

export interface TtsDefaults {
  engine: string;
  voice: string;
  language: string;
  rate: number;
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

export interface TrainingPhase {
  id: string;
  label: string;
  status: "pending" | "running" | "done" | "error" | "cancelled" | string;
  progress: number;
  detail?: string;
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
  phases: TrainingPhase[];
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
  /** ready | not_installed | no_voices | incomplete | error */
  status?: string;
  statusLabel?: string;
  reason?: string;
}

export interface TtsVoicesResponse {
  voices: TtsVoice[];
  engines: TtsEngineInfo[];
  sapiStatus?: string;
  piperStatus?: string;
  refreshed?: boolean;
}

export interface Activity {
  id: number;
  category: string;
  action: string;
  detail: string;
  level: string;
  createdAt: string;
}

export interface ActivationStatus {
  state: "unactivated" | "active" | "expired" | "inactive" | "corrupt" | "clock_rollback" | string;
  usable: boolean;
  message: string;
  activatedAt: string | null;
  expiresAt: string | null;
  durationDays: number | null;
  remainingSeconds: number;
  remainingText: string;
  maxSeenAt: string | null;
  adminInitialized: boolean;
  serverTime: string;
}

export interface ProcessRecord {
  id: string;
  name: string;
  purpose: string;
  state: string;
  pid: number | null;
  startedAt: string;
  finishedAt: string | null;
  exitCode: number | null;
  error: string | null;
}

export interface AdminAuthResponse {
  token: string;
  status: ActivationStatus;
  processes: ProcessRecord[];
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

export interface RealtimeAutoConfig {
  enabled: boolean;
  device_kind?: string;
  block_ms: number;
  extra_ms: number;
  crossfade_ms: number;
  changes: number;
  stable: boolean;
  hardware_insufficient: boolean;
  reason: string;
}

export interface RealtimePitchInfo {
  enabled: boolean;
  manual_pitch: number;
  applied_semitones: number;
  recommended_semitones: number | null;
  last_median_f0_hz: number | null;
  locked: boolean;
  voiced_ms?: number;
  threshold_hz?: number;
  reason: string;
}

export interface RealtimeWorkerStats {
  type?: string;
  frames?: number;
  blocks?: number;
  silence_skipped?: number;
  infer_ms?: number;
  avg_infer_ms?: number;
  p50_infer_ms?: number;
  p95_infer_ms?: number;
  process_ms?: number;
  avg_process_ms?: number;
  realtime_factor?: number;
  avg_realtime_factor?: number;
  p50_realtime_factor?: number;
  p95_realtime_factor?: number;
  block_ms_effective?: number;
  breakdown_avg_ms?: Record<string, number>;
  breakdown_last_ms?: Record<string, number>;
  config?: Record<string, unknown>;
  f0_last_median_hz?: number | null;
  auto_config?: RealtimeAutoConfig;
  pitch?: RealtimePitchInfo;
  pitch_used?: number;
  f0_method?: string;
  f0_methods_available?: string[];
  seq_duplicates_ignored?: number;
  device?: string;
  device_kind?: string;
  [key: string]: unknown;
}

export interface RealtimeConfigSnapshot {
  kind?: string;
  block_ms?: number;
  block_ms_effective?: number;
  block_frame_16k?: number;
  extra_ms?: number;
  crossfade_ms?: number;
  reason?: string;
  auto_config?: RealtimeAutoConfig;
  pitch?: RealtimePitchInfo;
  pitch_used?: number;
  f0_method?: string;
  [key: string]: unknown;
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
  extraMs?: number;
  crossfadeMs?: number;
  latencyHintMs: number;
  autoConfig?: RealtimeAutoConfig;
  config?: RealtimeConfigSnapshot;
  pitch?: RealtimePitchInfo;
  pitchAuto?: boolean;
  vadEnabled?: boolean;
  f0Method?: string;
  f0MethodsAvailable?: string[];
  workerVersion?: string;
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
  latencyPeakMs?: number;
  processingMs?: number;
  queuedMs?: number;
  playbackBufferMs?: number;
  inferMs: number;
  underruns: number;
  overruns: number;
  dropped: number;
  droppedInput?: number;
  droppedPlayback?: number;
  duplicates?: number;
  frames: number;
  blocksSent?: number;
  elapsedSeconds: number;
  worker?: RealtimeWorkerStats;
  config?: RealtimeConfigSnapshot;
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
  autoConfig: boolean;
  vadEnabled: boolean;
  pitchAuto: boolean;
  f0Method: string;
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
