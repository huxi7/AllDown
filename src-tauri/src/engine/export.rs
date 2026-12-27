// [INPUT]: 接收任务选择、已下载轨道和应用内 FFmpeg 工具。
// [OUTPUT]: 导出音视频，逐轨验证转封装成品和影音原件。
// [POS]: 媒体导出边界。调用方用独立信号量限制 CPU 并发。逐包扫描结果由回调累计，不保留原始输出。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use super::{
    files::{self, PreparedOutput},
    process,
};
use crate::{
    models::{AppError, AppResult, OutputMode, TaskRecord},
    tools::Tools,
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio_util::sync::CancellationToken;

#[derive(Deserialize)]
struct Stream {
    index: u32,
    duration: Option<String>,
    duration_ts: Option<i64>,
    time_base: Option<String>,
    start_time: Option<String>,
    #[serde(default)]
    tags: BTreeMap<String, String>,
    codec_type: Option<String>,
    codec_name: Option<String>,
}
#[derive(Deserialize)]
struct Format {
    duration: Option<String>,
}
#[derive(Deserialize)]
struct Probe {
    streams: Vec<Stream>,
    format: Option<Format>,
}

async fn probe(path: &Path, tools: &Tools, cancel: &CancellationToken) -> AppResult<Probe> {
    let args = vec![
        "-v".into(),
        "error".into(),
        "-show_streams".into(),
        "-show_format".into(),
        "-of".into(),
        "json".into(),
        path.to_string_lossy().into_owned(),
    ];
    let output = process::run(&tools.ffprobe, &args, cancel, None).await?;
    if output.code != 0 {
        return Err(AppError::new(
            "media_invalid",
            "媒体验证失败，临时文件已保留",
            false,
        ));
    }
    serde_json::from_str(&output.stdout)
        .map_err(|_| AppError::new("media_invalid", "无法读取媒体轨道信息", false))
}

pub async fn validate(
    path: &Path,
    mode: &OutputMode,
    expected_duration: Option<f64>,
    tools: &Tools,
    cancel: &CancellationToken,
) -> AppResult<u64> {
    let result = probe(path, tools, cancel).await?;
    let video = result
        .streams
        .iter()
        .any(|stream| stream.codec_type.as_deref() == Some("video"));
    let audio = result
        .streams
        .iter()
        .any(|stream| stream.codec_type.as_deref() == Some("audio"));
    let valid_tracks = match mode {
        OutputMode::Video => video && audio,
        OutputMode::Audio => audio && !video,
        OutputMode::Original => video || audio,
    };
    let duration = result
        .format
        .as_ref()
        .and_then(|format| format.duration.as_deref())
        .and_then(|duration| duration.parse::<f64>().ok());
    let bytes = std::fs::metadata(path).map_err(process::io_error)?.len();
    if !valid_tracks
        || bytes == 0
        || !duration.is_some_and(|seconds| seconds.is_finite() && seconds > 0.0)
    {
        return Err(AppError::new(
            "media_invalid",
            "成品缺少所选模式需要的轨道或有效时长，临时文件已保留",
            false,
        ));
    }
    validate_duration(
        duration.expect("validated positive duration"),
        expected_duration,
    )?;
    let expected_track = expected_duration
        .filter(|value| value.is_finite() && *value > 0.0)
        .or(duration)
        .expect("validated duration");
    for stream in &result.streams {
        let kind = stream.codec_type.as_deref().unwrap_or("");
        if !["video", "audio"].contains(&kind) {
            continue;
        }
        let actual = match stream_duration(stream) {
            Some(seconds) => seconds,
            None => packet_duration(path, stream.index, tools, cancel).await?,
        };
        validate_track_duration(kind, actual, expected_track)?;
    }
    Ok(bytes)
}
fn stream_duration(stream: &Stream) -> Option<f64> {
    if let Some(seconds) = stream
        .duration
        .as_deref()
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value > 0.0)
    {
        return Some(seconds);
    }
    if let (Some(ticks), Some(base)) = (stream.duration_ts, stream.time_base.as_deref()) {
        if let Some((numerator, denominator)) = base.split_once('/') {
            if let (Ok(numerator), Ok(denominator)) =
                (numerator.parse::<f64>(), denominator.parse::<f64>())
            {
                let seconds = ticks as f64 * numerator / denominator;
                if seconds.is_finite() && seconds > 0.0 {
                    return Some(seconds);
                }
            }
        }
    }
    let duration = stream
        .tags
        .get("DURATION")
        .or_else(|| stream.tags.get("duration"))?;
    let mut parts = duration.split(':');
    let hours = parts.next()?.parse::<f64>().ok()?;
    let minutes = parts.next()?.parse::<f64>().ok()?;
    let seconds = parts.next()?.parse::<f64>().ok()?;
    let start = stream
        .start_time
        .as_deref()
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or(0.0)
        .max(0.0);
    let duration = hours * 3600.0 + minutes * 60.0 + seconds - start;
    (duration.is_finite() && duration > 0.0).then_some(duration)
}
fn validate_track_duration(kind: &str, actual: f64, expected: f64) -> AppResult<()> {
    let tolerance = (expected * 0.005).max(3.0);
    if !actual.is_finite() || actual <= 0.0 || actual + tolerance < expected {
        let name = if kind == "audio" {
            "音轨"
        } else {
            "视频轨"
        };
        return Err(AppError::new(
            "media_incomplete",
            format!("{name}只有 {actual:.1} 秒，短于期望的 {expected:.1} 秒，已保留下载材料"),
            false,
        ));
    }
    Ok(())
}
async fn packet_duration(
    path: &Path,
    stream_index: u32,
    tools: &Tools,
    cancel: &CancellationToken,
) -> AppResult<f64> {
    let span = Arc::new(Mutex::new((f64::INFINITY, f64::NEG_INFINITY)));
    let observed = span.clone();
    let callback: process::LineCallback = Arc::new(move |line| {
        let fields: BTreeMap<_, _> = line
            .split('|')
            .filter_map(|field| field.split_once('='))
            .collect();
        let timestamp = fields
            .get("pts_time")
            .and_then(|value| value.parse::<f64>().ok())
            .or_else(|| {
                fields
                    .get("dts_time")
                    .and_then(|value| value.parse::<f64>().ok())
            });
        if let Some(timestamp) = timestamp.filter(|value| value.is_finite()) {
            let duration = fields
                .get("duration_time")
                .and_then(|value| value.parse::<f64>().ok())
                .filter(|value| value.is_finite() && *value > 0.0)
                .unwrap_or(0.0);
            if let Ok(mut span) = observed.lock() {
                span.0 = span.0.min(timestamp);
                span.1 = span.1.max(timestamp + duration);
            }
        }
        // 逐包输出只用于累计时间跨度，不进入捕获内存。
        true
    });
    let args = vec![
        "-v".into(),
        "error".into(),
        "-select_streams".into(),
        stream_index.to_string(),
        "-show_packets".into(),
        "-show_entries".into(),
        "packet=pts_time,dts_time,duration_time".into(),
        "-of".into(),
        "compact=p=0".into(),
        path.to_string_lossy().into_owned(),
    ];
    let result = process::run(&tools.ffprobe, &args, cancel, Some(callback)).await?;
    let span = span
        .lock()
        .map_err(|_| AppError::new("media_invalid", "无法读取轨道时长", false))?;
    let duration = span.1 - span.0;
    if result.code != 0 || !duration.is_finite() || duration <= 0.0 {
        return Err(AppError::new(
            "media_duration_unknown",
            "无法确认媒体轨道的实际时长，已保留下载材料",
            false,
        ));
    }
    Ok(duration)
}
fn validate_duration(actual: f64, expected: Option<f64>) -> AppResult<()> {
    if let Some(expected) = expected.filter(|seconds| seconds.is_finite() && *seconds > 0.0) {
        let tolerance = (expected * 0.005).max(3.0);
        if (actual - expected).abs() > tolerance {
            return Err(AppError::new(
                "media_incomplete",
                format!("成品时长 {actual:.1} 秒与来源 {expected:.1} 秒不一致，已保留下载材料"),
                false,
            ));
        }
    }
    Ok(())
}

