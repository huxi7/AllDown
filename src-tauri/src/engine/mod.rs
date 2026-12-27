// [INPUT]: 接收稳定任务、临时媒体描述、工具路径、取消信号与队列分配的分片并发。
// [OUTPUT]: 提供 execute、restore_prepared 与体积估计；返回已验证成品，持续报告合并进度。
// [POS]: 原件交由 original 保存。音视频各轨复用元数据。队列提交成品。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

pub mod export;
pub mod files;
pub(crate) mod original;
pub mod process;
pub mod progress;
pub mod supervise;

use crate::{
    models::{
        AppError, AppResult, Delivery, MediaSource, OutputMode, OutputSpec, TaskRecord, TaskState,
    },
    tools::{Tools, FORMAT_SORT_ARGS},
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
use tokio::sync::{mpsc, Semaphore};
use tokio_util::sync::CancellationToken;

/// 工具双管道持续无输出的上限。进度每 0.5 秒输出，重试也会输出，5 分钟静默即视为卡死。
const IDLE_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone)]
pub struct Progress {
    pub state: TaskState,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed: Option<f64>,
    pub eta: Option<f64>,
    pub resume_note: Option<String>,
}
impl Progress {
    fn state(state: TaskState) -> Self {
        Self {
            state,
            downloaded_bytes: 0,
            total_bytes: None,
            speed: None,
            eta: None,
            resume_note: None,
        }
    }
}

pub async fn execute(
    task: &TaskRecord,
    delivery: Delivery,
    tools: &Tools,
    cancel: &CancellationToken,
    progress: mpsc::UnboundedSender<Progress>,
    export_slots: Arc<Semaphore>,
    fragments: u32,
) -> AppResult<files::PreparedOutput> {
    process::check_cancel(cancel)?;

    let directory = files::prepare_directory(task)?;
    if let Some(prepared) =
        restore_prepared(task, tools, cancel, &progress, export_slots.clone()).await?
    {
        return Ok(prepared);
    }
    let (source, info) = match delivery {
        Delivery::Original(asset) if task.output.mode == OutputMode::Original => {
            return original::download(task, asset, tools, cancel, progress).await
        }
        Delivery::Original(_) => return Err(original::invalid()),
        _ if task.output.mode == OutputMode::Original => return Err(original::invalid()),
        Delivery::Tracks(info) => (
            MediaSource {
                url: task.item.source_url.clone(),
                headers: Default::default(),
                is_live: false,
            },
            info,
        ),
        Delivery::Page(source) => {
            if source.is_live {
                return Err(live_error());
            }
            let info = extract_page(task, &source, tools, cancel).await?;
            (source, info)
        }
    };
    if info["is_live"].as_bool() == Some(true) || info["live_status"].as_str() == Some("is_live") {
        return Err(live_error());
    }
    let expected_duration = finite(info["duration"].as_f64())
        .filter(|seconds| *seconds > 0.0)
        .or(task.item.duration_seconds);
    let formats = info["requested_formats"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![info.clone()]);
    if formats.is_empty() {
        return Err(AppError::new(
            "format_unavailable",
            "该资源没有可下载媒体轨道",
            false,
        ));
    }
    let tracks = formats
        .iter()
        .map(|format| {
            let id = format["format_id"]
                .as_str()
                .ok_or_else(|| AppError::new("format_unavailable", "媒体格式缺少标识", false))?;
            let digest = resume_fingerprint(&info, format, expected_duration);
            Ok(Track {
                format_id: id.to_string(),
                prefix: format!("track-{}", &digest[..16]),
                media_url: format["url"].as_str().map(str::to_string),
            })
        })
        .collect::<AppResult<Vec<_>>>()?;
    let meter = Arc::new(Mutex::new(progress::Meter::new(
        formats
            .iter()
            .map(|format| estimate_format_size(format, expected_duration))
            .collect(),
    )));
    let mut started = Progress::state(TaskState::Downloading);
    started.total_bytes = lock(&meter).total();
    started.resume_note = Some("保留分片并请求续传，实际续传能力由来源与媒体格式决定".into());
    let _ = progress.send(started);
    // 一次抽取的元数据经标准输入交给各轨进程，各轨不再重新解析来源页。
    let context = TrackContext {
        info_json: Arc::from(serde_json::to_vec(&info).map_err(|_| original::invalid())?),
        directory: directory.as_path(),
        tools,
        source: &source,
        fragments,
        meter: meter.clone(),
        progress: progress.clone(),
    };
    let group = cancel.child_token();
    let downloads = tracks.iter().enumerate().map(|(index, track)| {
        let (context, group) = (&context, group.clone());
        async move {
            let result = download_track(context, index, track, &group).await;
            if result.is_err() {
                // 一轨失败即停止其余轨道，避免为必然失败的任务继续占用带宽。
                group.cancel();
            }
            result
        }
    });
    let results = futures_util::future::join_all(downloads).await;
    process::check_cancel(cancel)?;
    let mut inputs = Vec::with_capacity(results.len());
    let mut failure: Option<AppError> = None;
    for result in results {
        match result {
            Ok(path) => inputs.push(path),
            Err(error) => {
                if failure.as_ref().is_none_or(|kept| kept.code == "cancelled") {
                    failure = Some(error);
                }
            }
        }
    }
    if let Some(error) = failure {
        return Err(error);
    }
    let downloaded = lock(&meter).downloaded();
    let _ = progress.send(Progress {
        state: TaskState::Processing,
        downloaded_bytes: downloaded,
        total_bytes: Some(downloaded),
        speed: None,
        eta: None,
        resume_note: None,
    });
    let _slot = tokio::select! { permit = export_slots.acquire() => permit.map_err(|_| process::cancelled())?, _ = cancel.cancelled() => return Err(process::cancelled()) };
    process::check_cancel(cancel)?;
    export::export(task, &inputs, expected_duration, tools, cancel).await
}

