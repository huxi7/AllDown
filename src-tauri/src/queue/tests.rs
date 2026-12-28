// [INPUT]: 依赖真实 SQLite 临时目录与受控解析器。
// [OUTPUT]: 验证队列契约、状态隔离、提交恢复与成品大小；向 execution_tests 提供 item、output、queue 夹具。
// [POS]: 队列高风险行为回归测试，不接触用户课程与目录。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use super::*;
struct WaitingResolver;
#[async_trait::async_trait]
impl MediaResolver for WaitingResolver {
    async fn resolve_media(&self, _: &ResolvedItem, _: &OutputSpec) -> AppResult<Delivery> {
        std::future::pending().await
    }
}
pub(super) fn output(directory: &std::path::Path, mode: OutputMode) -> OutputSpec {
    OutputSpec {
        mode,
        directory: directory.to_string_lossy().into_owned(),
        quality: "best".into(),
        audio_format: "m4a".into(),
        audio_quality: "original".into(),
    }
}
pub(super) fn item(id: &str) -> ResolvedItem {
    ResolvedItem {
        platform: "generic".into(),
        shop_id: None,
        resource_id: id.into(),
        title: "同名章节".into(),
        chapter: Some("示例课程".into()),
        position: 1,
        source_url: format!("https://example.com/{id}"),
        kind: "video".into(),
        available: true,
        unavailable_reason: None,
        duration_seconds: None,
        estimated_size_bytes: None,
        audio_bitrate_kbps: None,
        video_sizes: Default::default(),
        video_heights: Default::default(),
        locked_formats: Default::default(),
    }
}
pub(super) fn queue(root: &std::path::Path) -> Arc<Queue> {
    Queue::new(
        root.join("data"),
        Tools::from_directory(root.join("tools")),
        Arc::new(WaitingResolver),
        Settings {
            output_directory: root.to_string_lossy().into_owned(),
            auto_concurrency: true,
            max_concurrency: 4,
        },
    )
    .unwrap()
}
#[test]
fn output_mode_is_required_at_deserialization() {
    let json = serde_json::json!({"directory":"/tmp", "quality":"best", "audio_format":"m4a"});
    assert!(serde_json::from_value::<OutputSpec>(json).is_err());
    assert!(serde_json::from_str::<OutputMode>("\"silent_video\"").is_err());
}
#[tokio::test]
async fn dedup_uses_identity_and_explicit_mode() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let video = output(root.path(), OutputMode::Video);
    let first = queue
        .create_tasks(vec![item("a"), item("a"), item("b")], video.clone())
        .await
        .unwrap();
    assert_eq!(first[0].id, first[1].id);
    assert_ne!(first[0].id, first[2].id);
    queue
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Audio))
        .await
        .unwrap();
    assert_eq!(queue.snapshot().await.unwrap().tasks.len(), 3);
}
#[tokio::test]
async fn generic_legacy_ids_and_irrelevant_output_fields_do_not_duplicate() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let old = item("lesson");
    let video = output(root.path(), OutputMode::Video);
    let first = queue
        .create_tasks(vec![old.clone()], video.clone())
        .await
        .unwrap();
    let mut hashed = old.clone();
    hashed.resource_id = "url-new-identity".into();
    hashed.source_url.push_str("#player");
    let mut irrelevant_audio = video;
    irrelevant_audio.audio_format = "mp3".into();
    let repeated = queue
        .create_tasks(vec![hashed], irrelevant_audio)
        .await
        .unwrap();
    assert_eq!(first[0].id, repeated[0].id);
    let mut different_page = old.clone();
    different_page.source_url = "https://example.com/other/lesson".into();
    let second = queue
        .create_tasks(vec![different_page], output(root.path(), OutputMode::Video))
        .await
        .unwrap();
    assert_ne!(first[0].id, second[0].id);
    let audio = queue
        .create_tasks(vec![old.clone()], output(root.path(), OutputMode::Audio))
        .await
        .unwrap();
    let mut irrelevant_quality = output(root.path(), OutputMode::Audio);
    irrelevant_quality.quality = "720".into();
    let repeated_audio = queue
        .create_tasks(vec![old], irrelevant_quality)
        .await
        .unwrap();
    assert_eq!(audio[0].id, repeated_audio[0].id);
}
#[tokio::test]
async fn restart_preserves_modes_and_paused_state() {
    let root = tempfile::tempdir().unwrap();
    let first = queue(root.path());
    let tasks = first
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Audio))
        .await
        .unwrap();
    first.action(&tasks[0].id, "pause").await.unwrap();
    drop(first);
    let restored = queue(root.path()).snapshot().await.unwrap().tasks;
    assert_eq!(restored[0].output.mode, OutputMode::Audio);
    assert_eq!(restored[0].state, TaskState::Paused);
}
#[tokio::test]
async fn old_attempt_progress_cannot_overwrite_pause_or_new_attempt() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let task = queue
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Video))
        .await
        .unwrap()
        .remove(0);
    queue.tick().await.unwrap();
    let attempt = queue.snapshot().await.unwrap().tasks.remove(0);
    queue.action(&task.id, "pause").await.unwrap();
    queue
        .apply_progress(
            &attempt,
            engine::Progress {
                state: TaskState::Downloading,
                downloaded_bytes: 10,
                total_bytes: None,
                speed: Some(1.0),
                eta: None,
                resume_note: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        queue.snapshot().await.unwrap().tasks[0].state,
        TaskState::Paused
    );
    queue.action(&task.id, "resume").await.unwrap();
    queue
        .apply_progress(
            &attempt,
            engine::Progress {
                state: TaskState::Downloading,
                downloaded_bytes: 20,
                total_bytes: None,
                speed: Some(1.0),
                eta: None,
                resume_note: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        queue.snapshot().await.unwrap().tasks[0].state,
        TaskState::Queued
    );
    queue.shutdown().await;
}
#[tokio::test]
async fn commit_crash_recovers_only_own_hardlink() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let mut task = queue
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Video))
        .await
        .unwrap()
        .remove(0);
    let directory = files::prepare_directory(&task).unwrap();
    let path = directory.join("ready.mp4");
    std::fs::write(&path, b"validated-test").unwrap();
    let prepared = files::PreparedOutput {
        path,
        extension: "mp4".into(),
        bytes: 14,
        mode: OutputMode::Video,
        expected_duration: None,
        integrity_version: 2,
    };
    files::remember_prepared(&task, &prepared).unwrap();
    task.state = TaskState::Processing;
    task.downloaded_bytes = 100;
    task.total_bytes = Some(100);
    task.final_path = Some(
        files::final_path(&task, "mp4")
            .to_string_lossy()
            .into_owned(),
    );
    queue
        .inner
        .lock()
        .await
        .store
        .save_tasks(&[task.clone()])
        .unwrap();
    files::commit(
        &prepared,
        std::path::Path::new(task.final_path.as_ref().unwrap()),
    )
    .unwrap();
    drop(queue);
    let restored = self::queue(root.path())
        .snapshot()
        .await
        .unwrap()
        .tasks
        .remove(0);
    assert_eq!(restored.state, TaskState::Completed);
    assert_eq!(restored.downloaded_bytes, prepared.bytes);
    assert_eq!(restored.total_bytes, Some(prepared.bytes));
    assert_eq!(restored.progress, Some(1.0));
    assert_eq!(
        restored.resume_note.as_deref(),
        Some("已验证 MP4 成品的轨道与时长")
    );
    assert!(std::path::Path::new(restored.final_path.as_ref().unwrap()).exists());
    assert!(!std::path::Path::new(&restored.temp_dir).exists());
}
#[tokio::test]
async fn cancelling_queued_task_preserves_unrelated_files() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let unrelated = root.path().join("existing.mp4");
    std::fs::write(&unrelated, b"keep").unwrap();
    let task = queue
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Video))
        .await
        .unwrap()
        .remove(0);
    let directory = files::prepare_directory(&task).unwrap();
    std::fs::write(directory.join("partial.part"), b"part").unwrap();
    queue.action(&task.id, "cancel").await.unwrap();
    assert_eq!(std::fs::read(unrelated).unwrap(), b"keep");
    assert!(!directory.exists());
    assert_eq!(
        queue.snapshot().await.unwrap().tasks[0].state,
        TaskState::Cancelled
    );
}
#[test]
fn retry_wait_has_lower_bound_and_upper_bounded_local_backoff() {
    let root = tempfile::tempdir().unwrap();
    let task = TaskRecord {
        id: Uuid::new_v4().to_string(),
        item: item("a"),
        output: output(root.path(), OutputMode::Audio),
        state: TaskState::RetryWait,
        attempt_id: "old".into(),
        attempts: 30,
        event_sequence: 0,
        progress: None,
        speed_bytes_per_sec: None,
        eta_seconds: None,
        downloaded_bytes: 0,
        total_bytes: None,
        error: None,
        next_retry_at: None,
        temp_dir: String::new(),
        final_path: None,
        resume_note: None,
        created_at: 0,
        updated_at: 0,
    };
    let mut error = AppError::new("rate_limited", "test", true);
    error.retry_after_secs = Some(3600);
    assert!(wait_millis(&task, &error) >= 3_600_000);
    error.retry_after_secs = None;
    assert!(wait_millis(&task, &error) <= 302_000);
}

