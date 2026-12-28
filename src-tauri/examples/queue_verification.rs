// [INPUT]: 接收受控 HTTP 源地址与隔离验收目录。
// [OUTPUT]: 验证真实工具执行、并发、退避、暂停、崩溃与重启恢复。
// [POS]: 共用正式 Queue 与 engine 的命令行验收入口。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use alldown_lib::{engine::supervise, models::*, queue::Queue, tools::Tools};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::io::{AsyncBufReadExt, BufReader};

struct FixtureResolver;
#[async_trait::async_trait]
impl MediaResolver for FixtureResolver {
    async fn resolve_media(&self, item: &ResolvedItem, _: &OutputSpec) -> AppResult<Delivery> {
        Ok(Delivery::Page(MediaSource {
            url: item.source_url.clone(),
            headers: BTreeMap::new(),
            is_live: false,
        }))
    }
}
fn main() {
    supervise::maybe_run();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    if let Err(error) = runtime.block_on(run()) {
        eprintln!("{} {}", error.code, error.message);
        std::process::exit(1);
    }
}
fn tools() -> Tools {
    Tools::from_directory(
        std::env::var_os("ALLDOWN_TEST_TOOL_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/tools")),
    )
}
fn queue(root: &Path) -> AppResult<Arc<Queue>> {
    Queue::new(
        root.join("data"),
        tools(),
        Arc::new(FixtureResolver),
        Settings {
            output_directory: root.join("outputs").display().to_string(),
            auto_concurrency: true,
            max_concurrency: 3,
        },
    )
}
fn item(base: &str, scenario: &str, id: &str) -> ResolvedItem {
    ResolvedItem {
        platform: "fixture".into(),
        shop_id: None,
        resource_id: format!("{scenario}/{id}"),
        title: format!("{scenario} {id}"),
        chapter: None,
        position: 1,
        source_url: format!("{base}/{scenario}/{id}.mp4"),
        kind: "video".into(),
        available: true,
        unavailable_reason: None,
        duration_seconds: Some(40.0),
        estimated_size_bytes: None,
        audio_bitrate_kbps: None,
        video_sizes: Default::default(),
        video_heights: Default::default(),
        locked_formats: Default::default(),
    }
}
fn output(root: &Path, mode: OutputMode) -> OutputSpec {
    OutputSpec {
        mode,
        directory: root.join("outputs").display().to_string(),
        quality: "best".into(),
        audio_format: "m4a".into(),
        audio_quality: "original".into(),
    }
}
fn fail(message: &str) -> AppError {
    AppError::new("verification_failed", message, false)
}
async fn until<F>(queue: &Queue, condition: F, timeout: u64) -> AppResult<QueueSnapshot>
where
    F: Fn(&QueueSnapshot) -> bool,
{
    let start = Instant::now();
    loop {
        let snapshot = queue.snapshot().await?;
        if let Some(task) = snapshot
            .tasks
            .iter()
            .find(|task| task.state == TaskState::Failed)
        {
            return Err(task.error.clone().unwrap_or_else(|| fail("任务失败")));
        }
        if condition(&snapshot) {
            return Ok(snapshot);
        }
        if start.elapsed() > Duration::from_secs(timeout) {
            return Err(fail("验收等待超时"));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}
async fn complete(queue: &Queue) -> AppResult<QueueSnapshot> {
    until(
        queue,
        |snapshot| {
            snapshot
                .tasks
                .iter()
                .all(|task| task.state == TaskState::Completed)
        },
        300,
    )
    .await
}
async fn run() -> AppResult<()> {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(String::as_str).unwrap_or("run");
    let base = args.get(2).ok_or_else(|| fail("用法 run URL ROOT"))?;
    let root = PathBuf::from(args.get(3).ok_or_else(|| fail("缺少隔离目录"))?);
    if !root.is_absolute() {
        return Err(fail("隔离目录必须绝对路径"));
    }
    tools().validate()?;
    std::fs::create_dir_all(&root).unwrap();
    if mode == "hls" {
        return hls_verification(base, &root).await;
    }
    if mode == "crash-run" {
        return crash_child(base, &root).await;
    }
    let mut reports = Vec::new();

    let normal_root = root.join("normal");
    let normal = queue(&normal_root)?;
    normal
        .create_tasks(
            vec![item(base, "normal", "a"), item(base, "normal", "b")],
            output(&normal_root, OutputMode::Video),
        )
        .await?;
    normal
        .create_tasks(
            vec![item(base, "normal", "c")],
            output(&normal_root, OutputMode::Audio),
        )
        .await?;
    normal.start();
    let start = Instant::now();
    let mut maximum_downloading = 0;
    let mut maximum_target = 0;
    loop {
        let snapshot = normal.snapshot().await?;
        maximum_downloading = maximum_downloading.max(
            snapshot
                .tasks
                .iter()
                .filter(|task| task.state == TaskState::Downloading)
                .count(),
        );
        maximum_target = maximum_target.max(snapshot.scheduler.target_concurrency);
        if let Some(error) = snapshot.tasks.iter().find_map(|task| {
            task.error
                .as_ref()
                .filter(|_| task.state == TaskState::Failed)
        }) {
            return Err(error.clone());
        }
        if snapshot
            .tasks
            .iter()
            .all(|task| task.state == TaskState::Completed)
        {
            break;
        }
        if start.elapsed() > Duration::from_secs(300) {
            return Err(fail("并发场景超时"));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    if maximum_downloading < 2 || maximum_target < 3 {
        return Err(fail("未观察到多任务并发与自动增加"));
    }
    reports.push(serde_json::json!({"case":"concurrency", "max_downloading":maximum_downloading, "max_target":maximum_target, "seconds":start.elapsed().as_secs_f64(), "snapshot":normal.snapshot().await?}));
    std::fs::write(
        root.join("normal-stage.json"),
        serde_json::to_vec_pretty(reports.last().unwrap()).unwrap(),
    )
    .unwrap();
    normal.shutdown().await;
    println!(
        "concurrency passed, {maximum_downloading} simultaneous downloads, target {maximum_target}"
    );

    let pause_root = root.join("pause");
    let paused = queue(&pause_root)?;
    let task = paused
        .create_tasks(
            vec![item(base, "pause", "a")],
            output(&pause_root, OutputMode::Audio),
        )
        .await?
        .remove(0);
    paused.start();
    until(
        &paused,
        |snapshot| snapshot.tasks[0].downloaded_bytes > 131072,
        120,
    )
    .await?;
    paused.action(&task.id, "pause").await?;
    until(&paused, |snapshot| snapshot.scheduler.active_tasks == 0, 10).await?;
    paused.shutdown().await;
    drop(paused);
    let resumed = queue(&pause_root)?;
    let restored = resumed.snapshot().await?;
    if restored.tasks[0].state != TaskState::Paused
        || restored.tasks[0].output.mode != OutputMode::Audio
    {
        return Err(fail("重启没有保留暂停与音频选择"));
    }
    resumed.action(&task.id, "resume").await?;
    resumed.start();
    let result = complete(&resumed).await?;
    reports.push(serde_json::json!({"case":"pause_restart_resume", "snapshot":result}));
    std::fs::write(
        root.join("pause-stage.json"),
        serde_json::to_vec_pretty(reports.last().unwrap()).unwrap(),
    )
    .unwrap();
    resumed.shutdown().await;
    println!("pause, restart and resume passed");

    let cancel_root = root.join("cancel");
    let cancelled = queue(&cancel_root)?;
    let task = cancelled
        .create_tasks(
            vec![item(base, "cancel", "a")],
            output(&cancel_root, OutputMode::Video),
        )
        .await?
        .remove(0);
    cancelled.start();
    until(
        &cancelled,
        |snapshot| snapshot.tasks[0].downloaded_bytes > 131072,
        120,
    )
    .await?;
    cancelled.action(&task.id, "cancel").await?;
    until(
        &cancelled,
        |snapshot| snapshot.scheduler.active_tasks == 0,
        10,
    )
    .await?;
    let snapshot = cancelled.snapshot().await?;
    if snapshot.tasks[0].state != TaskState::Cancelled
        || Path::new(&task.temp_dir).exists()
        || snapshot.tasks[0].final_path.is_some()
    {
        return Err(fail("取消后的文件状态不一致"));
    }
    reports.push(serde_json::json!({"case":"cancel", "snapshot":snapshot}));
    std::fs::write(
        root.join("cancel-stage.json"),
        serde_json::to_vec_pretty(reports.last().unwrap()).unwrap(),
    )
    .unwrap();
    cancelled.shutdown().await;
    println!("cancellation passed");

    let rate_root = root.join("rate");
    let rate = queue(&rate_root)?;
    rate.create_tasks(
        vec![item(base, "rate", "a")],
        output(&rate_root, OutputMode::Video),
    )
    .await?;
    rate.start();
    let waiting = until(
        &rate,
        |snapshot| snapshot.tasks[0].state == TaskState::RetryWait,
        120,
    )
    .await?;
    let error = waiting.tasks[0]
        .error
        .as_ref()
        .ok_or_else(|| fail("缺少限流错误"))?;
    if error.code != "rate_limited"
        || error.retry_after_secs != Some(2)
        || waiting.scheduler.target_concurrency != 1
    {
        return Err(fail("未读取 Retry-After 或未降低并发"));
    }
    let completed = complete(&rate).await?;
    reports.push(
        serde_json::json!({"case":"429_retry_after", "waiting":waiting, "completed":completed}),
    );
    std::fs::write(
        root.join("rate-stage.json"),
        serde_json::to_vec_pretty(reports.last().unwrap()).unwrap(),
    )
    .unwrap();
    rate.shutdown().await;
    println!("429, Retry-After and recovery passed");

    let disconnect_root = root.join("disconnect");
    let disconnected = queue(&disconnect_root)?;
    disconnected
        .create_tasks(
            vec![item(base, "disconnect", "a")],
            output(&disconnect_root, OutputMode::Video),
        )
        .await?;
    disconnected.start();
    let result = complete(&disconnected).await?;
    // 传输层重试可在同一次队列执行内完成，服务端 Range 记录验证续传。
    reports.push(serde_json::json!({"case":"disconnect_resume", "snapshot":result}));
    std::fs::write(
        root.join("disconnect-stage.json"),
        serde_json::to_vec_pretty(reports.last().unwrap()).unwrap(),
    )
    .unwrap();
    disconnected.shutdown().await;
    println!("disconnect and resume passed");

    let crash_root = root.join("crash");
    let mut child = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args(["crash-run", base, &crash_root.display().to_string()])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut lines = BufReader::new(stdout).lines();
    tokio::time::timeout(Duration::from_secs(120), async {
        while let Some(line) = lines.next_line().await.unwrap() {
            if line == "READY" {
                return;
            }
        }
        panic!("crash child ended early");
    })
    .await
    .map_err(|_| fail("崩溃子进程未开始下载"))?;
    child.kill().await.unwrap();
    child.wait().await.unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    let stats: serde_json::Value = reqwest::get(format!("{base}/stats"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    if stats["active"]["crash"].as_i64().unwrap_or(0) != 0 {
        return Err(fail("父进程强制退出后仍有下载进程写入"));
    }
    let recovered = queue(&crash_root)?;
    let snapshot = recovered.snapshot().await?;
    if snapshot.tasks[0].state != TaskState::Queued {
        return Err(fail("崩溃后任务没有恢复排队"));
    }
    recovered.start();
    let result = complete(&recovered).await?;
    reports.push(serde_json::json!({"case":"forced_exit_recovery", "snapshot":result}));
    recovered.shutdown().await;
    println!("forced exit, child supervision and restart passed");

    let stats: serde_json::Value = reqwest::get(format!("{base}/stats"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let ranges = stats["requests"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|request| request["range_start"].as_u64().unwrap_or(0) > 0)
        .count();
    if ranges < 3 {
        return Err(fail("没有观察到暂停、断连与崩溃后的 Range 续传"));
    }
    let report = serde_json::json!({"passed":true, "cases":reports, "server":stats, "range_requests":ranges});
    std::fs::write(
        root.join("verification.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    println!(
        "verification passed, evidence {}",
        root.join("verification.json").display()
    );
    Ok(())
}
async fn crash_child(base: &str, root: &Path) -> AppResult<()> {
    let queue = queue(root)?;
    queue
        .create_tasks(
            vec![item(base, "crash", "a")],
            output(root, OutputMode::Video),
        )
        .await?;
    queue.start();
    until(
        &queue,
        |snapshot| snapshot.tasks[0].downloaded_bytes > 262144,
        120,
    )
    .await?;
    println!("READY");
    std::future::pending::<()>().await;
    Ok(())
}

async fn hls_verification(base: &str, root: &Path) -> AppResult<()> {
    let queue = queue(root)?;
    let mut good = item(base, "hls", "good");
    good.source_url = format!("{base}/hls/good/index.m3u8");
    for mode in [OutputMode::Video, OutputMode::Audio] {
        queue
            .create_tasks(vec![good.clone()], output(root, mode))
            .await?;
    }
    for format in ["original", "mp3"] {
        let mut spec = output(root, OutputMode::Audio);
        spec.audio_format = format.into();
        queue.create_tasks(vec![good.clone()], spec).await?;
    }
    queue.start();
    let good_snapshot = complete(&queue).await?;
    let mut missing = item(base, "hls", "missing");
    missing.source_url = format!("{base}/hls/missing/index.m3u8");
    let task = queue
        .create_tasks(vec![missing], output(root, OutputMode::Video))
        .await?
        .remove(0);
    let start = Instant::now();
    let rejected = loop {
        let snapshot = queue.snapshot().await?;
        let failed = snapshot
            .tasks
            .iter()
            .find(|record| record.id == task.id)
            .unwrap();
        if failed.state == TaskState::Completed {
            return Err(fail("缺失分片错误地生成了成功成品"));
        }
        if matches!(failed.state, TaskState::Failed | TaskState::RetryWait) {
            break failed.clone();
        }
        if start.elapsed() > Duration::from_secs(120) {
            return Err(fail("缺失分片场景超时"));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    if rejected.final_path.is_some() {
        return Err(fail("缺失分片提交了成品路径"));
    }
    queue.action(&task.id, "cancel").await?;
    queue.shutdown().await;
    std::fs::write(
        root.join("hls-verification.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"passed":true, "tools_directory":tools().yt_dlp.parent(), "good":good_snapshot, "missing_rejected":rejected}),
        )
        .unwrap(),
    )
    .unwrap();
    println!("HLS video/audio and missing-fragment rejection passed");
    Ok(())
}
