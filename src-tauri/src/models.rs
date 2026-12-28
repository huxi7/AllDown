// [INPUT]: 依赖 serde 的跨进程序列化与 async_trait 的异步接口。
// [OUTPUT]: 提供目录导航判定、持久任务和临时媒体来源 Delivery。
// [POS]: 应用边界。队列保存输出质量，目录保存体积、画质与受限档位。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    pub retry_after_secs: Option<u64>,
}

impl AppError {
    pub fn new(code: &str, message: impl Into<String>, retryable: bool) -> Self {
        Self {
            code: code.to_ascii_lowercase(),
            message: message.into(),
            retryable,
            retry_after_secs: None,
        }
    }
}
impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for AppError {}
pub type AppResult<T> = Result<T, AppError>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OutputMode {
    Video,
    Audio,
    Original,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OutputSpec {
    pub mode: OutputMode,
    pub directory: String,
    pub quality: String,
    pub audio_format: String,
    #[serde(default = "original_audio_quality")]
    pub audio_quality: String,
}

fn original_audio_quality() -> String {
    "original".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResolvedItem {
    pub platform: String,
    pub shop_id: Option<String>,
    pub resource_id: String,
    pub title: String,
    pub chapter: Option<String>,
    pub position: u32,
    pub source_url: String,
    pub kind: String,
    pub available: bool,
    pub unavailable_reason: Option<String>,
    pub duration_seconds: Option<f64>,
    #[serde(default)]
    pub estimated_size_bytes: Option<u64>,
    #[serde(default)]
    pub audio_bitrate_kbps: Option<f64>,
    #[serde(default)]
    pub video_sizes: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub video_heights: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locked_formats: Vec<String>,
}

pub fn is_navigation(kind: &str) -> bool {
    matches!(kind, "collection" | "post")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveRequest {
    pub url: String,
    pub session_ref: Option<String>,
    pub request_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogResult {
    pub request_id: String,
    pub title: String,
    pub items: Vec<ResolvedItem>,
    pub completeness: String,
    pub reasons: Vec<String>,
    pub parent_url: Option<String>,
    pub parent_title: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Queued,
    Resolving,
    Downloading,
    Processing,
    Paused,
    WaitingLogin,
    RetryWait,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskRecord {
    pub id: String,
    pub item: ResolvedItem,
    pub output: OutputSpec,
    pub state: TaskState,
    pub attempt_id: String,
    pub attempts: u32,
    pub event_sequence: u64,
    pub progress: Option<f64>,
    pub speed_bytes_per_sec: Option<f64>,
    pub eta_seconds: Option<f64>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub error: Option<AppError>,
    pub next_retry_at: Option<i64>,
    pub temp_dir: String,
    pub final_path: Option<String>,
    pub resume_note: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskEvent {
    pub task_id: String,
    pub attempt_id: String,
    pub sequence: u64,
    pub task: TaskRecord,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub output_directory: String,
    pub auto_concurrency: bool,
    pub max_concurrency: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchedulerStatus {
    pub active_tasks: u32,
    pub target_concurrency: u32,
    pub fragment_concurrency: u32,
    pub processing_tasks: u32,
    pub reason: String,
    pub throughput_bytes_per_sec: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueSnapshot {
    pub tasks: Vec<TaskRecord>,
    pub settings: Settings,
    pub scheduler: SchedulerStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolStatus {
    pub name: String,
    pub available: bool,
    pub version: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserStatus {
    pub installed: bool,
    pub running: bool,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct MediaSource {
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub is_live: bool,
}

/// 仅存在于一次执行中。签名 URL、Cookie 与会话目录不进入 TaskRecord。
pub enum Delivery {
    Page(MediaSource),
    Tracks(serde_json::Value),
    Original(OriginalSource),
}

pub enum OriginalSource {
    Web {
        urls: Vec<String>,
        headers: BTreeMap<String, String>,
    },
    Text(String),
}

#[async_trait::async_trait]
pub trait MediaResolver: Send + Sync {
    async fn resolve_media(&self, item: &ResolvedItem, output: &OutputSpec) -> AppResult<Delivery>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_outputs_and_catalogs_load_without_new_estimate_fields() {
        let output: OutputSpec = serde_json::from_value(serde_json::json!({
            "mode":"audio", "directory":"/tmp", "quality":"best", "audio_format":"mp3"
        }))
        .unwrap();
        assert_eq!(output.audio_quality, "original");
        let item: ResolvedItem = serde_json::from_value(serde_json::json!({
            "platform":"generic", "shop_id":null, "resource_id":"1", "title":"Lesson",
            "chapter":null, "position":1, "source_url":"https://example.com/lesson.mp4",
            "kind":"video", "available":true, "unavailable_reason":null, "duration_seconds":60
        }))
        .unwrap();
        assert_eq!(item.estimated_size_bytes, None);
        assert_eq!(item.audio_bitrate_kbps, None);
        assert!(item.video_sizes.is_empty());
        assert!(item.video_heights.is_empty());
        assert!(item.locked_formats.is_empty());
    }
}