pub async fn export(
    task: &TaskRecord,
    inputs: &[PathBuf],
    expected_duration: Option<f64>,
    tools: &Tools,
    cancel: &CancellationToken,
) -> AppResult<PreparedOutput> {
    let mut video = None;
    let mut audio = None;
    for (index, input) in inputs.iter().enumerate() {
        let info = probe(input, tools, cancel).await?;
        for stream in info.streams {
            match stream.codec_type.as_deref() {
                Some("video") if video.is_none() => {
                    video = Some((index, stream.codec_name.unwrap_or_default()))
                }
                Some("audio") if audio.is_none() => {
                    audio = Some((index, stream.codec_name.unwrap_or_default()))
                }
                _ => {}
            }
        }
    }
    let Some((audio_index, audio_codec)) = audio else {
        return Err(AppError::new(
            "audio_missing",
            "源媒体没有可用音轨，无法生成所选成品",
            false,
        ));
    };
    let mut args: Vec<String> = ["-nostdin", "-hide_banner", "-loglevel", "error", "-y"]
        .iter()
        .map(|value| value.to_string())
        .collect();
    for input in inputs {
        args.extend(["-i".into(), input.to_string_lossy().into_owned()]);
    }
    let extension = match &task.output.mode {
        OutputMode::Original => return Err(super::original::invalid()),
        OutputMode::Video => {
            let Some((video_index, codec)) = video else {
                return Err(AppError::new(
                    "video_missing",
                    "源媒体只有音频，请选择音频模式",
                    false,
                ));
            };
            args.extend([
                "-map".into(),
                format!("{video_index}:v:0"),
                "-map".into(),
                format!("{audio_index}:a:0"),
                "-c:v".into(),
                "copy".into(),
            ]);
            let mp4 = ["h264", "hevc", "av1", "mpeg4", "vp9"].contains(&codec.as_str());
            let audio_copy =
                !mp4 || ["aac", "alac", "mp3", "ac3", "eac3"].contains(&audio_codec.as_str());
            args.extend([
                "-c:a".into(),
                if audio_copy { "copy" } else { "aac" }.into(),
            ]);
            if !audio_copy {
                args.extend(["-b:a".into(), "192k".into()]);
            }
            if mp4 {
                "mp4"
            } else {
                "mkv"
            }
        }
        OutputMode::Audio => {
            args.extend(["-map".into(), format!("{audio_index}:a:0"), "-vn".into()]);
            let (extension, encoder) = audio_encoding(
                &task.output.audio_format,
                &audio_codec,
                &task.output.audio_quality,
            );
            args.extend(["-c:a".into(), encoder.into()]);
            args.extend(audio_quality_args(encoder, &task.output.audio_quality));
            extension
        }
    };
    if ["mp4", "m4a"].contains(&extension) {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }
    let path = Path::new(&task.temp_dir).join(format!("ready.{extension}"));
    args.push(path.to_string_lossy().into_owned());
    let output = process::run(&tools.ffmpeg, &args, cancel, None).await?;
    if output.code != 0 {
        let error = process::classify(&output.stderr, output.code);
        return Err(if error.code == "engine_failed" {
            AppError::new(
                "export_failed",
                "媒体合并或转换失败，下载材料已保留，可重试",
                false,
            )
        } else {
            error
        });
    }
    let bytes = validate(&path, &task.output.mode, expected_duration, tools, cancel).await?;
    process::check_cancel(cancel)?;
    let prepared = PreparedOutput {
        path,
        extension: extension.into(),
        bytes,
        mode: task.output.mode.clone(),
        expected_duration,
        integrity_version: 2,
    };
    files::remember_prepared(task, &prepared)?;
    Ok(prepared)
}