async fn extract_page(
    task: &TaskRecord,
    source: &MediaSource,
    tools: &Tools,
    cancel: &CancellationToken,
) -> AppResult<Value> {
    let mut args = source_args(tools, source);
    args.extend([
        "--skip-download".into(),
        "--dump-single-json".into(),
        "--format".into(),
        format_selector(&task.output),
        "--".into(),
        source.url.clone(),
    ]);
    let metadata = process::run_with(
        &tools.yt_dlp,
        &args,
        cancel,
        process::RunOptions {
            idle_timeout: Some(IDLE_TIMEOUT),
            ..process::RunOptions::default()
        },
    )
    .await?;
    if metadata.code != 0 {
        return Err(command_error(&metadata.stderr, metadata.code, source).await);
    }
    let info: Value = serde_json::from_str(&metadata.stdout).map_err(|_| {
        AppError::new(
            "metadata_invalid",
            "媒体引擎返回了无法读取的格式信息",
            false,
        )
    })?;
    Ok(info)
}

struct Track {
    format_id: String,
    prefix: String,
    media_url: Option<String>,
}
struct TrackContext<'a> {
    info_json: Arc<[u8]>,
    directory: &'a Path,
    tools: &'a Tools,
    source: &'a MediaSource,
    fragments: u32,
    meter: Arc<Mutex<progress::Meter>>,
    progress: mpsc::UnboundedSender<Progress>,
}

async fn download_track(
    context: &TrackContext<'_>,
    index: usize,
    track: &Track,
    cancel: &CancellationToken,
) -> AppResult<PathBuf> {
    let output_template = context.directory.join(format!("{}.%(ext)s", track.prefix));
    let (meter, tx) = (context.meter.clone(), context.progress.clone());
    let on_line: process::LineCallback = Arc::new(move |line| {
        let Some(json) = line.strip_prefix("ALLDOWN_PROGRESS ") else {
            return false;
        };
        if let Ok(value) = serde_json::from_str::<Value>(json) {
            let update = lock(&meter).update(index, &value, Instant::now());
            let _ = tx.send(update);
        }
        true
    });
    let args = download_args(
        context.tools,
        context.source,
        &track.format_id,
        &output_template,
        context.fragments,
    );
    let result = process::run_with(
        &context.tools.yt_dlp,
        &args,
        cancel,
        process::RunOptions {
            on_line: Some(on_line),
            input: Some(context.info_json.clone()),
            idle_timeout: Some(IDLE_TIMEOUT),
        },
    )
    .await?;
    if result.code != 0 {
        let mut failed_source = context.source.clone();
        if let Some(url) = &track.media_url {
            failed_source.url = url.clone();
        }
        return Err(command_error(&result.stderr, result.code, &failed_source).await);
    }
    let path = result
        .stdout
        .lines()
        .filter_map(|line| line.strip_prefix("ALLDOWN_FILE "))
        .filter_map(|json| serde_json::from_str::<String>(json).ok())
        .map(PathBuf::from)
        .next_back()
        .ok_or_else(|| {
            AppError::new(
                "download_missing",
                "下载进程结束，但没有可验证的媒体文件",
                false,
            )
        })?;
    let canonical_directory =
        std::fs::canonicalize(context.directory).map_err(process::io_error)?;
    let canonical_path = std::fs::canonicalize(&path).map_err(process::io_error)?;
    if canonical_path.parent() != Some(canonical_directory.as_path())
        || !path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(&track.prefix))
    {
        return Err(AppError::new(
            "unexpected_output",
            "下载工具返回了任务目录以外的文件",
            false,
        ));
    }
    let bytes = std::fs::metadata(&path).map_err(process::io_error)?.len();
    lock(&context.meter).complete(index, bytes);
    Ok(path)
}