#[test]
fn second_queue_instance_is_rejected_without_touching_records() {
    let root = tempfile::tempdir().unwrap();
    let first = queue(root.path());
    let second = Queue::new(
        root.path().join("data"),
        Tools::from_directory(root.path().join("tools")),
        Arc::new(WaitingResolver),
        Settings {
            output_directory: root.path().display().to_string(),
            auto_concurrency: true,
            max_concurrency: 2,
        },
    );
    assert!(matches!(second, Err(error) if error.code == "app_already_running"));
    drop(first);
    assert!(!queue(root.path()).started.load(Ordering::SeqCst));
}

#[tokio::test]
async fn source_cooldown_survives_task_cancellation_and_restart() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let task = queue
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Video))
        .await
        .unwrap()
        .remove(0);
    let until = now() + 60_000;
    queue
        .inner
        .lock()
        .await
        .store
        .save_cooldown(&origin(&task.item), until)
        .unwrap();
    queue.action(&task.id, "cancel").await.unwrap();
    drop(queue);
    let restored = self::queue(root.path());
    assert_eq!(
        restored
            .inner
            .lock()
            .await
            .cooldowns
            .get(&origin(&task.item)),
        Some(&until)
    );
}

#[tokio::test]
async fn cancellation_before_commit_never_creates_a_final_file() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let mut task = queue
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Video))
        .await
        .unwrap()
        .remove(0);
    task.state = TaskState::Processing;
    task.attempt_id = Uuid::new_v4().to_string();
    {
        let mut inner = queue.inner.lock().await;
        save_task(&mut inner, 0, task.clone()).unwrap();
    }
    let directory = files::prepare_directory(&task).unwrap();
    let path = directory.join("ready.mp4");
    std::fs::write(&path, b"verified").unwrap();
    let prepared = files::PreparedOutput {
        path,
        extension: "mp4".into(),
        bytes: 8,
        mode: OutputMode::Video,
        expected_duration: None,
        integrity_version: 2,
    };
    queue.action(&task.id, "cancel").await.unwrap();
    queue.finish(&task, Ok(prepared)).await.unwrap();
    assert_eq!(
        queue.snapshot().await.unwrap().tasks[0].state,
        TaskState::Cancelled
    );
    assert!(!files::final_path(&task, "mp4").exists());
}

