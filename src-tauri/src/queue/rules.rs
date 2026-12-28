// [INPUT]: 依赖 models 的任务契约、engine 的进度与成品凭据、队列的序号刷新。
// [OUTPUT]: 提供逐项输出、登录分流、用户动作、进度、成品状态、身份键与退避。
// [POS]: 队列的纯规则层，不持锁、不落盘。mod.rs 的命令、调度与恢复经由它判定迁移与身份。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use super::{adaptive::MAX_TASKS, bump, running};
use crate::{engine, models::*};
use uuid::Uuid;

// 正常提交与中断恢复共用成品凭据，传输流量只在完成前展示。
pub(super) fn mark_completed(task: &mut TaskRecord, prepared: &engine::files::PreparedOutput) {
    task.state = TaskState::Completed;
    task.progress = Some(1.0);
    task.error = None;
    task.next_retry_at = None;
    task.downloaded_bytes = prepared.bytes;
    task.total_bytes = Some(prepared.bytes);
    let extension = prepared.extension.to_uppercase();
    task.resume_note = Some(if task.output.mode == OutputMode::Original {
        format!("已保存 {extension} 文件")
    } else {
        format!("已验证 {extension} 成品的轨道与时长")
    });
}

pub(super) fn merge_progress(task: &mut TaskRecord, progress: engine::Progress) {
    task.state = progress.state;
    task.downloaded_bytes = progress.downloaded_bytes;
    task.total_bytes = progress.total_bytes;
    task.progress = progress
        .total_bytes
        .filter(|total| *total > 0)
        .map(|total| (progress.downloaded_bytes as f64 / total as f64).clamp(0.0, 1.0));
    task.speed_bytes_per_sec = progress.speed;
    task.eta_seconds = progress.eta;
    if progress.resume_note.is_some() {
        task.resume_note = progress.resume_note;
    }
    bump(task);
}
// 用户动作的唯一状态迁移表。调用方负责持久化与取消活跃执行。
pub(super) fn transition(task: &mut TaskRecord, action: &str) -> AppResult<()> {
    match action {
        "pause"
            if running(&task.state)
                || matches!(
                    task.state,
                    TaskState::Queued | TaskState::RetryWait | TaskState::WaitingLogin
                ) =>
        {
            task.state = TaskState::Paused;
            task.resume_note = Some("已保留下载材料，继续时重新解析并尝试续传".into());
        }
        // 用户主动继续或重试都重置自动重试预算，暂停次数不消耗来源失败配额。
        "resume" if matches!(task.state, TaskState::Paused | TaskState::WaitingLogin) => {
            task.state = TaskState::Queued;
            task.error = None;
            task.next_retry_at = None;
            task.attempts = 0;
            task.attempt_id = Uuid::new_v4().to_string();
        }
        "retry" if matches!(task.state, TaskState::Failed | TaskState::Cancelled) => {
            task.state = TaskState::Queued;
            task.error = None;
            task.next_retry_at = None;
            task.attempts = 0;
            task.attempt_id = Uuid::new_v4().to_string();
        }
        "cancel" if !matches!(task.state, TaskState::Completed | TaskState::Cancelled) => {
            task.state = TaskState::Cancelled;
            task.next_retry_at = None;
            task.error = None;
        }
        _ => {
            return Err(AppError::new(
                "invalid_transition",
                "当前任务状态不支持此操作",
                false,
            ))
        }
    }
    task.speed_bytes_per_sec = None;
    task.eta_seconds = None;
    bump(task);
    Ok(())
}
pub(super) fn origin(item: &ResolvedItem) -> String {
    format!(
        "{}:{}",
        item.platform,
        item.shop_id
            .clone()
            .unwrap_or_else(|| url::Url::parse(&item.source_url)
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned))
                .unwrap_or_default())
    )
}
// 下载身份：平台、店铺、资源标识、模式、目录与该模式真正使用的格式字段。
// 通用来源以去掉片段的规范 URL 为资源标识，兼容旧版哈希 resource_id。
pub(super) type ResourceKey = (String, Option<String>, Option<String>, String, String);
pub(super) fn resource_key(item: &ResolvedItem, output: &OutputSpec) -> ResourceKey {
    let identity = if item.platform == "generic" {
        url::Url::parse(&item.source_url).ok().map(|mut url| {
            url.set_fragment(None);
            String::from(url)
        })
    } else {
        Some(item.resource_id.clone())
    };
    let format = match output.mode {
        OutputMode::Original => "original".into(),
        OutputMode::Video => format!("video:{}", output.quality),
        OutputMode::Audio => format!("audio:{}:{}", output.audio_format, output.audio_quality),
    };
    (
        item.platform.clone(),
        item.shop_id.clone(),
        identity,
        output.directory.clone(),
        format,
    )
}
pub(super) fn wait_millis(task: &TaskRecord, error: &AppError) -> i64 {
    let backoff = (10u64 * 2u64.pow(task.attempts.min(5))).min(300);
    let delay = backoff.max(error.retry_after_secs.unwrap_or(0));
    let jitter = u64::from(Uuid::new_v4().as_bytes()[0]) % 3;
    delay
        .saturating_add(jitter)
        .saturating_mul(1000)
        .min(i64::MAX as u64) as i64
}
pub(super) fn validate_settings(settings: &Settings) -> AppResult<()> {
    if !(1..=MAX_TASKS).contains(&settings.max_concurrency) {
        return Err(AppError::new(
            "invalid_concurrency",
            "任务并发上限必须在 1 到 8 之间",
            false,
        ));
    }
    validate_directory(&settings.output_directory)
}
pub(super) fn validate_directory(directory: &str) -> AppResult<()> {
    if !std::path::Path::new(directory).is_absolute() || directory.contains('\0') {
        return Err(AppError::new(
            "invalid_directory",
            "请选择有效的绝对保存路径",
            false,
        ));
    }
    Ok(())
}
pub(super) fn validate_output(output: &OutputSpec) -> AppResult<()> {
    validate_directory(&output.directory)?;
    if !["best", "1080", "720", "480"].contains(&output.quality.as_str())
        || !["m4a", "mp3", "original"].contains(&output.audio_format.as_str())
        || !["original", "32", "64", "96", "128", "192", "320"]
            .contains(&output.audio_quality.as_str())
        || (output.mode == OutputMode::Audio
            && output.audio_format == "original"
            && output.audio_quality != "original")
    {
        return Err(AppError::new(
            "invalid_output",
            "输出画质或音频格式无效",
            false,
        ));
    }
    Ok(())
}
pub(super) fn validate_item(item: &ResolvedItem) -> AppResult<()> {
    if !item.available {
        return Err(AppError::new(
            "resource_unavailable",
            item.unavailable_reason
                .clone()
                .unwrap_or_else(|| "选中资源当前不可下载".into()),
            false,
        ));
    }
    if item.resource_id.is_empty() || is_navigation(&item.kind) {
        return Err(AppError::new(
            "invalid_item",
            "请选择目录中的具体媒体",
            false,
        ));
    }
    crate::links::validate_item_url(item)?;
    Ok(())
}

pub(super) fn supports_login(item: &ResolvedItem) -> bool {
    item.platform == "xiaoe"
        || url::Url::parse(&item.source_url)
            .ok()
            .as_ref()
            .and_then(crate::browser::sites::lookup)
            .is_some()
}

pub(super) fn output_for(item: &ResolvedItem, requested: &OutputSpec) -> AppResult<OutputSpec> {
    let mut output = requested.clone();
    if item.platform == "telegram" || matches!(item.kind.as_str(), "image" | "animation" | "text") {
        output.mode = OutputMode::Original;
        output.quality = "best".into();
        output.audio_quality = "original".into();
        output.audio_format = "original".into();
    } else if output.mode == OutputMode::Original {
        return Err(AppError::new(
            "invalid_output",
            "请为音视频选择输出格式",
            false,
        ));
    } else if item.kind == "audio" && output.mode == OutputMode::Video {
        output.mode = OutputMode::Audio;
        output.audio_format = "original".into();
        output.audio_quality = "original".into();
    }
    Ok(output)
}

pub(super) fn platform_login_error() -> AppError {
    AppError::new(
        "platform_login_required",
        "该平台需要登录，当前版本尚未提供该平台的登录导入，请使用公开可访问的资源",
        false,
    )
}