/// 单轨下载参数。基础参数在前，后置的重试策略覆盖基础参数中的同名项。
fn download_args(
    tools: &Tools,
    source: &MediaSource,
    format_id: &str,
    output_template: &Path,
    fragments: u32,
) -> Vec<String> {
    let mut args = tools.ytdlp_args();
    args.extend(
        [
            "--no-colors",
            "--abort-on-unavailable-fragments",
            // 进程内重试从当前偏移续传，比交回队列重新解析更快。
            "--retries",
            "5",
            "--fragment-retries",
            "5",
            "--retry-sleep",
            "http:exp=1:16",
            "--retry-sleep",
            "fragment:exp=1:16",
            "--fixup",
            "never",
            "--continue",
            "--part",
            "--no-overwrites",
            "--hls-prefer-native",
            "--buffer-size",
            "256K",
            "--newline",
            "--progress",
            "--progress-delta",
            "0.5",
            "--progress-template",
            "download:ALLDOWN_PROGRESS %(progress)j",
            "--print",
            "after_move:ALLDOWN_FILE %(filepath)j",
            "--no-simulate",
        ]
        .map(String::from),
    );
    args.extend([
        "--concurrent-fragments".into(),
        fragments.max(1).to_string(),
        "--format".into(),
        format_id.into(),
        "--output".into(),
        output_template.to_string_lossy().into_owned(),
    ]);
    push_headers(&mut args, source);
    // 元数据经标准输入送达，参数中不出现来源地址。
    args.extend(["--load-info-json".into(), "-".into()]);
    args
}

fn lock(meter: &Mutex<progress::Meter>) -> std::sync::MutexGuard<'_, progress::Meter> {
    meter
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub async fn restore_prepared(
    task: &TaskRecord,
    tools: &Tools,
    cancel: &CancellationToken,
    progress: &mpsc::UnboundedSender<Progress>,
    export_slots: Arc<Semaphore>,
) -> AppResult<Option<files::PreparedOutput>> {
    let Some(mut prepared) = files::previous_prepared(task) else {
        return Ok(None);
    };
    process::check_cancel(cancel)?;
    files::prepare_directory(task)?;
    let _ = progress.send(Progress::state(TaskState::Processing));
    let _slot = tokio::select! { permit = export_slots.acquire() => permit.map_err(|_| process::cancelled())?, _ = cancel.cancelled() => return Err(process::cancelled()) };
    if prepared.mode == OutputMode::Original {
        original::validate(task, &prepared, tools, cancel).await?;
        return Ok(Some(prepared));
    }
    export::validate(
        &prepared.path,
        &task.output.mode,
        prepared.expected_duration.or(task.item.duration_seconds),
        tools,
        cancel,
    )
    .await?;
    process::check_cancel(cancel)?;
    prepared.integrity_version = 2;
    files::remember_prepared(task, &prepared)?;
    Ok(Some(prepared))
}

fn resume_fingerprint(info: &Value, format: &Value, duration: Option<f64>) -> String {
    let stable_url = format["url"]
        .as_str()
        .and_then(|value| url::Url::parse(value).ok())
        .map(|mut url| {
            let mut query: Vec<(String, String)> = url
                .query_pairs()
                .filter(|(key, _)| {
                    let key = key.to_ascii_lowercase();
                    ![
                        "expire",
                        "expires",
                        "exp",
                        "sign",
                        "signature",
                        "sig",
                        "lsig",
                        "token",
                        "auth_key",
                        "authkey",
                        "wssecret",
                        "wstime",
                        "policy",
                        "key-pair-id",
                        "ei",
                        "ip",
                        "n",
                        "spc",
                        "ns",
                        "cpn",
                        "pot",
                        "sparams",
                        "lsparams",
                        "mt",
                        "mn",
                        "mm",
                        "ms",
                        "mv",
                        "pl",
                        "initcwndbps",
                        "fexp",
                    ]
                    .contains(&key.as_str())
                        && !key.starts_with("x-amz-")
                })
                .map(|(key, value)| (key.into_owned(), value.into_owned()))
                .collect();
            query.sort();
            url.set_fragment(None);
            url.set_query(None);
            if !query.is_empty() {
                url.query_pairs_mut().extend_pairs(query);
            }
            url.to_string()
        });
    let key = serde_json::json!({
        "version":"strict-fragments-v2", "media_id":info["id"], "extractor":info["extractor_key"],
        "protocol":format["protocol"], "format_id":format["format_id"], "video_codec":format["vcodec"],
        "audio_codec":format["acodec"], "height":format["height"], "width":format["width"],
        "filesize":format["filesize"], "duration":duration, "stable_url":stable_url,
    });
    hex::encode(Sha256::digest(key.to_string().as_bytes()))
}