#[tokio::test]
async fn commit_before_cancellation_preserves_the_completed_file() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let mut task = queue
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Video))
        .await
        .unwrap()
        .remove(0);
    task.state = TaskState::Processing;
    task.attempt_id = Uuid::new_v4().to_string();
    {
        let mut inner = queue.inner.lock().await;
        save_task(&mut inner, 0, task.clone()).unwrap();
    }
    let directory = files::prepare_directory(&task).unwrap();
    let path = directory.join("ready.mp4");
    std::fs::write(&path, b"verified").unwrap();
    let prepared = files::PreparedOutput {
        path,
        extension: "mp4".into(),
        bytes: 8,
        mode: OutputMode::Video,
        expected_duration: None,
        integrity_version: 2,
    };
    files::remember_prepared(&task, &prepared).unwrap();
    queue.finish(&task, Ok(prepared)).await.unwrap();
    assert_eq!(
        queue.action(&task.id, "cancel").await.unwrap_err().code,
        "invalid_transition"
    );
    assert_eq!(
        queue.snapshot().await.unwrap().tasks[0].state,
        TaskState::Completed
    );
    assert!(files::final_path(&task, "mp4").exists());
}

#[tokio::test]
async fn sources_with_a_login_route_can_wait_for_the_dedicated_browser() {
    for (platform, expected) in [
        ("youtube", TaskState::Failed),
        ("xiaoe", TaskState::WaitingLogin),
    ] {
        let root = tempfile::tempdir().unwrap();
        let queue = queue(root.path());
        let mut source = item("a");
        source.platform = platform.into();
        let mut task = queue
            .create_tasks(vec![source], output(root.path(), OutputMode::Video))
            .await
            .unwrap()
            .remove(0);
        task.state = TaskState::Resolving;
        {
            let mut inner = queue.inner.lock().await;
            save_task(&mut inner, 0, task.clone()).unwrap();
        }
        queue
            .finish(&task, Err(AppError::new("login_required", "test", false)))
            .await
            .unwrap();
        let result = queue.snapshot().await.unwrap().tasks.remove(0);
        assert_eq!(result.state, expected);
        if platform == "youtube" {
            assert_eq!(result.error.unwrap().code, "platform_login_required");
        }
    }
}