fn audio_encoding(format: &str, codec: &str, quality: &str) -> (&'static str, &'static str) {
    let preserve = quality == "original";
    match format {
        "mp3" => (
            "mp3",
            if codec == "mp3" && preserve {
                "copy"
            } else {
                "libmp3lame"
            },
        ),
        "original" => (
            match codec {
                "aac" | "alac" => "m4a",
                "mp3" => "mp3",
                "opus" => "opus",
                "vorbis" => "ogg",
                "flac" => "flac",
                codec if codec.starts_with("pcm_") => "wav",
                _ => "mka",
            },
            "copy",
        ),
        _ => (
            "m4a",
            if ["aac", "alac"].contains(&codec) && preserve {
                "copy"
            } else {
                "aac"
            },
        ),
    }
}

fn audio_quality_args(encoder: &str, quality: &str) -> Vec<String> {
    if encoder == "copy" {
        return Vec::new();
    }
    if let Ok(bitrate) = quality.parse::<u32>() {
        let mut args = vec!["-b:a".into(), format!("{bitrate}k")];
        if bitrate <= 64 {
            args.extend(["-ac".into(), "1".into()]);
        }
        return args;
    }
    match encoder {
        "libmp3lame" => vec!["-q:a".into(), "2".into()],
        "aac" => vec!["-b:a".into(), "192k".into()],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_track_must_cover_the_expected_duration() {
        assert!(validate_track_duration("video", 10.0, 10.0).is_ok());
        assert_eq!(
            validate_track_duration("audio", 2.0, 10.0)
                .unwrap_err()
                .code,
            "media_incomplete"
        );
        assert!(validate_track_duration("audio", 9.8, 10.0).is_ok());
    }
    #[test]
    fn mkv_duration_tags_account_for_delayed_track_start() {
        let stream: Stream = serde_json::from_value(serde_json::json!({"index":1, "codec_type":"audio", "start_time":"8.0", "tags":{"DURATION":"00:00:10.000000"}})).unwrap();
        assert_eq!(stream_duration(&stream), Some(2.0));
    }
    #[test]
    fn stream_timebase_is_used_when_duration_field_is_absent() {
        let stream: Stream = serde_json::from_value(serde_json::json!({"index":1, "codec_type":"audio", "duration_ts":88200, "time_base":"1/44100"})).unwrap();
        assert_eq!(stream_duration(&stream), Some(2.0));
    }
    #[test]
    fn truncated_media_is_rejected_against_source_duration() {
        assert_eq!(
            validate_duration(31.0, Some(40.0)).unwrap_err().code,
            "media_incomplete"
        );
        assert!(validate_duration(40.2, Some(40.0)).is_ok());
        assert!(validate_duration(6140.0, Some(6140.3)).is_ok());
        assert!(validate_duration(6000.0, Some(6140.3)).is_err());
    }
    #[test]
    fn original_audio_preserves_codec() {
        assert_eq!(
            audio_encoding("original", "opus", "original"),
            ("opus", "copy")
        );
        assert_eq!(audio_encoding("m4a", "opus", "original"), ("m4a", "aac"));
        assert_eq!(
            audio_encoding("mp3", "aac", "original"),
            ("mp3", "libmp3lame")
        );
    }
    #[test]
    fn fixed_quality_reencodes_existing_mp3_and_speech_uses_mono() {
        assert_eq!(audio_encoding("mp3", "mp3", "64"), ("mp3", "libmp3lame"));
        assert_eq!(
            audio_quality_args("libmp3lame", "64"),
            vec!["-b:a", "64k", "-ac", "1"]
        );
        assert_eq!(audio_quality_args("aac", "128"), vec!["-b:a", "128k"]);
        assert_eq!(
            audio_quality_args("libmp3lame", "32"),
            vec!["-b:a", "32k", "-ac", "1"]
        );
        assert!(audio_quality_args("copy", "64").is_empty());
    }
}
