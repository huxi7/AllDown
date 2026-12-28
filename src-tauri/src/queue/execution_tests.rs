// [INPUT]: 依赖 tests.rs 的临时队列夹具、受控异常解析器与真实 SQLite 临时目录。
// [OUTPUT]: 验证原件恢复、混合输出、来源退避、登录隔离、异常回收、导航拒绝与新增数。
// [POS]: 队列执行生命周期回归测试，与 tests.rs 的契约测试分开，不接触用户数据。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use super::tests::{item, output, queue};
use super::*;

#[tokio::test]
async fn new_task_count_excludes_existing_and_in_batch_duplicates() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let options = output(root.path(), OutputMode::Video);
    let (tasks, added) = queue
        .enqueue(vec![item("a"), item("a")], options.clone())
        .await
        .unwrap();
    assert_eq!(added, 1);
    assert_eq!(tasks[0].id, tasks[1].id);
    assert_eq!(
        queue
            .enqueue(vec![item("a")], options.clone())
            .await
            .unwrap()
            .1,
        0
    );
    assert_eq!(
        queue
            .enqueue(vec![item("a"), item("b")], options)
            .await
            .unwrap()
            .1,
        1
    );
}

#[tokio::test]
async fn navigation_rows_cannot_be_submitted_as_downloads() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    for kind in ["post", "collection"] {
        let mut row = item(kind);
        row.kind = kind.into();
        row.available = true;
        let result = queue
            .create_tasks(vec![row], output(root.path(), OutputMode::Video))
            .await;
        assert_eq!(result.unwrap_err().code, "invalid_item");
    }
    assert!(queue.snapshot().await.unwrap().tasks.is_empty());
}

struct PanickingResolver;
#[async_trait::async_trait]
impl MediaResolver for PanickingResolver {
    async fn resolve_media(&self, _: &ResolvedItem, _: &OutputSpec) -> AppResult<Delivery> {
        panic!("受控解析器异常");
    }
}

#[tokio::test]
async fn panicking_execution_releases_slot_and_fails_the_task() {
    let root = tempfile::tempdir().unwrap();
    let queue = Queue::new(
        root.path().join("data"),
        Tools::from_directory(root.path().join("tools")),
        Arc::new(PanickingResolver),
        Settings {
            output_directory: root.path().to_string_lossy().into_owned(),
            auto_concurrency: true,
            max_concurrency: 4,
        },
    )
    .unwrap();
    queue
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Video))
        .await
        .unwrap();
    queue.tick().await.unwrap();
    let task = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let task = queue.snapshot().await.unwrap().tasks.remove(0);
            if task.state == TaskState::Failed {
                break task;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(task.error.unwrap().code, "internal_error");
    assert!(queue.inner.lock().await.active.is_empty());
    tokio::time::timeout(Duration::from_secs(2), queue.shutdown())
        .await
        .unwrap();
}

#[tokio::test]
async fn pause_resume_and_interruptions_do_not_consume_retry_budget() {
    let root = tempfile::tempdir().unwrap();
    let first = queue(root.path());
    let mut task = first
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Video))
        .await
        .unwrap()
        .remove(0);
    task.state = TaskState::Paused;
    task.attempts = 3;
    save_task(&mut *first.inner.lock().await, 0, task.clone()).unwrap();
    first.action(&task.id, "resume").await.unwrap();
    assert_eq!(first.snapshot().await.unwrap().tasks[0].attempts, 0);

    task = first.snapshot().await.unwrap().tasks.remove(0);
    task.state = TaskState::Downloading;
    task.attempts = 2;
    save_task(&mut *first.inner.lock().await, 0, task.clone()).unwrap();
    drop(first);
    let restored = queue(root.path());
    let recovered = restored.snapshot().await.unwrap().tasks.remove(0);
    assert_eq!(recovered.state, TaskState::Queued);
    assert_eq!(recovered.attempts, 1);

    let mut running = recovered;
    running.state = TaskState::Resolving;
    running.attempts = 2;
    save_task(&mut *restored.inner.lock().await, 0, running.clone()).unwrap();
    restored.shutdown().await;
    restored
        .finish(&running, Err(AppError::new("network_error", "test", true)))
        .await
        .unwrap();
    let interrupted = restored.snapshot().await.unwrap().tasks.remove(0);
    assert_eq!(interrupted.state, TaskState::Queued);
    assert_eq!(interrupted.attempts, 1);
}

#[tokio::test]
async fn retry_snapshot_respects_concurrent_rate_limits_across_restarts() {
    let root = tempfile::tempdir().unwrap();
    let first = queue(root.path());
    let mut other = item("third");
    other.source_url = "https://other.example.org/third".into();
    let tasks = first
        .create_tasks(
            vec![item("first"), item("second"), other],
            output(root.path(), OutputMode::Video),
        )
        .await
        .unwrap();
    let mut deadlines = Vec::new();
    for (index, mut task) in tasks.into_iter().enumerate() {
        task.state = TaskState::Downloading;
        task.attempts = 1;
        save_task(&mut *first.inner.lock().await, index, task.clone()).unwrap();
        let mut limit = AppError::new("rate_limited", "test", true);
        limit.retry_after_secs = Some([60, 3600, 60][index]);
        first.finish(&task, Err(limit)).await.unwrap();
        let inner = first.inner.lock().await;
        let deadline = inner.store.tasks().unwrap()[index].next_retry_at.unwrap();
        assert_eq!(inner.cooldowns[&origin(&task.item)], deadline);
        deadlines.push(deadline);
    }
    let check = |snapshot: QueueSnapshot| {
        assert!(deadlines[1] > deadlines[0]);
        assert_eq!(snapshot.tasks[0].next_retry_at, Some(deadlines[1]));
        assert_eq!(snapshot.tasks[1].next_retry_at, Some(deadlines[1]));
        assert_eq!(snapshot.tasks[2].next_retry_at, Some(deadlines[2]));
    };
    check(first.snapshot().await.unwrap());
    drop(first);
    check(queue(root.path()).snapshot().await.unwrap());
}

