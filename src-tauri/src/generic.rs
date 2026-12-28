// [INPUT]: 依赖打包 yt-dlp 与统一进程执行器。
// [OUTPUT]: 将通用媒体转为稳定目录，保留时长、各档高度与体积预估与失败证据。
// [POS]: 通用适配器，逐层核对目录边界并隔离同名来源身份。预估复刻执行期选轨。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
use crate::{engine::process, models::*, resolver::validate_url, tools::Tools};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, time::Duration};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

const CATALOG_LIMIT: usize = 1000;
const CATALOG_TIMEOUT: Duration = Duration::from_secs(120);
// 与 engine 执行期排序一致。formats 因此按下载偏好由差到优排列。
pub(crate) use crate::tools::FORMAT_SORT_ARGS;
// 目录只读元数据。跳过 YouTube HLS 清单，少一次网络往返。
const FAST_CATALOG_ARGS: [&str; 2] = ["--extractor-args", "youtube:skip=hls"];

pub async fn resolve_catalog(tools: &Tools, request: &ResolveRequest) -> AppResult<CatalogResult> {
    tools.validate()?;
    let deadline = Instant::now() + CATALOG_TIMEOUT;
    let mut output = run_catalog(tools, request, true, deadline).await?;
    // 直播与仅 HLS 来源在快速模式下没有格式。回到完整清单，保持原有判定。
    if lacks_formats(&output) {
        output = run_catalog(tools, request, false, deadline).await?;
    }
    catalog_from_output(&output, request)
}

fn catalog_args(tools: &Tools, request: &ResolveRequest, fast: bool) -> Vec<String> {
    let mut args = tools.ytdlp_args();
    args.extend(
        [
            "--dump-single-json",
            "--flat-playlist",
            "--skip-download",
            "--ignore-errors",
            "--playlist-end",
            "1001",
        ]
        .map(str::to_string),
    );
    args.extend(FORMAT_SORT_ARGS.map(str::to_string));
    if fast {
        args.extend(FAST_CATALOG_ARGS.map(str::to_string));
    }
    args.extend(["--".into(), request.url.trim().into()]);
    args
}

async fn run_catalog(
    tools: &Tools,
    request: &ResolveRequest,
    fast: bool,
    deadline: Instant,
) -> AppResult<process::CommandOutput> {
    let args = catalog_args(tools, request, fast);
    let cancel = CancellationToken::new();
    match tokio::time::timeout_at(deadline, process::run(&tools.yt_dlp, &args, &cancel, None)).await
    {
        Ok(result) => result,
        Err(_) => {
            // 丢弃 run 会关闭监督管道，监督器随即结束 yt-dlp 进程组。
            cancel.cancel();
            Err(AppError::new(
                "RESOLVE_TIMEOUT",
                "解析超过两分钟，请检查网络后重试。",
                true,
            ))
        }
    }
}

fn lacks_formats(output: &process::CommandOutput) -> bool {
    output
        .stderr
        .to_ascii_lowercase()
        .contains("no video formats found")
}

fn classify_error(message: &str, code: i32) -> AppError {
    let error = process::classify(message, code);
    if matches!(error.code.as_str(), "login_required" | "session_expired") {
        return AppError::new(
            "PLATFORM_LOGIN_REQUIRED",
            "该来源需要登录，目前没有可用的登录入口。",
            false,
        );
    }
    error
}

fn catalog_from_output(
    output: &process::CommandOutput,
    request: &ResolveRequest,
) -> AppResult<CatalogResult> {
    let failed = output.code != 0
        || output
            .stderr
            .lines()
            .any(|line| line.trim_start().to_ascii_lowercase().starts_with("error:"));
    let parse_error = || {
        if failed {
            classify_error(&output.stderr, output.code)
        } else {
            AppError::new("INVALID_METADATA", "下载工具未返回可识别的资源目录。", true)
        }
    };
    let metadata: Value = serde_json::from_str(&output.stdout).map_err(|_| parse_error())?;
    if !metadata.is_object() {
        return Err(parse_error());
    }
    let mut catalog = catalog_from_metadata(&metadata, request).map_err(|error| {
        if failed {
            parse_error()
        } else {
            error
        }
    })?;
    if failed {
        catalog.completeness = "partial".into();
        catalog
            .reasons
            .push(classify_error(&output.stderr, output.code).message);
        catalog.reasons.sort();
        catalog.reasons.dedup();
    }
    Ok(catalog)
}