fn finite(value: Option<f64>) -> Option<f64> {
    value.filter(|value| value.is_finite() && *value >= 0.0)
}

fn live_error() -> AppError {
    AppError::new(
        "live_not_supported",
        "此资源正在直播，请等待回放生成后下载",
        false,
    )
}
fn source_args(tools: &Tools, source: &MediaSource) -> Vec<String> {
    let mut args = tools.ytdlp_args();
    args.extend([
        "--no-playlist".into(),
        "--no-colors".into(),
        "--abort-on-unavailable-fragments".into(),
        "--fragment-retries".into(),
        "3".into(),
        "--extractor-retries".into(),
        "0".into(),
    ]);
    // 与目录体积预估共用排序，保证预估与下载选中同一条轨道。
    args.extend(FORMAT_SORT_ARGS.map(String::from));
    push_headers(&mut args, source);
    args
}
fn push_headers(args: &mut Vec<String>, source: &MediaSource) {
    for (name, value) in &source.headers {
        if !name.contains(['\r', '\n']) && !value.contains(['\r', '\n']) {
            args.extend(["--add-header".into(), format!("{name}:{value}")]);
        }
    }
}
pub(crate) fn format_selector(output: &OutputSpec) -> String {
    if output.mode == OutputMode::Audio {
        return "ba/b".into();
    }
    let filter = if output.quality == "best" {
        String::new()
    } else {
        format!("[height<=?{}]", output.quality)
    };
    format!("bv{filter}+ba/b{filter}")
}

pub(crate) fn estimate_format_size(format: &Value, duration: Option<f64>) -> Option<u64> {
    format["filesize"]
        .as_u64()
        .or_else(|| format["filesize_approx"].as_u64())
        .filter(|size| *size > 0)
        .or_else(|| {
            let seconds = finite(duration).filter(|seconds| *seconds > 0.0)?;
            let bitrate = finite(format["tbr"].as_f64()).filter(|bitrate| *bitrate > 0.0)?;
            Some((seconds * bitrate * 1000.0 / 8.0).ceil() as u64)
        })
}

