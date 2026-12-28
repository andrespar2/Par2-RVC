use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct RealtimeSettings {
    pub input_device: String,
    pub output_device: String,
    pub model_id: String,
    pub pitch: i32,
    pub index_rate: f32,
    pub protect: f32,
    pub rms_mix_rate: f32,
    pub volume: f32,
    pub block_ms: u32,
    pub crossfade_ms: u32,
    pub extra_ms: u32,
    pub monitor: bool,
    pub monitor_gain: f32,
}

impl Default for RealtimeSettings {
    fn default() -> Self {
        Self {
            input_device: String::new(),
            output_device: String::new(),
            model_id: String::new(),
            pitch: 0,
            index_rate: 0.5,
            protect: 0.33,
            rms_mix_rate: 1.0,
            volume: 1.0,
            block_ms: 250,
            crossfade_ms: 50,
            extra_ms: 2500,
            monitor: true,
            monitor_gain: 0.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct TtsDefaults {
    pub engine: String,
    pub voice: String,
    pub language: String,
    pub rate: f32,
}

impl Default for TtsDefaults {
    fn default() -> Self {
        Self {
            engine: "sapi".into(),
            voice: String::new(),
            language: "es".into(),
            rate: 1.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncConfig {
    pub enabled: bool,
    pub auto_sync: bool,
    pub owner: String,
    pub repo: String,
    pub branch: String,
    pub include: Vec<String>,
    pub large_file_threshold_mb: u64,
    pub release_tag: String,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_sync: true,
            owner: "andrespar2".into(),
            repo: "Par2-RVC".into(),
            branch: "main".into(),
            include: vec![
                "models".into(),
                "audios".into(),
                "texts".into(),
                "projects".into(),
                "config".into(),
            ],
            large_file_threshold_mb: 20,
            release_tag: "par2rvc-sync-assets".into(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct TrainingDefaults {
    pub character_name: String,
    pub epochs: u32,
    pub batch_size: u32,
    pub sample_rate: u32,
    pub save_every: u32,
    pub keep_latest: bool,
    pub cache_gpu: bool,
    pub device: String,
    pub segment_seconds: f32,
    pub num_workers: u32,
    pub gpu_index: u32,
}

impl Default for TrainingDefaults {
    fn default() -> Self {
        Self {
            character_name: String::new(),
            epochs: 20,
            batch_size: 2,
            sample_rate: 40000,
            save_every: 5,
            keep_latest: true,
            cache_gpu: false,
            device: "auto".into(),
            segment_seconds: 3.7,
            num_workers: 1,
            gpu_index: 0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub storage_root: String,
    pub language: String,
    pub theme: String,
    pub engine_mode: String,
    pub realtime: RealtimeSettings,
    pub tts: TtsDefaults,
    pub training: TrainingDefaults,
    pub sync: SyncConfig,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            storage_root: String::new(),
            language: "es".into(),
            theme: "dark".into(),
            engine_mode: "auto".into(),
            realtime: RealtimeSettings::default(),
            tts: TtsDefaults::default(),
            training: TrainingDefaults::default(),
            sync: SyncConfig::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SystemStatus {
    pub app_version: String,
    pub os_name: String,
    pub os_version: String,
    pub arch: String,
    pub cpu_name: String,
    pub cpu_cores: usize,
    pub cpu_usage: f32,
    pub ram_total_mb: u64,
    pub ram_used_mb: u64,
    pub gpus: Vec<Value>,
    pub engine: Value,
    pub engine_ready: bool,
    pub storage_root: String,
    pub counts: Value,
    pub webview2: bool,
    pub ffmpeg_path: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProgressEvent {
    pub kind: String,
    pub payload: Value,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub character_id: Option<String>,
    pub name: String,
    pub version: String,
    pub architecture: String,
    pub sample_rate: i64,
    pub f0: bool,
    pub file_path: String,
    pub index_path: Option<String>,
    pub sha256: Option<String>,
    pub index_sha256: Option<String>,
    pub size_bytes: i64,
    pub index_size_bytes: i64,
    pub engine_version: Option<String>,
    pub training_params: Value,
    pub dataset_info: Value,
    pub info: String,
    pub speaker_count: i64,
    pub source: String,
    pub status: String,
    pub notes: String,
    pub created_at: String,
    pub updated_at: String,
    pub character_name: Option<String>,
    pub files_ok: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Character {
    pub id: String,
    pub name: String,
    pub description: String,
    pub avatar_path: Option<String>,
    pub tags: Vec<String>,
    pub active_model_id: Option<String>,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
    pub active_model: Option<Model>,
    pub models_count: i64,
    pub models: Vec<Model>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Dataset {
    pub id: String,
    pub name: String,
    pub folder_path: String,
    pub audio_count: i64,
    pub total_duration: f64,
    pub sample_rate: i64,
    pub rejected: Vec<Value>,
    pub consent: bool,
    pub created_at: String,
    pub status: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrainingJob {
    pub id: String,
    pub character_id: Option<String>,
    pub dataset_id: Option<String>,
    pub name: String,
    pub exp_name: String,
    pub params: Value,
    pub status: String,
    pub stage: String,
    pub current_epoch: i64,
    pub total_epochs: i64,
    pub progress: f64,
    pub losses: Value,
    pub eta_seconds: Option<f64>,
    pub elapsed_seconds: f64,
    pub message: String,
    pub log_path: Option<String>,
    pub model_id: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub id: String,
    pub title: String,
    pub file_path: String,
    pub duration: f64,
    pub sample_rate: i64,
    pub source: String,
    pub character_id: Option<String>,
    pub model_id: Option<String>,
    pub character_name: Option<String>,
    pub ai_generated: bool,
    pub size_bytes: i64,
    pub tags: Vec<String>,
    pub created_at: String,
    pub exists: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct TtsItem {
    pub id: String,
    pub text: String,
    pub language: String,
    pub engine: String,
    pub voice: String,
    pub rate: f32,
    pub pitch: f32,
    pub character_id: Option<String>,
    pub model_id: Option<String>,
    pub character_name: Option<String>,
    pub raw_audio_path: Option<String>,
    pub output_path: Option<String>,
    pub params: Value,
    pub duration: f64,
    pub status: String,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub id: i64,
    pub category: String,
    pub action: String,
    pub detail: String,
    pub level: String,
    pub created_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncJob {
    pub id: i64,
    pub entity_type: String,
    pub entity_id: String,
    pub category: String,
    pub action: String,
    pub local_path: String,
    pub remote_path: String,
    pub sha256: String,
    pub size_bytes: i64,
    pub status: String,
    pub attempts: i64,
    pub last_error: Option<String>,
    pub next_attempt_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncHistory {
    pub id: i64,
    pub queue_id: Option<i64>,
    pub action: String,
    pub status: String,
    pub detail: String,
    pub created_at: String,
    pub duration_ms: i64,
}
