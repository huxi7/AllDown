// [INPUT]: 依赖队列状态锁、SQLite 事务和临时目录归属校验。
// [OUTPUT]: 提供单任务移除与已完成、已停止记录清除。
// [POS]: 队列记录生命周期边界，保留成品并取消移除中的执行。
//        数据库确认删除并释放状态锁后，才在阻塞线程池清理续传材料。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use super::*;

impl Queue {
    pub async fn remove(&self, id: &str) -> AppResult<()> {
        let mut inner = self.inner.lock().await;
        let index = task_index(&inner, id)?;
        let released = remove_records(&mut inner, &[index])?;
        drop(inner);
        self.notify.notify_one();
        let _ = cleanup_off_runtime(released).await;
        Ok(())
    }

    pub async fn clear(&self, scope: &str) -> AppResult<u32> {
        if !["completed", "stopped", "inactive"].contains(&scope) {
            return Err(AppError::new("invalid_scope", "清除范围无效", false));
        }
        let mut inner = self.inner.lock().await;
        let indices: Vec<usize> = inner
            .tasks
            .iter()
            .enumerate()
            .filter_map(|(index, task)| {
                let completed = task.state == TaskState::Completed;
                let stopped = matches!(
                    task.state,
                    TaskState::Paused | TaskState::Failed | TaskState::Cancelled
                );
                let selected = match scope {
                    "completed" => completed,
                    "stopped" => stopped,
                    _ => completed || stopped,
                };
                selected.then_some(index)
            })
            .collect();
        let count = indices.len() as u32;
        let released = remove_records(&mut inner, &indices)?;
        drop(inner);
        self.notify.notify_one();
        let _ = cleanup_off_runtime(released).await;
        Ok(count)
    }
}

// 返回需要清理续传材料的非活跃任务。调用方释放状态锁后再删除目录，
// 批量清除不会因为删除大量分片而阻塞快照与进度。
fn remove_records(inner: &mut Inner, indices: &[usize]) -> AppResult<Vec<TaskRecord>> {
    let ids: Vec<String> = indices
        .iter()
        .map(|index| inner.tasks[*index].id.clone())
        .collect();
    let inactive: Vec<TaskRecord> = indices
        .iter()
        .map(|index| &inner.tasks[*index])
        .filter(|task| !inner.active.contains_key(&task.id))
        .cloned()
        .collect();
    // 先校验归属。数据库拒绝删除时，完整保留记录与续传材料。
    for task in &inactive {
        if std::path::Path::new(&task.temp_dir).exists() {
            files::verify_owner(task)?;
        }
    }
    inner.store.delete_tasks(&ids)?;
    for id in &ids {
        if let Some(active) = inner.active.get(id) {
            active.cancel.cancel();
        }
    }
    let removed: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
    inner
        .tasks
        .retain(|task| !removed.contains(task.id.as_str()));
    // 活跃执行由 finish 回收目录，避免工具写入与目录删除竞争。
    // 清理失败只记录警告：记录已经移除，成品与用户文件不受影响。
    Ok(inactive)
}