async fn command_error(stderr: &str, code: i32, source: &MediaSource) -> AppError {
    let mut error = process::classify(stderr, code);
    if error.code != "rate_limited" {
        return error;
    }
    let result = async {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .build()
            .ok()?;
        let mut request = client.head(&source.url);
        for (key, value) in &source.headers {
            request = request.header(key, value);
        }
        let response = request.send().await.ok()?;
        let value = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)?
            .to_str()
            .ok()?;
        retry_after_seconds(value, SystemTime::now())
    }
    .await;
    match result {
        Some(seconds) => {
            error.retry_after_secs = Some(seconds);
            error.message = format!("来源限流，将至少等待 {seconds} 秒后重试");
        }
        None => {
            error.message = "来源限流，未读取到等待时间，将保守等待至少 60 秒后重试".into();
        }
    }
    error
}
fn retry_after_seconds(value: &str, now: SystemTime) -> Option<u64> {
    value.trim().parse::<u64>().ok().or_else(|| {
        httpdate::parse_http_date(value).ok().map(|date| {
            date.duration_since(now)
                .unwrap_or_default()
                .as_secs()
                .saturating_add(1)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn last_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        args.iter()
            .rposition(|arg| arg == flag)
            .and_then(|index| args.get(index + 1))
            .map(String::as_str)
    }
    #[test]
    fn track_download_reuses_metadata_and_never_exposes_source_url() {
        let mut source = MediaSource {
            url: "https://example.test/media?sign=private".into(),
            headers: Default::default(),
            is_live: false,
        };
        source
            .headers
            .insert("Referer".into(), "https://example.test/".into());
        source.headers.insert("X-Bad".into(), "a\r\nb".into());
        let args = download_args(
            &Tools::from_directory(PathBuf::from("/tools")),
            &source,
            "137",
            Path::new("/out/track-abc.%(ext)s"),
            6,
        );
        assert!(!args.iter().any(|arg| arg.contains("private")));
        assert_eq!(&args[args.len() - 2..], ["--load-info-json", "-"]);
        assert_eq!(last_value(&args, "--format"), Some("137"));
        assert_eq!(last_value(&args, "--concurrent-fragments"), Some("6"));
        // 后置重试策略覆盖基础参数中的 --retries 0。
        assert_eq!(last_value(&args, "--retries"), Some("5"));
        assert_eq!(last_value(&args, "--fragment-retries"), Some("5"));
        assert!(args.iter().any(|arg| arg == "fragment:exp=1:16"));
        assert!(args
            .iter()
            .any(|arg| arg == "Referer:https://example.test/"));
        assert!(!args.iter().any(|arg| arg.starts_with("X-Bad")));
        assert!(args.iter().any(|arg| arg == "--part"));
        assert!(args
            .iter()
            .any(|arg| arg == "--abort-on-unavailable-fragments"));
        assert_eq!(
            last_value(
                &download_args(
                    &Tools::from_directory(PathBuf::from("/tools")),
                    &source,
                    "1",
                    Path::new("/o"),
                    0
                ),
                "--concurrent-fragments"
            ),
            Some("1")
        );
    }
    #[test]
    fn format_size_prefers_source_size_then_uses_bitrate_and_duration() {
        assert_eq!(
            estimate_format_size(&serde_json::json!({"filesize":123,"tbr":128}), Some(60.0)),
            Some(123)
        );
        assert_eq!(
            estimate_format_size(&serde_json::json!({"tbr":128}), Some(60.0)),
            Some(960_000)
        );
        assert_eq!(
            estimate_format_size(&serde_json::json!({"tbr":128}), None),
            None
        );
        assert_eq!(
            estimate_format_size(&serde_json::json!({"tbr":128}), Some(f64::NAN)),
            None
        );
    }
    #[test]
    fn resume_identity_preserves_content_keys_but_ignores_signature_rotation() {
        let info = serde_json::json!({"id":"video", "extractor_key":"Youtube"});
        let mut format = serde_json::json!({"format_id":"137", "protocol":"https", "url":"https://cdn.example/videoplayback?id=asset1&itag=137&expire=1&sig=aaa", "filesize":100});
        let first = resume_fingerprint(&info, &format, Some(10.0));
        format["url"] = serde_json::json!(
            "https://cdn.example/videoplayback?sig=bbb&expire=2&itag=137&id=asset1"
        );
        assert_eq!(first, resume_fingerprint(&info, &format, Some(10.0)));
        format["url"] =
            serde_json::json!("https://cdn.example/videoplayback?id=asset2&itag=137&expire=2");
        assert_ne!(first, resume_fingerprint(&info, &format, Some(10.0)));
        assert_ne!(first, resume_fingerprint(&info, &format, Some(11.0)));
    }
    #[test]
    fn hls_never_skips_unavailable_fragments() {
        let args = source_args(
            &Tools::from_directory(PathBuf::from("/tools")),
            &MediaSource {
                url: "https://example.test/media".into(),
                headers: Default::default(),
                is_live: false,
            },
        );
        assert!(args
            .iter()
            .any(|arg| arg == "--abort-on-unavailable-fragments"));
    }
    #[test]
    fn download_selection_matches_catalog_estimate_rules() {
        let source = MediaSource {
            url: "https://example.test/media".into(),
            headers: Default::default(),
            is_live: false,
        };
        let args = source_args(&Tools::from_directory(PathBuf::from("/tools")), &source);
        assert!(args.windows(3).any(|window| window == FORMAT_SORT_ARGS));
        // generic.rs 的体积预估复刻这三种选择式，任一侧改动都必须同步。
        let mut output = OutputSpec {
            mode: OutputMode::Audio,
            directory: "/out".into(),
            quality: "best".into(),
            audio_format: "m4a".into(),
            audio_quality: "original".into(),
        };
        assert_eq!(format_selector(&output), "ba/b");
        output.mode = OutputMode::Video;
        assert_eq!(format_selector(&output), "bv+ba/b");
        output.quality = "720".into();
        assert_eq!(
            format_selector(&output),
            "bv[height<=?720]+ba/b[height<=?720]"
        );
    }
    #[test]
    fn retry_after_accepts_delta_and_http_date() {
        assert_eq!(
            retry_after_seconds("120", SystemTime::UNIX_EPOCH),
            Some(120)
        );
        assert_eq!(
            retry_after_seconds("Thu, 01 Jan 1970 00:01:00 GMT", SystemTime::UNIX_EPOCH),
            Some(61)
        );
        assert_eq!(retry_after_seconds("invalid", SystemTime::UNIX_EPOCH), None);
    }
}