fn catalog_from_metadata(metadata: &Value, request: &ResolveRequest) -> AppResult<CatalogResult> {
    let mut reasons = Vec::new();
    let mut entries = Vec::new();
    let mut unknown_total = false;
    collect_entries(
        metadata,
        None,
        &mut entries,
        &mut reasons,
        &mut unknown_total,
    );
    let exceeded = entries.len() > CATALOG_LIMIT;
    if exceeded {
        entries.truncate(CATALOG_LIMIT);
        reasons.push("目录超过 1000 条，请拆分播放列表导入。".into());
    }
    let mut items = Vec::new();
    for (index, (entry, chapter)) in entries.iter().enumerate() {
        if entry.is_null() {
            reasons.push("来源包含无法读取的条目。".into());
            continue;
        }
        let extractor = entry["extractor_key"]
            .as_str()
            .or(entry["ie_key"].as_str())
            .or(metadata["extractor_key"].as_str())
            .unwrap_or("generic");
        let platform = if extractor.to_ascii_lowercase().starts_with("youtube") {
            "youtube".into()
        } else {
            extractor.to_ascii_lowercase()
        };
        let raw_url = entry["webpage_url"]
            .as_str()
            .or(entry["original_url"].as_str())
            .or(entry["url"].as_str());
        let source_url = match raw_url {
            Some(raw) if validate_url(raw).is_ok() => raw.to_string(),
            _ if extractor.to_lowercase().starts_with("youtube") => format!(
                "https://www.youtube.com/watch?v={}",
                entry["id"].as_str().unwrap_or_default()
            ),
            _ if entries.len() == 1 => request.url.clone(),
            _ => {
                reasons.push("部分条目缺少可重新访问的来源页。".into());
                continue;
            }
        };
        let live = entry["is_live"].as_bool() == Some(true)
            || entry["live_status"].as_str() == Some("is_live");
        let restricted = matches!(
            entry["availability"].as_str(),
            Some("private" | "needs_auth" | "premium_only" | "subscriber_only")
        );
        let unavailable_reason = if live {
            Some("正在直播，当前支持点播与已有回放。".into())
        } else if restricted {
            Some("此资源需要额外访问权限。".into())
        } else {
            None
        };
        let resource_id = resource_identity(&platform, entry, &source_url)?;
        let estimates = media_estimates(entry);
        items.push(ResolvedItem {
            platform,
            shop_id: None,
            resource_id,
            title: entry["title"].as_str().unwrap_or("未命名资源").to_string(),
            chapter: chapter.clone(),
            position: index as u32 + 1,
            source_url,
            kind: if live {
                "live".into()
            } else if entry["vcodec"] == "none" {
                "audio".into()
            } else {
                "video".into()
            },
            available: unavailable_reason.is_none(),
            unavailable_reason,
            duration_seconds: entry["duration"]
                .as_f64()
                .filter(|seconds| seconds.is_finite() && *seconds > 0.0),
            estimated_size_bytes: estimates.size,
            audio_bitrate_kbps: estimates.audio_bitrate,
            video_sizes: estimates.video_sizes,
            video_heights: estimates.video_heights,
            locked_formats: Vec::new(),
        });
    }
    if items.is_empty() {
        return Err(AppError::new(
            "EMPTY_CATALOG",
            "没有发现可导入的音视频条目。",
            false,
        ));
    }
    reasons.sort();
    reasons.dedup();
    let completeness = if !reasons.is_empty() {
        "partial"
    } else if unknown_total {
        "unknown"
    } else {
        "complete"
    };
    if completeness == "unknown" {
        reasons.push("来源未提供目录总数，尚不能确认全部条目均已发现。".into());
    }
    Ok(CatalogResult {
        request_id: request.request_id.clone(),
        title: metadata["title"].as_str().unwrap_or("媒体资源").into(),
        items,
        completeness: completeness.into(),
        reasons,
        parent_url: None,
        parent_title: None,
    })
}

