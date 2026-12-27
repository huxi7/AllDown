// [INPUT]: 依赖资源根路径与统一进程执行器。
// [OUTPUT]: 提供下载工具绝对路径、并行版本检测、yt-dlp 基础参数与共享格式排序 FORMAT_SORT_ARGS。
// [POS]: 工具寻址唯一入口。生产构建只读取应用内资源。engine 在基础参数之后追加下载阶段的重试策略。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
use crate::{
    engine::process,
    models::{AppError, AppResult, ToolStatus},
};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

/// 原声优先的格式排序。目录体积预估与引擎下载必须共用，否则预估会选到另一条轨道。
pub const FORMAT_SORT_ARGS: [&str; 3] = ["--format-sort", "lang", "--format-sort-force"];

#[derive(Debug, Clone)]
pub struct Tools {
    pub yt_dlp: PathBuf,
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub deno: PathBuf,
}

impl Tools {
    pub fn from_directory(directory: PathBuf) -> Self {
        Self {
            yt_dlp: directory.join("yt-dlp"),
            ffmpeg: directory.join("ffmpeg"),
            ffprobe: directory.join("ffprobe"),
            deno: directory.join("deno"),
        }
    }

    pub fn validate(&self) -> AppResult<()> {
        for (name, path) in self.entries() {
            if !path.is_file() {
                return Err(AppError::new(
                    "TOOL_MISSING",
                    format!("应用内缺少 {name}，请重新准备工具并构建应用。"),
                    false,
                ));
            }
        }
        Ok(())
    }

    fn entries(&self) -> [(&str, &PathBuf); 4] {
        [
            ("yt-dlp", &self.yt_dlp),
            ("FFmpeg", &self.ffmpeg),
            ("ffprobe", &self.ffprobe),
            ("Deno", &self.deno),
        ]
    }

    pub fn ytdlp_args(&self) -> Vec<String> {
        vec![
            "--ignore-config".into(),
            "--no-plugin-dirs".into(),
            "--no-cache-dir".into(),
            "--no-warnings".into(),
            "--ffmpeg-location".into(),
            self.ffmpeg.parent().unwrap().display().to_string(),
            "--no-js-runtimes".into(),
            "--js-runtimes".into(),
            format!("deno:{}", self.deno.display()),
            "--socket-timeout".into(),
            "20".into(),
            "--retries".into(),
            "0".into(),
        ]
    }

    /// 四个工具并行检测版本。yt-dlp 冷启动约 1 秒，串行检测会让设置页等待其总和。
    pub async fn status(&self) -> Vec<ToolStatus> {
        futures_util::future::join_all(
            self.entries()
                .into_iter()
                .map(|(name, path)| Self::probe(name, path)),
        )
        .await
    }

    async fn probe(name: &str, path: &Path) -> ToolStatus {
        let flag = if name == "FFmpeg" || name == "ffprobe" {
            "-version"
        } else {
            "--version"
        };
        let cancel = CancellationToken::new();
        // 超时丢弃执行 future 时，父管道随之关闭，监督器终止工具进程组。
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            process::run(path, &[flag.into()], &cancel, None),
        )
        .await;
        let (available, version, message) = match result {
            Ok(Ok(output)) if output.code == 0 => {
                (true, output.stdout.lines().next().map(str::to_string), None)
            }
            _ => (
                false,
                None,
                Some("工具缺失、架构不符或无法执行，请重新构建应用。".into()),
            ),
        };
        ToolStatus {
            name: name.into(),
            available,
            version,
            message,
        }
    }
}