#[tokio::test]
async fn removal_is_persistent_preserves_final_file_and_allows_redownload() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let mut task = queue
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Audio))
        .await
        .unwrap()
        .remove(0);
    let directory = files::prepare_directory(&task).unwrap();
    std::fs::write(directory.join("partial.part"), b"partial").unwrap();
    let final_path = root.path().join("saved.mp3");
    std::fs::write(&final_path, b"saved").unwrap();
    task.state = TaskState::Completed;
    task.final_path = Some(final_path.display().to_string());
    save_task(&mut *queue.inner.lock().await, 0, task.clone()).unwrap();
    queue.remove(&task.id).await.unwrap();
    assert!(!directory.exists());
    assert_eq!(std::fs::read(final_path).unwrap(), b"saved");
    assert!(queue.snapshot().await.unwrap().tasks.is_empty());
    drop(queue);
    let restored = self::queue(root.path());
    assert!(restored.snapshot().await.unwrap().tasks.is_empty());
    let next = restored
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Audio))
        .await
        .unwrap()
        .remove(0);
    assert_ne!(task.id, next.id);
}

#[tokio::test]
async fn removing_active_task_cancels_execution_and_ignores_late_progress() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let task = queue
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Video))
        .await
        .unwrap()
        .remove(0);
    let directory = files::prepare_directory(&task).unwrap();
    queue.tick().await.unwrap();
    let attempt = queue.snapshot().await.unwrap().tasks.remove(0);
    queue.remove(&task.id).await.unwrap();
    queue
        .apply_progress(
            &attempt,
            engine::Progress {
                state: TaskState::Downloading,
                downloaded_bytes: 123,
                total_bytes: Some(456),
                speed: Some(10.0),
                eta: Some(30.0),
                resume_note: None,
            },
        )
        .await
        .unwrap();
    queue.shutdown().await;
    assert!(queue.snapshot().await.unwrap().tasks.is_empty());
    assert!(!directory.exists());
    assert!(queue.inner.lock().await.store.tasks().unwrap().is_empty());
}

#[tokio::test]
async fn clear_stopped_keeps_queued_and_completed_until_their_scope_is_selected() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let tasks = queue
        .create_tasks(
            vec![
                item("queued"),
                item("paused"),
                item("completed"),
                item("failed"),
                item("cancelled"),
            ],
            output(root.path(), OutputMode::Audio),
        )
        .await
        .unwrap();
    {
        let mut inner = queue.inner.lock().await;
        for (index, state) in [
            TaskState::Queued,
            TaskState::Paused,
            TaskState::Completed,
            TaskState::Failed,
            TaskState::Cancelled,
        ]
        .into_iter()
        .enumerate()
        {
            let mut task = tasks[index].clone();
            task.state = state;
            save_task(&mut inner, index, task).unwrap();
        }
    }
    assert_eq!(queue.clear("stopped").await.unwrap(), 3);
    assert_eq!(queue.snapshot().await.unwrap().tasks.len(), 2);
    assert_eq!(queue.clear("completed").await.unwrap(), 1);
    assert_eq!(
        queue.snapshot().await.unwrap().tasks[0].state,
        TaskState::Queued
    );
    assert_eq!(queue.clear("all").await.unwrap_err().code, "invalid_scope");
}