#[derive(Clone, Copy)]
enum Track {
    Video,
    Audio,
    Muxed,
}

// yt-dlp 以字段缺失表示未知编码，只有 "none" 表示没有该轨道。
fn carries(format: &Value, codec: &str) -> bool {
    format[codec].as_str() != Some("none")
}

/// 复刻 yt-dlp 的 bv、ba、b 选择。formats 已按 FORMAT_SORT_ARGS 由差到优排序。
fn pick(formats: &[Value], track: Track, cap: Option<f64>) -> Option<&Value> {
    let fits = |format: &Value| {
        cap.is_none_or(|cap| format["height"].as_f64().is_none_or(|height| height <= cap))
    };
    let matches = |format: &Value| match track {
        Track::Video => carries(format, "vcodec") && !carries(format, "acodec"),
        Track::Audio => !carries(format, "vcodec") && carries(format, "acodec"),
        Track::Muxed => carries(format, "vcodec") && carries(format, "acodec"),
    };
    let found = formats
        .iter()
        .rfind(|format| fits(format) && matches(format));
    // 纯音频或纯视频来源没有合流格式。yt-dlp 的 b 此时回退到最优单轨。
    let incomplete = formats.iter().all(|format| !carries(format, "vcodec"))
        || formats.iter().all(|format| !carries(format, "acodec"));
    match (found, track) {
        (None, Track::Muxed) if incomplete => formats.iter().rfind(|format| fits(format)),
        _ => found,
    }
}

pub(crate) struct MediaEstimates {
    pub size: Option<u64>,
    pub audio_bitrate: Option<f64>,
    pub video_sizes: BTreeMap<String, u64>,
    pub video_heights: BTreeMap<String, u64>,
}

pub(crate) fn media_estimates(entry: &Value) -> MediaEstimates {
    let duration = entry["duration"].as_f64();
    let mut video_sizes = BTreeMap::new();
    let mut video_heights = BTreeMap::new();
    let formats = entry["formats"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![entry.clone()]);
    let size = |format: &Value| crate::engine::estimate_format_size(format, duration);
    // 音频模式执行 ba/b；视频模式的音轨执行 ba。
    let audio = pick(&formats, Track::Audio, None);
    let audio_output = audio.or_else(|| pick(&formats, Track::Muxed, None));
    let audio_bitrate = audio_output
        .and_then(|format| {
            format["abr"]
                .as_f64()
                .or_else(|| (!carries(format, "vcodec")).then(|| format["tbr"].as_f64())?)
        })
        .or_else(|| entry["abr"].as_f64())
        .filter(|bitrate| bitrate.is_finite() && *bitrate > 0.0);
    for quality in ["best", "1080", "720", "480"] {
        let cap = quality.parse::<f64>().ok();
        // 视频模式执行 bv[height<=?N]+ba/b[height<=?N]。
        let (video, bytes) = match (pick(&formats, Track::Video, cap), audio) {
            (Some(video), Some(audio)) => (
                video,
                size(video)
                    .zip(size(audio))
                    .map(|(video, audio)| video.saturating_add(audio)),
            ),
            _ => {
                let Some(muxed) = pick(&formats, Track::Muxed, cap) else {
                    continue;
                };
                (muxed, size(muxed))
            }
        };
        if let Some(height) = video["height"]
            .as_u64()
            .filter(|h| *h > 0 && carries(video, "vcodec"))
        {
            video_heights.insert(quality.into(), height);
        }
        if let Some(bytes) = bytes.filter(|bytes| *bytes > 0) {
            video_sizes.insert(quality.into(), bytes);
        }
    }
    let estimated = video_sizes
        .get("best")
        .copied()
        .or_else(|| size(entry))
        .or_else(|| audio_output.and_then(size));
    MediaEstimates {
        size: estimated,
        audio_bitrate,
        video_sizes,
        video_heights,
    }
}