#[tokio::test]
async fn login_wait_blocks_only_its_origin_and_resumes_in_one_batch() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let course = |id: &str| {
        let mut source = item(id);
        source.platform = "xiaoe".into();
        source.shop_id = Some("shop".into());
        source
    };
    let tasks = queue
        .create_tasks(
            vec![course("w1"), course("w2"), course("q"), item("public")],
            output(root.path(), OutputMode::Audio),
        )
        .await
        .unwrap();
    {
        let mut inner = queue.inner.lock().await;
        for (index, task) in tasks.iter().take(2).enumerate() {
            let mut task = task.clone();
            task.state = TaskState::WaitingLogin;
            task.attempts = 2;
            save_task(&mut inner, index, task).unwrap();
        }
    }
    queue.tick().await.unwrap();
    let states: Vec<TaskState> = queue
        .snapshot()
        .await
        .unwrap()
        .tasks
        .into_iter()
        .map(|task| task.state)
        .collect();
    assert_eq!(states[2], TaskState::Queued);
    assert_eq!(states[3], TaskState::Resolving);
    queue.resume_waiting_login().await.unwrap();
    let persisted = queue.inner.lock().await.store.tasks().unwrap();
    for task in &persisted[..2] {
        assert_eq!(task.state, TaskState::Queued);
        assert_eq!(task.attempts, 0);
    }
    queue.shutdown().await;
}

#[tokio::test]
async fn bulk_import_dedup_is_linear_and_prefers_existing_records() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let video = output(root.path(), OutputMode::Video);
    let batch = |offset: usize| -> Vec<ResolvedItem> {
        (0..1000)
            .map(|n| item(&format!("lesson-{}", n + offset)))
            .collect()
    };
    let first = queue.create_tasks(batch(0), video.clone()).await.unwrap();
    queue
        .create_tasks(batch(1000), video.clone())
        .await
        .unwrap();
    let started = std::time::Instant::now();
    let mut mixed = batch(500);
    mixed.push(item("lesson-0"));
    let repeated = queue.create_tasks(mixed, video).await.unwrap();
    // 旧实现两两解析 URL，此规模在调试构建下需要数秒。
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(repeated.len(), 1001);
    assert_eq!(repeated[1000].id, first[0].id);
    assert_eq!(repeated[0].id, first[500].id);
    assert_eq!(queue.snapshot().await.unwrap().tasks.len(), 2000);
}

#[tokio::test]
async fn mixed_import_persists_effective_outputs_and_only_websites_wait_for_login() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let mut gallery = item("55:image:1");
    gallery.platform = "bilibili".into();
    gallery.kind = "image".into();
    gallery.source_url = "https://www.bilibili.com/opus/55".into();
    let mut text = gallery.clone();
    text.resource_id = "55:text:1".into();
    text.kind = "text".into();
    let mut telegram = item("web-msg");
    telegram.platform = "telegram".into();
    telegram.source_url = "https://t.me/telegram/457".into();
    let mut audio = item("recording");
    audio.kind = "audio".into();
    let tasks = queue
        .create_tasks(
            vec![gallery.clone(), text, telegram, audio, item("vid")],
            output(root.path(), OutputMode::Video),
        )
        .await
        .unwrap();
    assert_eq!(
        tasks
            .iter()
            .map(|t| t.output.mode.clone())
            .collect::<Vec<_>>(),
        [
            OutputMode::Original,
            OutputMode::Original,
            OutputMode::Original,
            OutputMode::Audio,
            OutputMode::Video
        ]
    );
    let repeated = queue
        .create_tasks(vec![gallery], output(root.path(), OutputMode::Audio))
        .await
        .unwrap();
    assert_eq!(repeated[0].id, tasks[0].id);
    for index in [0, 2] {
        let mut task = tasks[index].clone();
        task.state = TaskState::Resolving;
        save_task(&mut *queue.inner.lock().await, index, task.clone()).unwrap();
        queue
            .finish(&task, Err(AppError::new("login_required", "test", false)))
            .await
            .unwrap();
    }
    let persisted = queue.inner.lock().await.store.tasks().unwrap();
    assert_eq!(persisted[0].state, TaskState::WaitingLogin);
    assert_eq!(persisted[2].state, TaskState::Failed);
    queue.resume_waiting_login().await.unwrap();
    assert_eq!(
        queue.snapshot().await.unwrap().tasks[0].state,
        TaskState::Queued
    );
}

#[tokio::test]
async fn text_asset_is_recoverable_and_cannot_forge_a_file_extension() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let mut source = item("post:text:1");
    source.kind = "text".into();
    let task = queue
        .create_tasks(vec![source], output(root.path(), OutputMode::Original))
        .await
        .unwrap()
        .remove(0);
    let (tx, _) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let content = "图文正文\n换行";
    let mut ready = engine::execute(
        &task,
        Delivery::Original(OriginalSource::Text(content.into())),
        &queue.tools,
        &cancel,
        tx.clone(),
        queue.export_slots.clone(),
        1,
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read_to_string(&ready.path).unwrap(), content);
    assert!(engine::restore_prepared(
        &task,
        &queue.tools,
        &cancel,
        &tx,
        queue.export_slots.clone()
    )
    .await
    .unwrap()
    .is_some());
    ready.extension = "command".into();
    ready.path = ready.path.with_extension("command");
    std::fs::write(&ready.path, content).unwrap();
    files::remember_prepared(&task, &ready).unwrap();
    assert!(files::previous_prepared(&task).is_none());
}