#[tokio::test]
async fn removal_refuses_unowned_temporary_directory() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let task = queue
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Audio))
        .await
        .unwrap()
        .remove(0);
    let directory = files::prepare_directory(&task).unwrap();
    std::fs::write(directory.join(".owner"), "someone-else").unwrap();
    assert_eq!(
        queue.remove(&task.id).await.unwrap_err().code,
        "temporary_ownership"
    );
    assert_eq!(queue.snapshot().await.unwrap().tasks.len(), 1);
    assert!(directory.exists());
}

#[tokio::test]
async fn rejected_database_delete_preserves_record_and_resume_materials() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let task = queue
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Audio))
        .await
        .unwrap()
        .remove(0);
    let directory = files::prepare_directory(&task).unwrap();
    let partial = directory.join("partial.part");
    std::fs::write(&partial, b"keep-resume-materials").unwrap();
    let connection = rusqlite::Connection::open(root.path().join("data/queue.sqlite")).unwrap();
    connection.execute_batch("CREATE TRIGGER refuse_delete BEFORE DELETE ON tasks BEGIN SELECT RAISE(ABORT, 'refused'); END;").unwrap();
    assert_eq!(
        queue.remove(&task.id).await.unwrap_err().code,
        "database_error"
    );
    assert_eq!(queue.snapshot().await.unwrap().tasks.len(), 1);
    assert_eq!(std::fs::read(partial).unwrap(), b"keep-resume-materials");
    assert_eq!(queue.inner.lock().await.store.tasks().unwrap().len(), 1);
}

#[tokio::test]
async fn clearing_just_paused_active_task_releases_its_slot() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let task = queue
        .create_tasks(vec![item("a")], output(root.path(), OutputMode::Video))
        .await
        .unwrap()
        .remove(0);
    let directory = files::prepare_directory(&task).unwrap();
    queue.tick().await.unwrap();
    queue.action(&task.id, "pause").await.unwrap();
    assert_eq!(queue.clear("stopped").await.unwrap(), 1);
    tokio::time::timeout(Duration::from_secs(2), queue.shutdown())
        .await
        .unwrap();
    assert!(queue.inner.lock().await.active.is_empty());
    assert!(queue.snapshot().await.unwrap().tasks.is_empty());
    assert!(!directory.exists());
}

#[tokio::test]
async fn audio_quality_is_validated_and_part_of_download_identity() {
    let root = tempfile::tempdir().unwrap();
    let queue = queue(root.path());
    let mut spec = output(root.path(), OutputMode::Audio);
    spec.audio_format = "mp3".into();
    spec.audio_quality = "64".into();
    let first = queue
        .create_tasks(vec![item("a")], spec.clone())
        .await
        .unwrap();
    spec.audio_quality = "128".into();
    let second = queue
        .create_tasks(vec![item("a")], spec.clone())
        .await
        .unwrap();
    assert_ne!(first[0].id, second[0].id);
    spec.audio_quality = "32".into();
    let smallest = queue
        .create_tasks(vec![item("a")], spec.clone())
        .await
        .unwrap();
    assert_ne!(first[0].id, smallest[0].id);
    spec.audio_quality = "12".into();
    assert_eq!(
        queue
            .create_tasks(vec![item("a")], spec.clone())
            .await
            .unwrap_err()
            .code,
        "invalid_output"
    );
    spec.audio_quality = "64".into();
    spec.audio_format = "original".into();
    assert_eq!(
        queue
            .create_tasks(vec![item("a")], spec)
            .await
            .unwrap_err()
            .code,
        "invalid_output"
    );
}