fn resource_identity(platform: &str, entry: &Value, source_url: &str) -> AppResult<String> {
    if platform != "generic" {
        return Ok(entry["id"].as_str().unwrap_or(source_url).to_string());
    }
    let id = entry["id"].as_str().unwrap_or("");
    let mut canonical_url = validate_url(source_url)?;
    canonical_url.set_fragment(None);
    let identity = format!("{}\0{id}", canonical_url.as_str());
    Ok(format!(
        "url-{}",
        hex::encode(Sha256::digest(identity.as_bytes()))
    ))
}

fn collect_entries<'a>(
    value: &'a Value,
    chapter: Option<String>,
    output: &mut Vec<(&'a Value, Option<String>)>,
    reasons: &mut Vec<String>,
    unknown_total: &mut bool,
) {
    if output.len() > CATALOG_LIMIT {
        return;
    }
    if let Some(entries) = value["entries"].as_array() {
        match value["playlist_count"].as_u64() {
            Some(count) if count > entries.len() as u64 => {
                reasons.push("已读取条目数少于来源或嵌套目录总数。".into());
            }
            None => *unknown_total = true,
            _ => {}
        }
        for item in entries {
            collect_entries(
                item,
                value["title"]
                    .as_str()
                    .map(str::to_string)
                    .or(chapter.clone()),
                output,
                reasons,
                unknown_total,
            );
            if output.len() > CATALOG_LIMIT {
                break;
            }
        }
    } else if matches!(value["_type"].as_str(), Some("playlist" | "multi_video")) {
        reasons.push("部分嵌套播放列表尚未展开。".into());
    } else {
        output.push((value, chapter));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request() -> ResolveRequest {
        ResolveRequest {
            url: "https://example.com/list".into(),
            session_ref: None,
            request_id: "test".into(),
        }
    }

    #[test]
    fn quality_estimates_include_original_audio_without_counting_muxed_audio_twice() {
        // 夹具按 yt-dlp 输出顺序排列：由差到优，原声语言排在配音之后。
        let metadata = json!({"duration":60, "formats":[
            {"vcodec":"none","acodec":"aac","abr":320,"filesize":200,"language_preference":-10},
            {"vcodec":"none","acodec":"aac","abr":128,"filesize":100,"language_preference":10},
            {"vcodec":"h264","acodec":"aac","height":720,"filesize":600},
            {"vcodec":"h264","acodec":"none","height":1080,"filesize":1000}
        ]});
        let estimates = media_estimates(&metadata);
        assert_eq!(estimates.size, Some(1100));
        assert_eq!(estimates.audio_bitrate, Some(128.0));
        assert_eq!(estimates.video_sizes["720"], 600);
        assert!(!estimates.video_sizes.contains_key("480"));
    }

    #[test]
    fn height_follows_selected_track_even_when_size_is_unknown() {
        let metadata = json!({"formats":[
            {"vcodec":"none","acodec":"aac"},
            {"vcodec":"h264","acodec":"aac","height":360},
            {"vcodec":"av01","acodec":"none","height":900}
        ]});
        let estimates = media_estimates(&metadata);
        assert!(estimates.video_sizes.is_empty());
        assert_eq!(estimates.video_heights["best"], 900);
        assert_eq!(estimates.video_heights["1080"], 900);
        assert_eq!(estimates.video_heights["720"], 360);
        assert_eq!(estimates.video_heights["480"], 360);
    }

    #[test]
    fn estimates_follow_engine_preference_instead_of_highest_bitrate() {
        // Bilibili 实测：同为 1080 时引擎选 AV1，而非码率最高的 AVC。
        let metadata = json!({"duration":200, "formats":[
            {"format_id":"30280","vcodec":"none","acodec":"mp4a","tbr":200},
            {"format_id":"30080","vcodec":"avc1","acodec":"none","height":1080,"tbr":2600},
            {"format_id":"100024","vcodec":"av01","acodec":"none","height":720,"tbr":290},
            {"format_id":"100026","vcodec":"av01","acodec":"none","height":1080,"tbr":600}
        ]});
        let estimates = media_estimates(&metadata);
        assert_eq!(estimates.video_sizes["best"], (600 + 200) * 1000 / 8 * 200);
        assert_eq!(estimates.video_sizes["720"], (290 + 200) * 1000 / 8 * 200);
        assert_eq!(estimates.audio_bitrate, Some(200.0));
    }

    #[test]
    fn audio_only_sources_estimate_every_mode_from_the_audio_track() {
        let metadata = json!({"duration":100, "vcodec":"none", "formats":[
            {"vcodec":"none","acodec":"mp3","abr":128,"tbr":128},
            {"vcodec":"none","acodec":"opus","abr":160,"filesize":3000}
        ]});
        let estimates = media_estimates(&metadata);
        assert_eq!(estimates.size, Some(3000));
        assert_eq!(estimates.audio_bitrate, Some(160.0));
        assert_eq!(estimates.video_sizes["480"], 3000);
    }

    #[test]
    fn muxed_bitrate_is_not_reported_as_audio_bitrate() {
        let metadata = json!({"duration":10, "formats":[
            {"vcodec":"h264","acodec":"aac","height":360,"tbr":900}
        ]});
        let estimates = media_estimates(&metadata);
        assert_eq!(estimates.audio_bitrate, None);
        assert_eq!(estimates.video_sizes["best"], 900 * 1000 / 8 * 10);
    }

    #[test]
    fn fast_catalog_matches_engine_sort_and_falls_back_without_formats() {
        let tools = Tools::from_directory("/tools".into());
        let fast = catalog_args(&tools, &request(), true);
        let full = catalog_args(&tools, &request(), false);
        for args in [&fast, &full] {
            assert!(args.windows(3).any(|window| window == FORMAT_SORT_ARGS));
            assert_eq!(
                args.last().map(String::as_str),
                Some("https://example.com/list")
            );
        }
        assert!(fast.windows(2).any(|window| window == FAST_CATALOG_ARGS));
        assert!(!full.iter().any(|arg| arg == "youtube:skip=hls"));
        let output = |stderr: &str| process::CommandOutput {
            stdout: "null".into(),
            stderr: stderr.into(),
            code: 1,
        };
        assert!(lacks_formats(&output(
            "ERROR: [youtube] x: No video formats found!; please report this issue"
        )));
        assert!(!lacks_formats(&output("ERROR: Sign in to confirm")));
    }

    #[test]
    fn omitted_mode_is_rejected_by_backend_contract() {
        assert!(serde_json::from_value::<OutputSpec>(
            json!({"directory":"/tmp", "quality":"best", "audio_format":"m4a"})
        )
        .is_err());
        assert!(serde_json::from_value::<OutputMode>(json!("silent_video")).is_err());
    }
    #[test]
    fn catalogs_preserve_partial_failures() {
        let request = ResolveRequest {
            url: "https://example.com/list".into(),
            session_ref: None,
            request_id: "test".into(),
        };
        let metadata = json!({"title":"Course", "entries":[{"id":"1","url":"https://example.com/1","title":"One"},null,{"id":"2","url":"https://example.com/2","is_live":true}]});
        let result = catalog_from_metadata(&metadata, &request).unwrap();
        assert_eq!(result.completeness, "partial");
        assert_eq!(result.items.len(), 2);
        assert!(!result.items[1].available);
        assert_eq!(result.items[0].chapter.as_deref(), Some("Course"));
    }
    #[test]
    fn playlist_items_share_single_video_identity() {
        let request = ResolveRequest {
            url: "https://www.youtube.com/playlist?list=test".into(),
            session_ref: None,
            request_id: "test".into(),
        };
        let metadata = json!({"title":"Playlist", "extractor_key":"YoutubeTab", "entries":[{"id":"abc", "ie_key":"Youtube", "url":"abc", "title":"One"}]});
        let result = catalog_from_metadata(&metadata, &request).unwrap();
        assert_eq!(result.items[0].platform, "youtube");
        assert_eq!(
            result.items[0].source_url,
            "https://www.youtube.com/watch?v=abc"
        );
    }

    #[test]
    fn null_metadata_preserves_network_and_login_errors() {
        for (stderr, expected_code) in [
            ("ERROR: 429123 bytes missing", "network_error"),
            (
                "ERROR: Sign in to confirm this resource",
                "platform_login_required",
            ),
        ] {
            let output = process::CommandOutput {
                stdout: "null\n".into(),
                stderr: stderr.into(),
                code: 1,
            };
            let error = catalog_from_output(&output, &request()).unwrap_err();
            assert_eq!(error.code, expected_code);
        }
    }

    #[test]
    fn empty_stdout_preserves_tool_failure() {
        let output = process::CommandOutput {
            stdout: String::new(),
            stderr: String::new(),
            code: 126,
        };
        assert_eq!(
            catalog_from_output(&output, &request()).unwrap_err().code,
            "tool_unavailable"
        );
    }

    #[test]
    fn ignored_extractor_failure_keeps_items_and_marks_partial() {
        let metadata = json!({
            "_type": "playlist", "title": "Visible entries", "playlist_count": 1,
            "entries": [{"id": "one", "url": "https://example.com/one"}]
        });
        for code in [0, 1] {
            let output = process::CommandOutput {
                stdout: metadata.to_string(),
                stderr: "ERROR: HTTP Error 429: Too Many Requests".into(),
                code,
            };
            let catalog = catalog_from_output(&output, &request()).unwrap();
            assert_eq!(catalog.items.len(), 1);
            assert_eq!(catalog.completeness, "partial");
            assert!(catalog.reasons.iter().any(|reason| reason.contains("限流")));
        }
    }

    #[test]
    fn successful_known_count_is_complete() {
        let metadata = json!({
            "_type": "playlist", "playlist_count": 1,
            "entries": [{"id": "one", "url": "https://example.com/one"}]
        });
        let output = process::CommandOutput {
            stdout: metadata.to_string(),
            stderr: String::new(),
            code: 0,
        };
        assert_eq!(
            catalog_from_output(&output, &request())
                .unwrap()
                .completeness,
            "complete"
        );
    }

    #[test]
    fn nested_missing_entries_are_not_hidden_by_flattened_count() {
        let metadata = json!({
            "_type": "playlist", "playlist_count": 1,
            "entries": [{
                "_type": "playlist", "title": "Chapter", "playlist_count": 3,
                "entries": [
                    {"id": "one", "url": "https://example.com/one"},
                    {"id": "two", "url": "https://example.com/two"}
                ]
            }]
        });
        let catalog = catalog_from_metadata(&metadata, &request()).unwrap();
        assert_eq!(catalog.items.len(), 2);
        assert_eq!(catalog.completeness, "partial");
    }

    #[test]
    fn extracted_count_does_not_prove_full_or_nested_completeness() {
        let leaf = json!({"id": "one", "url": "https://example.com/one"});
        for metadata in [
            json!({"_type": "playlist", "n_entries": 1, "entries": [leaf.clone()]}),
            json!({"_type": "playlist", "playlist_count": 1,
                "entries": [{"_type": "playlist", "entries": [leaf]}]}),
        ] {
            assert_eq!(
                catalog_from_metadata(&metadata, &request())
                    .unwrap()
                    .completeness,
                "unknown"
            );
        }
    }

    #[test]
    fn generic_same_basename_on_distinct_paths_has_distinct_identity() {
        let mut identities = Vec::new();
        for source_url in [
            "https://example.com/course-a/lesson.mp4",
            "https://example.com/course-b/lesson.mp4",
        ] {
            let metadata = json!({
                "extractor_key": "Generic", "id": "lesson", "webpage_url": source_url
            });
            identities.push(
                catalog_from_metadata(&metadata, &request()).unwrap().items[0]
                    .resource_id
                    .clone(),
            );
        }
        assert_ne!(identities[0], identities[1]);
        assert_eq!(
            resource_identity(
                "generic",
                &json!({"id": "lesson"}),
                "https://EXAMPLE.com:443/a.mp4#first"
            )
            .unwrap(),
            resource_identity(
                "generic",
                &json!({"id": "lesson"}),
                "https://example.com/a.mp4#second"
            )
            .unwrap()
        );
        assert_ne!(
            resource_identity(
                "generic",
                &json!({"id": "lesson"}),
                "https://example.com/media?id=1"
            )
            .unwrap(),
            resource_identity(
                "generic",
                &json!({"id": "lesson"}),
                "https://example.com/media?id=2"
            )
            .unwrap()
        );
    }
}
