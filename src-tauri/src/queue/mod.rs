// [INPUT]: 接收任务选择、媒体解析器、应用工具和持久目录；依赖 rules 的迁移表与身份键。
// [OUTPUT]: 提供导入记录和新增数、调度、快照、网站登录恢复、移除与退出。
// [POS]: 后端任务状态唯一入口，序列化数据库写入与成品提交。
//        执行体由 supervise 包裹，异常终止也释放槽位；退出等待执行与清理全部结束。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

mod adaptive;
#[cfg(test)]
mod execution_tests;
mod removal;
mod rules;
mod store;
#[cfg(test)]
mod tests;

use crate::{
    engine::{self, files, process},
    models::*,
    tools::Tools,
};
use adaptive::{Adaptive, Load};
use rules::*;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{mpsc, Mutex, Notify, Semaphore};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

struct Active {
    attempt_id: String,
    cancel: CancellationToken,
}
struct StartedGuard(Arc<Queue>);
impl Drop for StartedGuard {
    fn drop(&mut self) {
        self.0.started.store(false, Ordering::SeqCst);
    }
}
// 执行体连同 finish 与目录清理全部结束才归零。active 在 finish 开头即释放槽位，
// 不能代表清理已完成，退出流程以此计数等待。
struct ExecutionGuard(Arc<Queue>);
impl Drop for ExecutionGuard {
    fn drop(&mut self) {
        self.0.executions.fetch_sub(1, Ordering::SeqCst);
    }
}
struct Inner {
    store: store::Store,
    tasks: Vec<TaskRecord>,
    settings: Settings,
    active: HashMap<String, Active>,
    cooldowns: HashMap<String, i64>,
    adaptive: Adaptive,
    shutting_down: bool,
}
pub struct Queue {
    inner: Mutex<Inner>,
    tools: Tools,
    resolver: Arc<dyn MediaResolver>,
    notify: Notify,
    export_slots: Arc<Semaphore>,
    started: AtomicBool,
    executions: AtomicUsize,
}

impl Queue {
    pub fn new(
        data_dir: PathBuf,
        tools: Tools,
        resolver: Arc<dyn MediaResolver>,
        default_settings: Settings,
    ) -> AppResult<Arc<Self>> {
        let mut store = store::Store::open(&data_dir)?;
        let settings = store.settings()?.unwrap_or(default_settings);
        validate_settings(&settings)?;
        store.save_settings(&settings)?;
        let mut tasks = store.tasks()?;
        let mut cooldowns = store.cooldowns()?;
        for task in &mut tasks {
            if task.state == TaskState::WaitingLogin && !supports_login(&task.item) {
                task.state = TaskState::Failed;
                task.error = Some(platform_login_error());
            }
            if task.state != TaskState::Cancelled && files::recover_commit(task) {
                task.state = TaskState::Completed;
                task.progress = Some(1.0);
                task.error = None;
            } else if running(&task.state) {
                // 中断不是来源失败，归还本次启动占用的重试预算。
                task.state = TaskState::Queued;
                task.attempts = task.attempts.saturating_sub(1);
                task.attempt_id = Uuid::new_v4().to_string();
                task.resume_note = Some("上次执行中断，启动后将重新解析并尝试续传".into());
            }
            task.speed_bytes_per_sec = None;
            task.eta_seconds = None;
            if task.state == TaskState::RetryWait
                && task
                    .error
                    .as_ref()
                    .is_some_and(|error| error.code == "rate_limited")
            {
                cooldowns
                    .entry(origin(&task.item))
                    .and_modify(|value: &mut i64| {
                        *value = (*value).max(task.next_retry_at.unwrap_or(0))
                    })
                    .or_insert(task.next_retry_at.unwrap_or(0));
            }
        }
        store.save_tasks(&tasks)?;
        for task in &tasks {
            if task.state == TaskState::Completed {
                let _ = files::cleanup(task);
            }
        }
        let adaptive = Adaptive::new(&settings, now());
        Ok(Arc::new(Self {
            inner: Mutex::new(Inner {
                store,
                tasks,
                settings,
                active: HashMap::new(),
                cooldowns,
                adaptive,
                shutting_down: false,
            }),
            tools,
            resolver,
            notify: Notify::new(),
            export_slots: Arc::new(Semaphore::new(1)),
            started: AtomicBool::new(false),
            executions: AtomicUsize::new(0),
        }))
    }

