// [INPUT]: 接收工具绝对路径、参数数组、CancellationToken 与可选 RunOptions（行回调、标准输入载荷、空闲超时）。
// [OUTPUT]: 提供 run、run_with、受监督命令、双管道进度、有界输出捕获及稳定错误分类。
// [POS]: 所有下载和导出进程的统一入口，不记录媒体凭证。标准输入载荷经 supervise.rs 的分帧协议只走内存管道。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use crate::models::{AppError, AppResult};
use std::{
    path::Path,
    process::Stdio,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader},
    process::{Child, Command},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;

/// 行回调返回 true 表示该行已被消费，不再进入捕获输出。
/// 进度与逐包探测输出因此不占用捕获内存。
pub type LineCallback = Arc<dyn Fn(&str) -> bool + Send + Sync>;
const OUTPUT_LIMIT: usize = 16 * 1024 * 1024;
const READ_BUFFER: usize = 64 * 1024;
/// 停止进程后等待管道关闭的上限。逃逸进程组的后代不能无限占住执行槽。
const DRAIN_LIMIT: Duration = Duration::from_secs(5);

pub struct CommandOutput {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

#[derive(Default)]
pub struct RunOptions {
    pub on_line: Option<LineCallback>,
    /// 经监督器写入工具标准输入。短期媒体地址因此不落盘。
    pub input: Option<Arc<[u8]>>,
    /// 双管道持续无输出超过该时长即停止进程，返回可重试网络错误。
    pub idle_timeout: Option<Duration>,
}

pub async fn run(
    program: &Path,
    args: &[String],
    cancel: &CancellationToken,
    on_line: Option<LineCallback>,
) -> AppResult<CommandOutput> {
    run_with(
        program,
        args,
        cancel,
        RunOptions {
            on_line,
            ..RunOptions::default()
        },
    )
    .await
}

pub async fn run_with(
    program: &Path,
    args: &[String],
    cancel: &CancellationToken,
    options: RunOptions,
) -> AppResult<CommandOutput> {
    check_cancel(cancel)?;
    if !program.is_absolute() || !program.is_file() {
        return Err(AppError::new(
            "tool_missing",
            "应用内下载工具缺失，请重新准备工具并构建应用",
            false,
        ));
    }
    let executable = std::env::current_exe().map_err(io_error)?;
    let mut child = Command::new(executable)
        .arg("--alldown-supervise")
        .arg(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(io_error)?;
    // Child::wait 会关闭其 stdin，单独持有管道以维持监督器生命期。
    let mut parent_pipe = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let started = Instant::now();
    let activity = Arc::new(AtomicU64::new(0));
    let stdout_task = tokio::spawn(read_output(
        stdout,
        options.on_line.clone(),
        Some((started, activity.clone())),
    ));
    let stderr_task = tokio::spawn(read_output(
        stderr,
        options.on_line,
        Some((started, activity.clone())),
    ));
    // 监督器先读完整帧再启动工具，因此写入不会与工具输出互相阻塞。
    let frame = super::supervise::frame(options.input.as_deref());
    let delivered = tokio::select! {
        result = parent_pipe.write_all(&frame) => result.is_ok(),
        _ = cancel.cancelled() => false,
    };
    if !delivered {
        drop(parent_pipe);
        stop(&mut child, stdout_task, stderr_task).await;
        return Err(if cancel.is_cancelled() {
            cancelled()
        } else {
            internal_error()
        });
    }
    let mut check = tokio::time::interval(Duration::from_secs(1));
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let status = loop {
        tokio::select! {
            result = child.wait() => break result.map_err(io_error)?,
            _ = cancel.cancelled() => {
                drop(parent_pipe);
                stop(&mut child, stdout_task, stderr_task).await;
                return Err(cancelled());
            }
            _ = check.tick(), if options.idle_timeout.is_some() => {
                let limit = options.idle_timeout.expect("guarded idle timeout");
                let idle = started.elapsed().saturating_sub(Duration::from_millis(activity.load(Ordering::Relaxed)));
                if idle >= limit {
                    drop(parent_pipe);
                    stop(&mut child, stdout_task, stderr_task).await;
                    return Err(stalled(limit));
                }
            }
        }
    };
    drop(parent_pipe);
    let stdout = drain(stdout_task).await?;
    let stderr = drain(stderr_task).await?;
    Ok(CommandOutput {
        stdout,
        stderr,
        code: status.code().unwrap_or(1),
    })
}

/// 关闭父管道后监督器终止进程组；这里只做有界等待。
async fn stop(
    child: &mut Child,
    stdout_task: JoinHandle<AppResult<String>>,
    stderr_task: JoinHandle<AppResult<String>>,
) {
    let _ = tokio::time::timeout(DRAIN_LIMIT, child.wait()).await;
    for task in [stdout_task, stderr_task] {
        let _ = join_bounded(task, DRAIN_LIMIT).await;
    }
}
async fn drain(task: JoinHandle<AppResult<String>>) -> AppResult<String> {
    // 工具已退出但后代仍持有管道时，放弃剩余输出而不是占住执行槽。
    join_bounded(task, DRAIN_LIMIT)
        .await
        .unwrap_or_else(|| Err(internal_error()))
}
/// 有界等待读取任务。超时即中止任务并返回 None，管道读取不会无限期占住执行。
async fn join_bounded(
    task: JoinHandle<AppResult<String>>,
    limit: Duration,
) -> Option<AppResult<String>> {
    let abort = task.abort_handle();
    match tokio::time::timeout(limit, task).await {
        Ok(joined) => Some(joined.unwrap_or_else(|_| Err(internal_error()))),
        Err(_) => {
            abort.abort();
            None
        }
    }
}

async fn read_output<R: AsyncRead + Unpin>(
    reader: R,
    on_line: Option<LineCallback>,
    activity: Option<(Instant, Arc<AtomicU64>)>,
) -> AppResult<String> {
    let mut reader = BufReader::with_capacity(READ_BUFFER, reader);
    let mut output = String::new();
    let mut current_line = Vec::new();
    let mut oversized = false;
    loop {
        let buffer = reader.fill_buf().await.map_err(io_error)?;
        if buffer.is_empty() {
            break;
        }
        if let Some((started, last)) = &activity {
            last.store(started.elapsed().as_millis() as u64, Ordering::Relaxed);
        }
        let count = buffer
            .iter()
            .position(|byte| *byte == b'\n')
            .map(|index| index + 1)
            .unwrap_or(buffer.len());
        let newline = buffer[count - 1] == b'\n';
        if current_line.len() + count > OUTPUT_LIMIT {
            oversized = true;
            current_line.clear();
        }
        if !oversized {
            current_line.extend_from_slice(&buffer[..count]);
        }
        reader.consume(count);
        if newline {
            if oversized {
                output.clear();
                output.push_str("工具输出超过单行大小限制\n");
            } else {
                append_line(&mut output, &current_line, &on_line);
            }
            current_line.clear();
            oversized = false;
        }
    }
    if !current_line.is_empty() {
        append_line(&mut output, &current_line, &on_line);
    }
    Ok(output)
}
fn append_line(output: &mut String, bytes: &[u8], on_line: &Option<LineCallback>) {
    let line = String::from_utf8_lossy(bytes);
    let line = line.trim_end_matches(['\r', '\n']);
    if on_line.as_ref().is_some_and(|callback| callback(line)) {
        return;
    }
    if output.len() + line.len() + 1 > OUTPUT_LIMIT {
        output.clear();
    }
    output.push_str(line);
    output.push('\n');
}

pub fn check_cancel(cancel: &CancellationToken) -> AppResult<()> {
    if cancel.is_cancelled() {
        Err(cancelled())
    } else {
        Ok(())
    }
}
pub fn cancelled() -> AppError {
    AppError::new("cancelled", "本次执行已停止", false)
}
fn internal_error() -> AppError {
    AppError::new("process_failed", "工具输出读取失败", true)
}
fn stalled(limit: Duration) -> AppError {
    AppError::new(
        "network_error",
        format!(
            "下载连续 {} 秒没有进展，已停止进程，将保留下载材料重试",
            limit.as_secs()
        ),
        true,
    )
}

pub fn io_error(error: std::io::Error) -> AppError {
    match error.raw_os_error() {
        Some(libc::ENOSPC) => AppError::new("disk_full", "磁盘空间不足，请释放空间后重试", false),
        Some(libc::EACCES) | Some(libc::EPERM) => AppError::new(
            "permission_denied",
            "无法写入所选目录，请检查文件访问权限",
            false,
        ),
        _ => AppError::new(
            "file_io",
            format!(
                "文件操作失败（系统代码 {}）",
                error.raw_os_error().unwrap_or(0)
            ),
            false,
        ),
    }
}

pub fn classify(stderr: &str, code: i32) -> AppError {
    let text = stderr.to_lowercase();
    if text.contains("no space left") {
        return AppError::new("disk_full", "磁盘空间不足，请释放空间后重试", false);
    }
    if text.contains("permission denied") {
        return AppError::new(
            "permission_denied",
            "无法写入所选目录，请检查文件访问权限",
            false,
        );
    }
    if has_http_status(&text, 429) || text.contains("too many requests") {
        let mut error = AppError::new(
            "rate_limited",
            "来源暂时限流，队列将降低并发并等待后重试",
            true,
        );
        error.retry_after_secs = Some(60);
        return error;
    }
    if text.contains("drm")
        || text.contains("encrypted with")
        || text.contains("unsupported encryption")
    {
        return AppError::new(
            "protected_media",
            "该媒体使用当前引擎不支持的保护方式",
            false,
        );
    }
    if text.contains("sign in")
        || text.contains("login required")
        || text.contains("cookies") && text.contains("expired")
        || has_http_status(&text, 401)
    {
        return AppError::new("login_required", "登录已失效，请重新登录后继续", false);
    }
    if has_http_status(&text, 403) || text.contains("forbidden") {
        if text.contains("expired") || text.contains("signature") {
            return AppError::new(
                "signature_expired",
                "播放地址已过期，将重新解析来源页",
                true,
            );
        }
        return AppError::new(
            "access_denied",
            "来源拒绝访问，请检查课程权限或重新解析页面",
            false,
        );
    }
    if text.contains("requested format is not available")
        || text.contains("does not contain any streams")
    {
        return AppError::new(
            "format_unavailable",
            "该资源没有所选模式需要的音视频轨",
            false,
        );
    }
    if text.contains("unsupported url") {
        return AppError::new("unsupported_source", "当前引擎无法识别此媒体地址", false);
    }
    if text.contains("bytes missing")
        || text.contains("incomplete read")
        || text.contains("incompleteread")
        || text.contains("more expected")
        || text.contains("remote end closed")
        || text.contains("timed out")
        || text.contains("unexpected_eof_while_reading")
        || text.contains("connection")
        || text.contains("network")
        || text.contains("temporary failure")
        || text.contains("http error 5")
    {
        return AppError::new(
            "network_error",
            format!("网络访问失败，将保留下载材料重试。{}", safe_summary(stderr)),
            true,
        );
    }
    if text.contains("fragment")
        && (text.contains("not found")
            || text.contains("unable to download")
            || text.contains("failed"))
    {
        return AppError::new(
            "fragment_unavailable",
            format!("媒体分片不可用，已停止本次下载。{}", safe_summary(stderr)),
            true,
        );
    }
    if code == 126 {
        return AppError::new(
            "tool_unavailable",
            "下载工具无法启动，请检查应用工具包或架构",
            false,
        );
    }
    AppError::new(
        "engine_failed",
        format!(
            "媒体工具执行失败（退出码 {code}）。{}",
            safe_summary(stderr)
        ),
        false,
    )
}

fn has_http_status(text: &str, status: u16) -> bool {
    [
        "http error",
        "http",
        "status",
        "status code",
        "response code",
        "returned",
    ]
    .iter()
    .any(|prefix| text.contains(&format!("{prefix} {status}")))
}
fn safe_summary(stderr: &str) -> String {
    let line = stderr
        .lines()
        .rev()
        .find(|line| line.contains("ERROR:"))
        .or_else(|| stderr.lines().rev().find(|line| !line.trim().is_empty()))
        .unwrap_or("工具未提供详细原因");
    let lower_line = line.to_ascii_lowercase();
    if [
        "cookie",
        "authorization",
        "token",
        "signature",
        "sign=",
        "password",
    ]
    .iter()
    .any(|key| lower_line.contains(key))
    {
        return "工具返回包含授权参数的错误，敏感详情已隐藏".into();
    }
    let summary = line
        .split_whitespace()
        .map(|word| {
            let lower = word.to_ascii_lowercase();
            if word.contains("://")
                || [
                    "cookie",
                    "authorization",
                    "token",
                    "signature",
                    "sign=",
                    "password",
                ]
                .iter()
                .any(|key| lower.contains(key))
            {
                "[敏感参数已隐藏]"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    summary.chars().take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn oversized_output_line_is_drained_with_bounded_memory() {
        let mut bytes = vec![b'x'; OUTPUT_LIMIT + 32];
        bytes.push(b'\n');
        let output = read_output(bytes.as_slice(), None, None).await.unwrap();
        assert!(output.len() < 100);
    }
    #[tokio::test]
    async fn consumed_lines_are_not_captured() {
        let callback: LineCallback = Arc::new(|line| line.starts_with("PROGRESS"));
        let output = read_output(
            b"PROGRESS 1\nkeep\r\nPROGRESS 2\ntail".as_slice(),
            Some(callback),
            None,
        )
        .await
        .unwrap();
        assert_eq!(output, "keep\ntail\n");
    }
    #[tokio::test]
    async fn reader_held_open_by_escaped_descendant_is_aborted() {
        struct Dropped(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        // 写端一直存活，模拟逃逸进程组的后代持有管道。
        let (_writer, reader) = tokio::io::duplex(64);
        let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let guard = Dropped(dropped.clone());
        let task = tokio::spawn(async move {
            let _guard = guard;
            read_output(reader, None, None).await
        });
        let started = Instant::now();
        assert!(join_bounded(task, Duration::from_millis(50))
            .await
            .is_none());
        assert!(started.elapsed() < Duration::from_secs(2));
        for _ in 0..100 {
            if dropped.load(Ordering::SeqCst) {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(dropped.load(Ordering::SeqCst), "超时后读取任务必须被中止");
        let finished = tokio::spawn(async { Ok(String::from("done")) });
        assert_eq!(
            join_bounded(finished, Duration::from_secs(1))
                .await
                .unwrap()
                .unwrap(),
            "done"
        );
    }
    #[test]
    fn diagnostics_hide_urls_and_authorization_material() {
        let message = safe_summary("ERROR: request https://example.test/v?sign=private failed");
        assert!(!message.contains("private"));
        assert!(!safe_summary("ERROR: Authorization: Bearer secret").contains("secret"));
        assert!(safe_summary("ERROR: connection timed out").contains("timed out"));
    }
    #[test]
    fn byte_counts_are_not_http_status_codes() {
        assert_eq!(
            classify("ERROR: 524288 bytes read, 4034235 more expected", 1).code,
            "network_error"
        );
        assert_eq!(
            classify("ERROR: 429123 bytes missing", 1).code,
            "network_error"
        );
    }
    #[test]
    fn interrupted_tls_is_retryable_without_disabling_verification() {
        let error = classify(
            "ERROR: [SSL: UNEXPECTED_EOF_WHILE_READING] EOF occurred in violation of protocol",
            1,
        );
        assert_eq!(error.code, "network_error");
        assert!(error.retryable);
        assert!(!classify("ERROR: certificate verify failed", 1).retryable);
    }
    #[test]
    fn errors_keep_authorization_separate_from_rate_limit() {
        assert_eq!(
            classify("HTTP Error 403 Forbidden", 1).code,
            "access_denied"
        );
        assert_eq!(
            classify("HTTP Error 403 signature expired", 1).code,
            "signature_expired"
        );
        assert_eq!(classify("HTTP Error 429", 1).retry_after_secs, Some(60));
        assert!(!classify("DRM protected", 1).retryable);
    }
}
