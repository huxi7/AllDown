// [INPUT]: 接收导入文案或稳定资源文件与隔离数据目录。
// [OUTPUT]: 通过正式解析器和队列执行本机验收，输出无凭证状态。
// [POS]: 真实端到端验收入口，与桌面应用共用业务实现。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
use alldown_lib::{
    browser::Browser, engine::supervise, models::*, queue::Queue, resolver::Resolver, tools::Tools,
};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

fn main() {
    supervise::maybe_run();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    if let Err(error) = runtime.block_on(run()) {
        eprintln!("{} {}", error.code, error.message);
        std::process::exit(1);
    }
}

async fn run() -> AppResult<()> {
    let args: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf();
    let tools = Tools::from_directory(root.join("src-tauri/resources/tools"));
    tools.validate()?;
    let user_data = PathBuf::from(std::env::var("HOME").unwrap())
        .join("Library/Application Support/local.alldown.app");
    let resolver = Arc::new(Resolver::new(
        Arc::new(Browser::new(user_data)),
        tools.clone(),
    ));
    let import = args.get(1).map(String::as_str) == Some("import");
    let mut resolved = None;
    if import || args.get(1).map(String::as_str) == Some("resolve") {
        let url = args.get(2).expect("resolve URL OUTPUT");
        let result = resolver
            .catalog(&ResolveRequest {
                url: url.clone(),
                session_ref: None,
                request_id: "acceptance".into(),
            })
            .await?;
        if import {
            resolved = Some(
                result
                    .items
                    .into_iter()
                    .filter(|i| i.available)
                    .collect::<Vec<_>>(),
            );
        } else {
            std::fs::write(
                args.get(3).expect("output"),
                serde_json::to_vec_pretty(&result).unwrap(),
            )
            .unwrap();
            println!(
                "resolved {} items, {}",
                result.items.len(),
                result.completeness
            );
            return Ok(());
        }
    }
    let data_dir = PathBuf::from(args.get(3).expect("run|resume ITEMS DATA_DIR OUTPUT_DIR"));
    let output_dir = PathBuf::from(args.get(4).expect("output directory"));
    let settings = Settings {
        output_directory: output_dir.display().to_string(),
        auto_concurrency: true,
        max_concurrency: 4,
    };
    let queue = Queue::new(data_dir, tools, resolver, settings)?;
    if import || args.get(1).map(String::as_str) == Some("run") {
        let items = if let Some(items) = resolved {
            items
        } else {
            let raw: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&args[2]).unwrap()).unwrap();
            let items: Vec<ResolvedItem> = if raw.is_array() {
                serde_json::from_value(raw).unwrap()
            } else if raw.get("items").is_some() {
                serde_json::from_value(raw["items"].clone()).unwrap()
            } else {
                vec![serde_json::from_value(raw).unwrap()]
            };
            items
        };
        let modes = match args.get(5).map(String::as_str) {
            Some("audio") => vec![OutputMode::Audio],
            Some("video") => vec![OutputMode::Video],
            _ => vec![OutputMode::Video, OutputMode::Audio],
        };
        for mode in modes {
            queue
                .create_tasks(
                    items.clone(),
                    OutputSpec {
                        mode,
                        directory: output_dir.display().to_string(),
                        quality: "best".into(),
                        audio_format: "m4a".into(),
                        audio_quality: "original".into(),
                    },
                )
                .await?;
        }
    }
    queue.start();
    let started = Instant::now();
    let mut previous = String::new();
    loop {
        let snapshot = queue.snapshot().await?;
        let report = snapshot
            .tasks
            .iter()
            .map(|t| {
                format!(
                    "{} {:?} {}MiB {}",
                    &t.id[..8],
                    t.state,
                    t.downloaded_bytes / 1048576,
                    t.error.as_ref().map(|e| e.code.as_str()).unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join(" | ");
        if report != previous {
            println!("{}s {}", started.elapsed().as_secs(), report);
            previous = report;
        }
        if snapshot.tasks.iter().all(|t| {
            matches!(
                t.state,
                TaskState::Completed
                    | TaskState::Failed
                    | TaskState::Cancelled
                    | TaskState::WaitingLogin
            )
        }) {
            let failures = snapshot
                .tasks
                .iter()
                .any(|t| t.state != TaskState::Completed);
            std::fs::create_dir_all(&output_dir).unwrap();
            std::fs::write(
                output_dir.join("acceptance.json"),
                serde_json::to_vec_pretty(&snapshot).unwrap(),
            )
            .unwrap();
            queue.shutdown().await;
            if failures {
                return Err(AppError::new(
                    "acceptance_failed",
                    "部分任务未完成，查看验收快照。",
                    false,
                ));
            }
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(7200) {
            queue.shutdown().await;
            return Err(AppError::new(
                "acceptance_timeout",
                "验收达到两小时边界。",
                false,
            ));
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}
