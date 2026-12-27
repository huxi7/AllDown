// [INPUT]: 依赖统一解析器、Rust 队列与原生文件选择器。
// [OUTPUT]: 暴露导入、取消、预览、网站登录、队列与设置命令。入队返回新增数。
// [POS]: 前端与后端的窄接口，文件打开仅使用已记录的任务成品。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
use crate::{models::*, queue::Queue, resolver::Resolver};
use std::sync::Arc;
use tauri::State;
use tokio_util::sync::CancellationToken;

pub struct AppState {
    pub queue: Arc<Queue>,
    pub resolver: Arc<Resolver>,
    pub import: std::sync::Mutex<Option<(String, CancellationToken)>>,
}

#[tauri::command]
pub async fn resolve_link(
    request: ResolveRequest,
    state: State<'_, AppState>,
) -> AppResult<CatalogResult> {
    let cancel = CancellationToken::new();
    if let Some((_, prior)) = state
        .import
        .lock()
        .unwrap()
        .replace((request.request_id.clone(), cancel.clone()))
    {
        prior.cancel();
    }
    let result = tokio::select! {
        _=cancel.cancelled()=>Err(crate::engine::process::cancelled()),
        result=state.resolver.catalog(&request)=>result
    };
    state
        .import
        .lock()
        .unwrap()
        .take_if(|(id, _)| id == &request.request_id);
    result
}

#[tauri::command]
pub fn cancel_resolve(request_id: String, state: State<'_, AppState>) {
    if let Some((_, cancel)) = state
        .import
        .lock()
        .unwrap()
        .take_if(|(id, _)| id == &request_id)
    {
        cancel.cancel();
    }
}

#[tauri::command]
pub async fn create_tasks(
    items: Vec<ResolvedItem>,
    output: OutputSpec,
    state: State<'_, AppState>,
) -> AppResult<usize> {
    if items.is_empty() || items.len() > 1000 {
        return Err(AppError::new(
            "INVALID_SELECTION",
            "请选择 1 至 1000 个资源。",
            false,
        ));
    }
    for item in &items {
        crate::links::validate_item_url(item)?;
    }
    state.resolver.tools.validate()?;
    state
        .queue
        .enqueue(items, output)
        .await
        .map(|(_, added)| added)
}

#[tauri::command]
pub async fn get_snapshot(state: State<'_, AppState>) -> AppResult<QueueSnapshot> {
    state.queue.snapshot().await
}

#[tauri::command]
pub async fn task_action(
    task_id: String,
    action: String,
    state: State<'_, AppState>,
) -> AppResult<()> {
    if action == "remove" {
        return state.queue.remove(&task_id).await;
    }
    state.queue.action(&task_id, &action).await
}

#[tauri::command]
pub async fn clear_tasks(scope: String, state: State<'_, AppState>) -> AppResult<u32> {
    state.queue.clear(&scope).await
}

#[tauri::command]
pub async fn update_settings(
    settings: Settings,
    state: State<'_, AppState>,
) -> AppResult<Settings> {
    state.queue.update_settings(settings).await
}

#[tauri::command]
pub async fn choose_output_directory() -> AppResult<Option<String>> {
    Ok(rfd::AsyncFileDialog::new()
        .set_title("选择 AllDown 保存目录")
        .pick_folder()
        .await
        .map(|folder| folder.path().display().to_string()))
}

#[tauri::command]
pub async fn open_task_output(
    task_id: String,
    reveal: bool,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let snapshot = state.queue.snapshot().await?;
    let task = snapshot
        .tasks
        .iter()
        .find(|task| task.id == task_id)
        .ok_or_else(|| AppError::new("TASK_NOT_FOUND", "任务不存在。", false))?;
    let reveal = reveal || task.item.kind == "file";
    let path = task
        .final_path
        .as_ref()
        .filter(|path| task.state == TaskState::Completed && std::path::Path::new(path).is_file())
        .ok_or_else(|| AppError::new("OUTPUT_MISSING", "成品尚未生成，或文件已移动。", false))?;
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = tokio::process::Command::new("/usr/bin/open");
        if reveal {
            command.arg("-R");
        }
        command
    };
    #[cfg(not(target_os = "macos"))]
    let mut command = {
        let _ = reveal;
        tokio::process::Command::new("explorer")
    };
    command.arg(path);
    let status = command
        .status()
        .await
        .map_err(|_| AppError::new("OPEN_FAILED", "系统无法打开此文件。", false))?;
    if !status.success() {
        return Err(AppError::new("OPEN_FAILED", "系统无法打开此文件。", false));
    }
    Ok(())
}

#[tauri::command]
pub async fn get_tool_status(state: State<'_, AppState>) -> AppResult<Vec<ToolStatus>> {
    Ok(state.resolver.tools.status().await)
}

#[tauri::command]
pub async fn get_browser_status(state: State<'_, AppState>) -> AppResult<BrowserStatus> {
    Ok(state.resolver.browser.status().await)
}

#[tauri::command]
pub async fn open_login(url: String, state: State<'_, AppState>) -> AppResult<BrowserStatus> {
    let links = crate::links::extract(&url)?;
    let target = links
        .first()
        .filter(|_| links.len() == 1)
        .ok_or_else(|| AppError::new("invalid_url", "请选择一个站点登录。", false))?;
    state.resolver.gallery.clear();
    state.resolver.browser.open_login(target).await
}

#[tauri::command]
pub async fn resume_waiting_login(state: State<'_, AppState>) -> AppResult<()> {
    state.resolver.browser.finish_login().await?;
    state.resolver.gallery.clear();
    state.queue.resume_waiting_login().await
}

#[tauri::command]
pub async fn preview_image(
    source_url: String,
    resource_id: String,
    state: State<'_, AppState>,
) -> AppResult<Option<String>> {
    Ok(state
        .resolver
        .gallery
        .preview(source_url, resource_id)
        .await)
}
