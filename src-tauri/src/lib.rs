// [INPUT]: 依赖 Tauri、平台解析器与持久队列。
// [OUTPUT]: 构建桌面应用并协调启动恢复和限时退出回收。
// [POS]: 后端组合根，唯一连接 UI 命令与业务模块的位置。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
mod adapters;
pub mod browser;
pub mod commands;
pub mod engine;
mod gallery;
pub mod generic;
mod links;
pub mod models;
pub mod queue;
pub mod resolver;
pub mod tools;
pub mod xiaoe;

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;
use tauri::Manager;

// 退出回收的上限。工具进程由监督器跟随父进程退出，超时后放弃等待也不会遗留子进程。
const QUEUE_SHUTDOWN_DEADLINE: Duration = Duration::from_secs(12);
const BROWSER_SHUTDOWN_DEADLINE: Duration = Duration::from_secs(5);

pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter("alldown_lib=info")
        .with_target(false)
        .init();
    let app = tauri::Builder::default()
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            #[cfg(debug_assertions)]
            let resource_dir =
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/tools");
            #[cfg(not(debug_assertions))]
            let resource_dir = app.path().resource_dir()?.join("resources/tools");
            let tools = tools::Tools::from_directory(resource_dir);
            let browser = Arc::new(browser::Browser::new(data_dir.clone()));
            let resolver = Arc::new(resolver::Resolver::new(browser, tools.clone()));
            let defaults = models::Settings {
                output_directory: app
                    .path()
                    .download_dir()?
                    .join("AllDown")
                    .display()
                    .to_string(),
                auto_concurrency: true,
                max_concurrency: 4,
            };
            let queue = tauri::async_runtime::block_on(async {
                let queue = queue::Queue::new(data_dir, tools, resolver.clone(), defaults)?;
                queue.start();
                Ok::<_, models::AppError>(queue)
            })?;
            app.manage(commands::AppState {
                queue,
                resolver,
                import: Default::default(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::resolve_link,
            commands::cancel_resolve,
            commands::preview_image,
            commands::create_tasks,
            commands::get_snapshot,
            commands::task_action,
            commands::clear_tasks,
            commands::update_settings,
            commands::choose_output_directory,
            commands::open_task_output,
            commands::get_tool_status,
            commands::get_browser_status,
            commands::open_login,
            commands::resume_waiting_login,
        ])
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(error) => {
            tracing::error!("application initialization failed: {error}");
            rfd::MessageDialog::new()
                .set_title("AllDown 启动失败")
                .set_description(format!("无法初始化本机应用数据。\n{error}"))
                .set_level(rfd::MessageLevel::Error)
                .show();
            return;
        }
    };
    let exiting = Arc::new(AtomicBool::new(false));
    app.run(move |handle, event| {
        if let tauri::RunEvent::ExitRequested { api, .. } = event {
            if !exiting.swap(true, Ordering::SeqCst) {
                api.prevent_exit();
                let handle = handle.clone();
                let queue = handle.state::<commands::AppState>().queue.clone();
                let browser = handle
                    .state::<commands::AppState>()
                    .resolver
                    .browser
                    .clone();
                tauri::async_runtime::spawn(async move {
                    if tokio::time::timeout(QUEUE_SHUTDOWN_DEADLINE, queue.shutdown())
                        .await
                        .is_err()
                    {
                        tracing::warn!("队列未在期限内停止，强制退出");
                    }
                    match tokio::time::timeout(
                        BROWSER_SHUTDOWN_DEADLINE,
                        browser.shutdown_background(),
                    )
                    .await
                    {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => tracing::warn!(code = %error.code, "后台浏览器无法关闭"),
                        Err(_) => tracing::warn!("后台浏览器未在期限内关闭"),
                    }
                    handle.exit(0);
                });
            }
        }
    });
}
