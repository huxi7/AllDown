// [INPUT]: 接收受控源地址、隔离目录与逐轨时长反例。
// [OUTPUT]: 验证逐轨完整性、本地成品恢复与扩展调度场景。
// [POS]: 与正式引擎共用入口的扩展验收，不控制图形界面。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use alldown_lib::{
    engine::{self, files, supervise},
    models::*,
    queue::Queue,
    tools::Tools,
};
use std::process::Stdio;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio_util::sync::CancellationToken;

struct TrackingResolver {
    offline: bool,
    calls: AtomicUsize,
}
#[async_trait::async_trait]
impl MediaResolver for TrackingResolver {
    async fn resolve_media(&self, item: &ResolvedItem, _: &OutputSpec) -> AppResult<Delivery> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.offline {
            return Err(AppError::new("login_required", "验收解析器禁止联网", false));
        }
        Ok(Delivery::Page(MediaSource {
            url: item.source_url.clone(),
            headers: BTreeMap::new(),
            is_live: false,
        }))
    }
}
fn main() {
    supervise::maybe_run();
    if let Err(error) = tokio::runtime::Runtime::new().unwrap().block_on(run()) {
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
fn fail(message: &str) -> AppError {
    AppError::new("verification_failed", message, false)
}
fn source(url: &str, id: &str) -> ResolvedItem {
    ResolvedItem {
        platform: "fixture".into(),
        shop_id: None,
        resource_id: id.into(),
        title: id.into(),
        chapter: None,
        position: 1,
        source_url: url.into(),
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
fn spec(root: &Path, mode: OutputMode) -> OutputSpec {
    OutputSpec {
        mode,
        directory: root.join("outputs").display().to_string(),
        quality: "best".into(),
        audio_format: "m4a".into(),
        audio_quality: "original".into(),
    }
}
fn queue(
    root: &Path,
    resolver: Arc<TrackingResolver>,
    automatic: bool,
    maximum: u32,
) -> AppResult<Arc<Queue>> {
    Queue::new(
        root.join("data"),
        tools(),
        resolver,
        Settings {
            output_directory: root.join("outputs").display().to_string(),
            auto_concurrency: automatic,
            max_concurrency: maximum,
        },
    )
}
async fn complete(queue: &Queue, seconds: u64) -> AppResult<QueueSnapshot> {
    let started = Instant::now();
    loop {
        let snapshot = queue.snapshot().await?;
        if let Some(task) = snapshot
            .tasks
            .iter()
            .find(|task| matches!(task.state, TaskState::Failed | TaskState::WaitingLogin))
        {
            return Err(task.error.clone().unwrap_or_else(|| fail("任务失败")));
        }
        if snapshot
            .tasks
            .iter()
            .all(|task| task.state == TaskState::Completed)
        {
            return Ok(snapshot);
        }
        if started.elapsed() > Duration::from_secs(seconds) {
            return Err(fail("验收等待超时"));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
fn write_report(root: &Path, name: &str, report: &serde_json::Value) {
    std::fs::create_dir_all(root).unwrap();
    std::fs::write(root.join(name), serde_json::to_vec_pretty(report).unwrap()).unwrap();
}
async fn run() -> AppResult<()> {
    let args: Vec<String> = std::env::args().collect();
    let mode = args
        .get(1)
        .ok_or_else(|| fail("用法 MODE URL ROOT [MEDIA]"))?;
    let base = args.get(2).ok_or_else(|| fail("缺少源地址"))?;
    let root = PathBuf::from(args.get(3).ok_or_else(|| fail("缺少隔离目录"))?);
    if !root.is_absolute() {
        return Err(fail("验收目录必须是绝对路径"));
    }
    if mode == "tools" {
        let status = tools().status().await;
        if status.iter().any(|tool| !tool.available) {
            return Err(fail("包内工具状态失败"));
        }
        write_report(
            &root,
            "tools.json",
            &serde_json::json!({"passed":true,"tools_directory":tools().yt_dlp.parent(),"tools":status}),
        );
        println!("all packaged tools executed successfully");
        return Ok(());
    }
    if mode == "transport" {
        return transport(base, &root).await;
    }
    if mode == "benchmark" {
        return benchmark(base, &root).await;
    }
    if mode == "processing" {
        return processing(base, &root).await;
    }
    if mode == "processing-crash-child" {
        return processing_crash_child(base, &root).await;
    }
    if mode == "duration" {
        let media = PathBuf::from(args.get(4).ok_or_else(|| fail("缺少时长反例文件"))?);
        let mut rejected = Vec::new();
        for expected in [Some(10.0), None] {
            let result = engine::export::validate(
                &media,
                &OutputMode::Video,
                expected,
                &tools(),
                &CancellationToken::new(),
            )
            .await;
            let error = result.err().ok_or_else(|| fail("短音轨错误通过验证"))?;
            if error.code != "media_incomplete" {
                return Err(error);
            }
            rejected.push(error);
        }
        write_report(
            &root,
            "duration.json",
            &serde_json::json!({"passed":true, "file":media, "expected_known_and_unknown_rejections":rejected}),
        );
        println!("short audio rejected with and without source duration");
    } else if mode == "prepared" {
        let media = PathBuf::from(args.get(4).ok_or_else(|| fail("缺少完整媒体文件"))?);
        let resolver = Arc::new(TrackingResolver {
            offline: true,
            calls: AtomicUsize::new(0),
        });
        let initial = queue(&root, resolver.clone(), true, 2)?;
        let task = initial
            .create_tasks(
                vec![source("https://offline.invalid/lesson", "offline-ready")],
                spec(&root, OutputMode::Video),
            )
            .await?
            .remove(0);
        let directory = files::prepare_directory(&task)?;
        let ready = directory.join("ready.mp4");
        std::fs::copy(media, &ready).map_err(engine::process::io_error)?;
        let prepared = files::PreparedOutput {
            path: ready.clone(),
            extension: "mp4".into(),
            bytes: std::fs::metadata(&ready).unwrap().len(),
            mode: OutputMode::Video,
            expected_duration: Some(40.0),
            integrity_version: 1,
        };
        files::remember_prepared(&task, &prepared)?;
        initial.shutdown().await;
        drop(initial);
        let restarted = queue(&root, resolver.clone(), true, 2)?;
        restarted.start();
        let result = complete(&restarted, 15).await?;
        if resolver.calls.load(Ordering::SeqCst) != 0 {
            return Err(fail("本地成品恢复调用了联网解析器"));
        }
        restarted.shutdown().await;
        write_report(
            &root,
            "prepared.json",
            &serde_json::json!({"passed":true, "resolver_calls":0, "restored_v1_ready":true, "snapshot":result}),
        );
        println!("local ready validated and committed without resolver calls");
    } else {
        return Err(fail(&format!("未知验收模式 {mode}，来源 {base}")));
    }
    Ok(())
}

async fn benchmark(base: &str, root: &Path) -> AppResult<()> {
    let client = reqwest::Client::new();
    let size = client
        .head(format!("{base}/normal/benchmark.mp4"))
        .send()
        .await
        .map_err(|_| fail("受控源不可访问"))?
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|size| *size > 0)
        .ok_or_else(|| fail("测试源缺少正数 Content-Length"))?;
    let mut reports = Vec::new();
    for (name, automatic, maximum) in [("fixed2", false, 2), ("auto3", true, 3)] {
        let directory = root.join(name);
        let queue = queue(
            &directory,
            Arc::new(TrackingResolver {
                offline: false,
                calls: AtomicUsize::new(0),
            }),
            automatic,
            maximum,
        )?;
        let items = (0..3)
            .map(|index| {
                source(
                    &format!("{base}/normal/{name}{index}.mp4"),
                    &format!("{name}{index}"),
                )
            })
            .collect();
        queue
            .create_tasks(items, spec(&directory, OutputMode::Video))
            .await?;
        let start = Instant::now();
        queue.start();
        let mut maximum_active = 0;
        let mut maximum_target = 0;
        let snapshot = loop {
            let snapshot = queue.snapshot().await?;
            maximum_active = maximum_active.max(
                snapshot
                    .tasks
                    .iter()
                    .filter(|task| task.state == TaskState::Downloading)
                    .count(),
            );
            maximum_target = maximum_target.max(snapshot.scheduler.target_concurrency);
            if let Some(task) = snapshot
                .tasks
                .iter()
                .find(|task| task.state == TaskState::Failed)
            {
                return Err(task.error.clone().unwrap_or_else(|| fail("基准下载失败")));
            }
            if snapshot
                .tasks
                .iter()
                .all(|task| task.state == TaskState::Completed)
            {
                break snapshot;
            }
            if start.elapsed() > Duration::from_secs(180) {
                return Err(fail("基准超时"));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let seconds = start.elapsed().as_secs_f64();
        let retries: u32 = snapshot
            .tasks
            .iter()
            .map(|task| task.attempts.saturating_sub(1))
            .sum();
        let report = serde_json::json!({"mode":name,"seconds":seconds,"media_input_bytes":size*3,"effective_media_bytes_per_second":(size*3) as f64 / seconds,"successes":3,"failures":0,"queue_retries":retries,"maximum_downloading":maximum_active,"maximum_target":maximum_target,"snapshot":snapshot});
        write_report(&directory, "benchmark.json", &report);
        reports.push(report);
        queue.shutdown().await;
        println!("{name} completed in {seconds:.3}s, {maximum_active} simultaneous downloads, {retries} queue retries");
    }
    write_report(
        root,
        "comparison.json",
        &serde_json::json!({"passed":true,"scope":"同一40秒H264/AAC受控文件，每连接128KiB/s，三份相同输入。结果只描述该测试源。","throughput_definition":"三个媒体输入的完整文件字节除以从排队到成品完成的耗时，不含元数据请求字节。","runs":reports}),
    );
    Ok(())
}

async fn wait_processing(queue: &Queue) -> AppResult<TaskRecord> {
    let started = Instant::now();
    loop {
        let task = queue.snapshot().await?.tasks.remove(0);
        if task.state == TaskState::Processing {
            return Ok(task);
        }
        if matches!(task.state, TaskState::Failed | TaskState::Completed) {
            return Err(fail("没有捕获到导出状态"));
        }
        if started.elapsed() > Duration::from_secs(30) {
            return Err(fail("进入导出状态超时"));
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}
async fn start_processing_case(base: &str, root: &Path) -> AppResult<Arc<Queue>> {
    let queue = queue(
        root,
        Arc::new(TrackingResolver {
            offline: false,
            calls: AtomicUsize::new(0),
        }),
        true,
        2,
    )?;
    let mut output = spec(root, OutputMode::Audio);
    output.audio_format = "mp3".into();
    queue
        .create_tasks(
            vec![source(
                &format!("{base}/hls/good/index.m3u8"),
                "processing-audio",
            )],
            output,
        )
        .await?;
    queue.start();
    Ok(queue)
}
async fn processing_crash_child(base: &str, root: &Path) -> AppResult<()> {
    let queue = start_processing_case(base, root).await?;
    wait_processing(&queue).await?;
    println!("PROCESSING");
    std::future::pending::<()>().await;
    Ok(())
}
async fn processing(base: &str, root: &Path) -> AppResult<()> {
    let cancel_root = root.join("cancel");
    let cancelled = start_processing_case(base, &cancel_root).await?;
    let observed = wait_processing(&cancelled).await?;
    cancelled.action(&observed.id, "cancel").await?;
    let started = Instant::now();
    while cancelled.snapshot().await?.scheduler.active_tasks > 0 {
        if started.elapsed() > Duration::from_secs(10) {
            return Err(fail("取消导出后进程没有停止"));
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let cancelled_snapshot = cancelled.snapshot().await?;
    if cancelled_snapshot.tasks[0].state != TaskState::Cancelled
        || cancelled_snapshot.tasks[0].final_path.is_some()
        || Path::new(&observed.temp_dir).exists()
    {
        return Err(fail("取消导出后存在成品或遗留状态"));
    }
    cancelled.shutdown().await;
    let crash_root = root.join("crash");
    let mut child = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "processing-crash-child",
            base,
            &crash_root.display().to_string(),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    tokio::time::timeout(Duration::from_secs(30), async {
        while let Some(line) = lines.next_line().await.unwrap() {
            if line == "PROCESSING" {
                return;
            }
        }
        panic!("导出子进程提前退出");
    })
    .await
    .map_err(|_| fail("子进程没有进入导出阶段"))?;
    child.kill().await.unwrap();
    child.wait().await.unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let restarted = queue(
        &crash_root,
        Arc::new(TrackingResolver {
            offline: false,
            calls: AtomicUsize::new(0),
        }),
        true,
        2,
    )?;
    let before = restarted.snapshot().await?;
    restarted.start();
    let complete = complete(&restarted, 30).await?;
    let final_path = PathBuf::from(complete.tasks[0].final_path.as_ref().unwrap());
    engine::export::validate(
        &final_path,
        &OutputMode::Audio,
        Some(40.0),
        &tools(),
        &CancellationToken::new(),
    )
    .await?;
    restarted.shutdown().await;
    write_report(
        root,
        "processing.json",
        &serde_json::json!({"passed":true,"cancel_observed_phase":observed.state,"cancelled":cancelled_snapshot,"crash_observed_phase":"processing","after_restart":before,"completed":complete}),
    );
    println!("processing cancellation and forced-exit recovery passed");
    Ok(())
}

async fn transport(base: &str, root: &Path) -> AppResult<()> {
    let queue = queue(
        root,
        Arc::new(TrackingResolver {
            offline: false,
            calls: AtomicUsize::new(0),
        }),
        true,
        2,
    )?;
    queue
        .create_tasks(
            vec![
                source(&format!("{base}/rate/retry.mp4"), "rate-retry"),
                source(&format!("{base}/disconnect/retry.mp4"), "disconnect-retry"),
            ],
            spec(root, OutputMode::Video),
        )
        .await?;
    queue.start();
    let start = Instant::now();
    let mut waiting = None;
    let result = loop {
        let snapshot = queue.snapshot().await?;
        if let Some(task) = snapshot
            .tasks
            .iter()
            .find(|task| task.state == TaskState::RetryWait)
        {
            waiting = Some(task.clone());
        }
        if let Some(task) = snapshot
            .tasks
            .iter()
            .find(|task| task.state == TaskState::Failed)
        {
            return Err(task.error.clone().unwrap_or_else(|| fail("传输回归失败")));
        }
        if snapshot
            .tasks
            .iter()
            .all(|task| task.state == TaskState::Completed)
        {
            break snapshot;
        }
        if start.elapsed() > Duration::from_secs(90) {
            return Err(fail("传输回归超时"));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let waiting = waiting.ok_or_else(|| fail("未捕获到429交回队列"))?;
    if waiting
        .error
        .as_ref()
        .and_then(|error| error.retry_after_secs)
        != Some(2)
    {
        return Err(fail("未正确读取Retry-After"));
    }
    let disconnected = result
        .tasks
        .iter()
        .find(|task| task.item.resource_id == "disconnect-retry")
        .unwrap();
    if disconnected.attempts != 1 {
        return Err(fail("单次断连没有由HttpFD传输重试恢复"));
    }
    let stats: serde_json::Value = reqwest::get(format!("{base}/stats"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let requests = stats["requests"].as_array().unwrap();
    let limited_gets = requests
        .iter()
        .filter(|request| {
            request["path"] == "/rate/retry.mp4"
                && request["method"] == "GET"
                && request["status"] == 429
        })
        .count();
    let resumed_gets = requests
        .iter()
        .filter(|request| {
            request["path"] == "/disconnect/retry.mp4"
                && request["range_start"].as_u64().unwrap_or(0) > 0
        })
        .count();
    if limited_gets != 1 || resumed_gets == 0 {
        return Err(fail("429被内部重试或断连没有Range恢复"));
    }
    queue.shutdown().await;
    write_report(
        root,
        "transport.json",
        &serde_json::json!({"passed":true,"http_retries":3,"fragment_retries":0,"rate_limited_gets":limited_gets,"internal_resume_ranges":resumed_gets,"rate_waiting":waiting,"completed":result}),
    );
    println!("HttpFD recovered disconnect within one attempt and returned 429 to queue");
    Ok(())
}
