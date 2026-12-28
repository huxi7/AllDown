/**
 * [INPUT]: 对应 Rust models.rs 的 IPC 序列化契约。
 * [OUTPUT]: 导出解析、画质与权限、输出选择、队列、设置、网站登录与错误类型。
 * [POS]: 前端唯一业务类型入口，状态由 Rust 快照提供。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
export type OutputMode = 'video' | 'audio' | 'original';
export interface AppError { code: string; message: string; retryable: boolean; retry_after_secs: number | null }
export interface OutputSpec { mode: OutputMode; directory: string; quality: string; audio_format: string; audio_quality: string }
export interface ResolvedItem {
  platform: string; shop_id: string | null; resource_id: string; title: string;
  chapter: string | null; position: number; source_url: string; kind: string;
  available: boolean; unavailable_reason: string | null; duration_seconds: number | null;
  estimated_size_bytes?: number | null; audio_bitrate_kbps?: number | null; video_sizes?: Record<string, number>;
  video_heights?: Record<string, number>; locked_formats?: string[];
}
export interface ResolveRequest { url: string; session_ref: string | null; request_id: string }
export interface CatalogResult { request_id: string; title: string; items: ResolvedItem[]; completeness: 'complete' | 'partial' | 'unknown'; reasons: string[]; parent_url?: string | null; parent_title?: string | null }
export type TaskState = 'queued' | 'resolving' | 'downloading' | 'processing' | 'paused' | 'waiting_login' | 'retry_wait' | 'completed' | 'failed' | 'cancelled';
export interface TaskRecord {
  id: string; item: ResolvedItem; output: OutputSpec; state: TaskState;
  attempt_id: string; attempts: number; event_sequence: number; progress: number | null;
  speed_bytes_per_sec: number | null; eta_seconds: number | null; downloaded_bytes: number;
  total_bytes: number | null; error: AppError | null; next_retry_at: number | null;
  temp_dir: string; final_path: string | null; resume_note: string | null;
  created_at: number; updated_at: number;
}
export interface TaskEvent { task_id: string; attempt_id: string; sequence: number; task: TaskRecord }
export interface Settings { output_directory: string; auto_concurrency: boolean; max_concurrency: number }
export interface SchedulerStatus {
  active_tasks: number; target_concurrency: number; fragment_concurrency: number;
  processing_tasks: number; reason: string; throughput_bytes_per_sec: number;
}
export interface QueueSnapshot { tasks: TaskRecord[]; settings: Settings; scheduler: SchedulerStatus }
export interface ToolStatus { name: string; available: boolean; version: string | null; message: string | null }
export interface BrowserStatus { installed: boolean; running: boolean; message: string }