    pub fn start(self: &Arc<Self>) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let queue = self.clone();
        tokio::spawn(async move {
            // 调度循环异常终止时也复位 started，避免退出流程无限等待。
            let _started = StartedGuard(queue.clone());
            loop {
                if queue.inner.lock().await.shutting_down {
                    break;
                }
                if let Err(error) = queue.tick().await {
                    tracing::error!(code = %error.code, "队列调度未能持久化");
                }
                tokio::select! { _ = tokio::time::sleep(Duration::from_secs(1)) => {}, _ = queue.notify.notified() => {} }
            }
        });
    }

    pub async fn snapshot(&self) -> AppResult<QueueSnapshot> {
        let inner = self.inner.lock().await;
        let processing = inner
            .tasks
            .iter()
            .filter(|task| task.state == TaskState::Processing)
            .count() as u32;
        Ok(QueueSnapshot {
            tasks: inner.tasks.clone(),
            settings: inner.settings.clone(),
            scheduler: SchedulerStatus {
                active_tasks: inner.active.len() as u32,
                target_concurrency: inner.adaptive.target,
                fragment_concurrency: inner.adaptive.fragments_per_task(),
                processing_tasks: processing,
                reason: inner.adaptive.reason.clone(),
                throughput_bytes_per_sec: inner.adaptive.throughput,
            },
        })
    }

    pub async fn create_tasks(
        &self,
        items: Vec<ResolvedItem>,
        output: OutputSpec,
    ) -> AppResult<Vec<TaskRecord>> {
        self.enqueue(items, output).await.map(|(tasks, _)| tasks)
    }

    // 记录按输入顺序返回。新增数只计本次事务实际写入的行。
    pub(crate) async fn enqueue(
        &self,
        items: Vec<ResolvedItem>,
        output: OutputSpec,
    ) -> AppResult<(Vec<TaskRecord>, usize)> {
        validate_output(&output)?;
        if items.is_empty() {
            return Err(AppError::new(
                "no_selection",
                "请先选择需要下载的条目",
                false,
            ));
        }
        let mut inner = self.inner.lock().await;
        if inner.shutting_down {
            return Err(AppError::new("app_closing", "应用正在退出", false));
        }
        let mut created: Vec<TaskRecord> = Vec::new();
        let mut returned = Vec::new();
        // 身份键一次建好。逐项两两比较会在大批量导入时持锁做平方级 URL 解析。
        // 值为 (是否本批新建, 下标)，保持“已有记录优先、先到者优先”的去重顺序。
        let mut known: HashMap<ResourceKey, (bool, usize)> = HashMap::new();
        for (index, task) in inner.tasks.iter().enumerate() {
            if task.state != TaskState::Cancelled {
                known
                    .entry(resource_key(&task.item, &task.output))
                    .or_insert((false, index));
            }
        }
        for item in items {
            validate_item(&item)?;
            let output = output_for(&item, &output)?;
            let key = resource_key(&item, &output);
            if let Some(&(fresh, index)) = known.get(&key) {
                let existing = if fresh {
                    &created[index]
                } else {
                    &inner.tasks[index]
                };
                returned.push(existing.clone());
                continue;
            }
            known.insert(key, (true, created.len()));
            let id = Uuid::new_v4().to_string();
            let temp_dir = PathBuf::from(&output.directory)
                .join(".alldown")
                .join(&id)
                .to_string_lossy()
                .into_owned();
            let time = now();
            let task = TaskRecord {
                id,
                item,
                output: output.clone(),
                state: TaskState::Queued,
                attempt_id: String::new(),
                attempts: 0,
                event_sequence: 0,
                progress: None,
                speed_bytes_per_sec: None,
                eta_seconds: None,
                downloaded_bytes: 0,
                total_bytes: None,
                error: None,
                next_retry_at: None,
                temp_dir,
                final_path: None,
                resume_note: None,
                created_at: time,
                updated_at: time,
            };
            returned.push(task.clone());
            created.push(task);
        }
        inner.store.save_tasks(&created)?;
        let added = created.len();
        inner.tasks.extend(created);
        drop(inner);
        self.notify.notify_one();
        Ok((returned, added))
    }

    pub async fn action(&self, id: &str, action: &str) -> AppResult<()> {
        let mut inner = self.inner.lock().await;
        let index = task_index(&inner, id)?;
        let mut task = inner.tasks[index].clone();
        transition(&mut task, action)?;
        save_task(&mut inner, index, task.clone())?;
        if let Some(active) = inner.active.get(id) {
            active.cancel.cancel();
        }
        let cleanup = task.state == TaskState::Cancelled && !inner.active.contains_key(id);
        drop(inner);
        if cleanup {
            cleanup_off_runtime(vec![task]).await?;
        }
        self.notify.notify_one();
        Ok(())
    }

    pub async fn update_settings(&self, settings: Settings) -> AppResult<Settings> {
        validate_settings(&settings)?;
        let mut inner = self.inner.lock().await;
        inner.store.save_settings(&settings)?;
        inner.adaptive.configure(&settings, now());
        inner.settings = settings.clone();
        drop(inner);
        self.notify.notify_one();
        Ok(settings)
    }
    // 单锁单事务恢复全部等待登录任务。逐个调用 action 会在状态变化时中途报错。
    pub async fn resume_waiting_login(&self) -> AppResult<()> {
        let mut inner = self.inner.lock().await;
        let mut resumed = Vec::new();
        for (index, task) in inner.tasks.iter().enumerate() {
            if task.state == TaskState::WaitingLogin {
                let mut task = task.clone();
                transition(&mut task, "resume")?;
                resumed.push((index, task));
            }
        }
        let records: Vec<TaskRecord> = resumed.iter().map(|(_, task)| task.clone()).collect();
        inner.store.save_tasks(&records)?;
        for (index, task) in resumed {
            if let Some(active) = inner.active.get(&task.id) {
                active.cancel.cancel();
            }
            inner.tasks[index] = task;
        }
        drop(inner);
        self.notify.notify_one();
        Ok(())
    }
    pub async fn shutdown(&self) {
        {
            let mut inner = self.inner.lock().await;
            inner.shutting_down = true;
            for active in inner.active.values() {
                active.cancel.cancel();
            }
        }
        self.notify.notify_waiters();
        loop {
            if self.inner.lock().await.active.is_empty()
                && self.executions.load(Ordering::SeqCst) == 0
                && !self.started.load(Ordering::SeqCst)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn tick(self: &Arc<Self>) -> AppResult<()> {
        let mut inner = self.inner.lock().await;
        if inner.shutting_down {
            return Ok(());
        }
        let time = now();
        // 单次遍历汇总调度输入。历史记录可达数千条，每秒调度不能做平方级扫描。
        let (mut processing, mut network, mut queued, mut speed) = (0u32, 0u32, 0usize, 0f64);
        let mut downloading = 0u32;
        let mut login_origins = std::collections::HashSet::new();
        for task in &inner.tasks {
            match task.state {
                TaskState::Processing => processing += 1,
                TaskState::Resolving => network += 1,
                TaskState::Downloading => {
                    network += 1;
                    if time - task.updated_at < 5_000 {
                        speed += task.speed_bytes_per_sec.unwrap_or(0.0);
                        downloading += 1;
                    }
                }
                TaskState::WaitingLogin => {
                    login_origins.insert(origin(&task.item));
                }
                _ => {}
            }
            if eligible(task, time) {
                queued += 1;
            }
        }
        let settings = inner.settings.clone();
        inner.adaptive.observe(
            &settings,
            time,
            Load {
                speed,
                downloading,
                network_active: network,
                queued,
                processing,
            },
        );
        if processing > 1 {
            return Ok(());
        }
        let limit = inner.adaptive.target;
        let mut launches = Vec::new();
        for index in 0..inner.tasks.len() {
            if network >= limit || inner.active.len() + launches.len() > limit as usize {
                break;
            }
            let task = &inner.tasks[index];
            if !eligible(task, time) || inner.active.contains_key(&task.id) {
                continue;
            }
            let source_origin = origin(&task.item);
            if login_origins.contains(&source_origin)
                || inner
                    .cooldowns
                    .get(&source_origin)
                    .is_some_and(|until| *until > time)
            {
                continue;
            }
            let mut task = task.clone();
            task.state = TaskState::Resolving;
            task.attempt_id = Uuid::new_v4().to_string();
            task.attempts += 1;
            task.error = None;
            task.next_retry_at = None;
            task.progress = None;
            task.speed_bytes_per_sec = None;
            task.eta_seconds = None;
            bump(&mut task);
            launches.push((index, task, CancellationToken::new()));
            network += 1;
        }
        let claimed: Vec<TaskRecord> = launches.iter().map(|(_, task, _)| task.clone()).collect();
        inner.store.save_tasks(&claimed)?;
        for (index, task, cancel) in &launches {
            inner.tasks[*index] = task.clone();
            inner.active.insert(
                task.id.clone(),
                Active {
                    attempt_id: task.attempt_id.clone(),
                    cancel: cancel.clone(),
                },
            );
        }
        drop(inner);
        for (_, task, cancel) in launches {
            self.executions.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(self.clone().supervise(task, cancel));
        }
        Ok(())
    }

    // 执行体异常终止时，tokio 只丢弃该任务。此处回收执行槽并记录失败，
    // 否则 active 永久残留，调度少一个槽位，退出流程也会无限等待。
    async fn supervise(self: Arc<Self>, task: TaskRecord, cancel: CancellationToken) {
        let _execution = ExecutionGuard(self.clone());
        let run = tokio::spawn(self.clone().run_task(task.clone(), cancel.clone()));
        let Err(error) = run.await else { return };
        cancel.cancel();
        tracing::error!(task_id = %task.id, panic = error.is_panic(), "任务执行异常终止");
        let failure = AppError::new(
            "internal_error",
            "任务执行意外中断，已保留下载材料，可重试",
            false,
        );
        if let Err(error) = self.finish(&task, Err(failure)).await {
            tracing::error!(code = %error.code, "异常终止的任务无法保存");
        }
        self.notify.notify_one();
    }

    async fn run_task(self: Arc<Self>, task: TaskRecord, cancel: CancellationToken) {
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let execute = async {
            if let Some(prepared) = engine::restore_prepared(
                &task,
                &self.tools,
                &cancel,
                &sender,
                self.export_slots.clone(),
            )
            .await?
            {
                return Ok(prepared);
            }
            let source = tokio::select! { result = self.resolver.resolve_media(&task.item, &task.output) => result?, _ = cancel.cancelled() => return Err(process::cancelled()) };
            // 分片预算按下载开始时的目标并发分配。
            let fragments = self.inner.lock().await.adaptive.fragments_per_task();
            engine::execute(
                &task,
                source,
                &self.tools,
                &cancel,
                sender,
                self.export_slots.clone(),
                fragments,
            )
            .await
        };
        tokio::pin!(execute);
        let result = loop {
            tokio::select! {
                result = &mut execute => break result,
                Some(progress) = receiver.recv() => {
                    if let Err(error) = self.apply_progress(&task, progress).await {
                        tracing::error!(code = %error.code, "进度无法保存，停止当前执行"); cancel.cancel();
                    }
                }
            }
        };
        while let Ok(progress) = receiver.try_recv() {
            let _ = self.apply_progress(&task, progress).await;
        }
        if let Err(error) = self.finish(&task, result).await {
            tracing::error!(code = %error.code, "任务结果无法保存");
            let mut inner = self.inner.lock().await;
            if let Ok(index) = task_index(&inner, &task.id) {
                if inner.tasks[index].attempt_id == task.attempt_id
                    && running(&inner.tasks[index].state)
                {
                    inner.tasks[index].state = TaskState::Failed;
                    inner.tasks[index].error = Some(error);
                    inner.tasks[index].speed_bytes_per_sec = None;
                    inner.tasks[index].eta_seconds = None;
                }
            }
        }
        self.notify.notify_one();
    }

    async fn apply_progress(
        &self,
        attempt: &TaskRecord,
        progress: engine::Progress,
    ) -> AppResult<()> {
        let mut inner = self.inner.lock().await;
        let Ok(index) = task_index(&inner, &attempt.id) else {
            return Ok(());
        };
        let current = &inner.tasks[index];
        if current.attempt_id != attempt.attempt_id || !running(&current.state) {
            return Ok(());
        }
        // 下载材料负责续传。持续进度原地刷新内存，状态边界才克隆并同步落盘。
        if current.state != progress.state || progress.resume_note.is_some() {
            let mut task = current.clone();
            merge_progress(&mut task, progress);
            save_task(&mut inner, index, task)
        } else {
            merge_progress(&mut inner.tasks[index], progress);
            Ok(())
        }
    }

    async fn finish(
        &self,
        attempt: &TaskRecord,
        result: AppResult<files::PreparedOutput>,
    ) -> AppResult<()> {
        let mut inner = self.inner.lock().await;
        if inner
            .active
            .get(&attempt.id)
            .is_some_and(|active| active.attempt_id == attempt.attempt_id)
        {
            inner.active.remove(&attempt.id);
        }
        let Ok(index) = task_index(&inner, &attempt.id) else {
            drop(inner);
            return cleanup_off_runtime(vec![attempt.clone()]).await;
        };
        let mut task = inner.tasks[index].clone();
        if task.attempt_id != attempt.attempt_id || !running(&task.state) {
            let cleanup = task.state == TaskState::Cancelled;
            drop(inner);
            if cleanup {
                cleanup_off_runtime(vec![task]).await?;
            }
            return Ok(());
        }
        task.speed_bytes_per_sec = None;
        task.eta_seconds = None;
        let result = if inner.shutting_down {
            Err(process::cancelled())
        } else {
            result
        };
        match result {
            Ok(prepared) => {
                task.state = TaskState::Processing;
                task.final_path = Some(
                    files::final_path(&task, &prepared.extension)
                        .to_string_lossy()
                        .into_owned(),
                );
                bump(&mut task);
                save_task(&mut inner, index, task.clone())?;
                match files::commit(
                    &prepared,
                    std::path::Path::new(task.final_path.as_ref().expect("commit path")),
                ) {
                    Ok(()) => {
                        task.state = TaskState::Completed;
                        task.progress = Some(1.0);
                        task.error = None;
                        task.downloaded_bytes = prepared.bytes;
                        task.total_bytes = Some(prepared.bytes);
                        task.resume_note = Some(if task.output.mode == OutputMode::Original {
                            format!("已保存 {} 文件", prepared.extension.to_uppercase())
                        } else {
                            format!(
                                "已验证 {} 成品的轨道与时长",
                                prepared.extension.to_uppercase()
                            )
                        });
                        inner.adaptive.finished(true);
                    }
                    Err(error) => {
                        task.state = TaskState::Failed;
                        task.error = Some(error);
                    }
                }
            }
            Err(error) => match error.code.to_ascii_lowercase().as_str() {
                "cancelled" => {
                    // 退出中断不是来源失败，归还本次启动占用的重试预算。
                    task.state = TaskState::Queued;
                    task.attempts = task.attempts.saturating_sub(1);
                    task.resume_note = Some("应用退出已停止进程，下次启动尝试续传".into());
                }
                "login_required" | "session_expired" => {
                    if supports_login(&task.item) {
                        task.state = TaskState::WaitingLogin;
                        task.error = Some(error);
                    } else {
                        task.state = TaskState::Failed;
                        task.error = Some(platform_login_error());
                    }
                }
                _ => {
                    if error.code == "rate_limited" {
                        let settings = inner.settings.clone();
                        inner.adaptive.throttled(&settings, now());
                        let until = now().saturating_add(wait_millis(&task, &error));
                        inner.store.save_cooldown(&origin(&task.item), until)?;
                        inner
                            .cooldowns
                            .entry(origin(&task.item))
                            .and_modify(|value| *value = (*value).max(until))
                            .or_insert(until);
                    }
                    if error.retryable {
                        inner.adaptive.finished(false);
                    }
                    if error.retryable && task.attempts < 4 {
                        task.state = TaskState::RetryWait;
                        task.next_retry_at = Some(now().saturating_add(wait_millis(&task, &error)));
                    } else {
                        task.state = TaskState::Failed;
                        task.next_retry_at = None;
                    }
                    task.error = Some(error);
                }
            },
        }
        bump(&mut task);
        save_task(&mut inner, index, task.clone())?;
        let cleanup = task.state == TaskState::Completed;
        drop(inner);
        if cleanup {
            cleanup_off_runtime(vec![task]).await?;
        }
        Ok(())
    }
}

// 删除续传材料可能涉及数千个分片文件，放到阻塞线程池，不占用异步工作线程。
async fn cleanup_off_runtime(tasks: Vec<TaskRecord>) -> AppResult<()> {
    tokio::task::spawn_blocking(move || {
        let mut first = Ok(());
        for task in &tasks {
            if let Err(error) = files::cleanup(task) {
                tracing::warn!(task_id = %task.id, code = %error.code, "临时文件无法清理");
                if first.is_ok() {
                    first = Err(error);
                }
            }
        }
        first
    })
    .await
    .map_err(|_| AppError::new("cleanup_failed", "临时文件清理意外中断，已保留文件", false))?
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}
fn bump(task: &mut TaskRecord) {
    task.event_sequence += 1;
    task.updated_at = now();
}
fn running(state: &TaskState) -> bool {
    matches!(
        state,
        TaskState::Resolving | TaskState::Downloading | TaskState::Processing
    )
}
fn eligible(task: &TaskRecord, time: i64) -> bool {
    task.state == TaskState::Queued
        || task.state == TaskState::RetryWait && task.next_retry_at.is_some_and(|next| next <= time)
}
fn task_index(inner: &Inner, id: &str) -> AppResult<usize> {
    inner
        .tasks
        .iter()
        .position(|task| task.id == id)
        .ok_or_else(|| AppError::new("task_missing", "任务不存在", false))
}
fn save_task(inner: &mut Inner, index: usize, task: TaskRecord) -> AppResult<()> {
    inner.store.save_tasks(std::slice::from_ref(&task))?;
    inner.tasks[index] = task;
    Ok(())
}
