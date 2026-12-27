// [INPUT]: 接收应用数据目录、任务记录与设置。
// [OUTPUT]: 提供 SQLite 事务读写、记录删除与版本校验；空批次不开事务，语句走缓存。
// [POS]: 持久队列的唯一存储实现，缺失输出模式即拒绝加载。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use crate::models::{AppError, AppResult, Settings, TaskRecord};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

pub struct Store {
    connection: Connection,
    _lock: std::fs::File,
}
impl Store {
    pub fn open(directory: &Path) -> AppResult<Self> {
        std::fs::create_dir_all(directory).map_err(crate::engine::process::io_error)?;
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("queue.lock"))
            .map_err(crate::engine::process::io_error)?;
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
                return Err(AppError::new(
                    "app_already_running",
                    "另一个 AllDown 进程正在使用此队列，请先关闭该实例",
                    false,
                ));
            }
        }
        let connection =
            Connection::open(directory.join("queue.sqlite")).map_err(database_error)?;
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(database_error)?;
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(database_error)?;
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(database_error)?;
        if version > 1 {
            return Err(AppError::new(
                "database_version",
                "队列由较新版本创建，请使用较新版本 AllDown",
                false,
            ));
        }
        connection.execute_batch("BEGIN IMMEDIATE;
            CREATE TABLE IF NOT EXISTS tasks (id TEXT PRIMARY KEY NOT NULL, record TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS settings (id INTEGER PRIMARY KEY CHECK(id = 1), record TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS source_cooldowns (origin TEXT PRIMARY KEY NOT NULL, until_ms INTEGER NOT NULL);
            PRAGMA user_version = 1;
            COMMIT;").map_err(database_error)?;
        Ok(Self {
            connection,
            _lock: lock,
        })
    }
    pub fn tasks(&self) -> AppResult<Vec<TaskRecord>> {
        let mut statement = self
            .connection
            .prepare("SELECT record FROM tasks ORDER BY rowid")
            .map_err(database_error)?;
        let records = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(database_error)?;
        records
            .map(|row| {
                let json = row.map_err(database_error)?;
                serde_json::from_str(&json).map_err(|_| {
                    AppError::new(
                        "database_record",
                        "队列记录格式无效，原始数据库已保留",
                        false,
                    )
                })
            })
            .collect()
    }
    pub fn cooldowns(&self) -> AppResult<std::collections::HashMap<String, i64>> {
        let mut statement = self
            .connection
            .prepare("SELECT origin, until_ms FROM source_cooldowns")
            .map_err(database_error)?;
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(database_error)?;
        rows.map(|row| row.map_err(database_error)).collect()
    }
    pub fn save_cooldown(&mut self, origin: &str, until: i64) -> AppResult<()> {
        self.connection.execute("INSERT INTO source_cooldowns(origin,until_ms) VALUES (?1,?2) ON CONFLICT(origin) DO UPDATE SET until_ms=MAX(until_ms,excluded.until_ms)", params![origin,until]).map_err(database_error)?;
        Ok(())
    }
    pub fn settings(&self) -> AppResult<Option<Settings>> {
        let json: Option<String> = self
            .connection
            .query_row("SELECT record FROM settings WHERE id = 1", [], |row| {
                row.get(0)
            })
            .optional()
            .map_err(database_error)?;
        json.map(|json| {
            serde_json::from_str(&json)
                .map_err(|_| AppError::new("database_record", "保存的设置无法读取", false))
        })
        .transpose()
    }
    pub fn save_tasks(&mut self, tasks: &[TaskRecord]) -> AppResult<()> {
        // 调度每秒保存认领批次。空批次直接返回，不进入 SQLite。
        if tasks.is_empty() {
            return Ok(());
        }
        let transaction = self.connection.transaction().map_err(database_error)?;
        {
            let mut upsert = transaction.prepare_cached("INSERT INTO tasks(id,record) VALUES (?1,?2) ON CONFLICT(id) DO UPDATE SET record=excluded.record").map_err(database_error)?;
            for task in tasks {
                let json = serde_json::to_string(task)
                    .map_err(|_| AppError::new("database_record", "任务无法保存", false))?;
                upsert
                    .execute(params![task.id, json])
                    .map_err(database_error)?;
            }
        }
        transaction.commit().map_err(database_error)
    }
    pub fn delete_tasks(&mut self, ids: &[String]) -> AppResult<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let transaction = self.connection.transaction().map_err(database_error)?;
        {
            let mut delete = transaction
                .prepare_cached("DELETE FROM tasks WHERE id = ?1")
                .map_err(database_error)?;
            for id in ids {
                delete.execute([id]).map_err(database_error)?;
            }
        }
        transaction.commit().map_err(database_error)
    }
    pub fn save_settings(&mut self, settings: &Settings) -> AppResult<()> {
        let json = serde_json::to_string(settings)
            .map_err(|_| AppError::new("database_record", "设置无法保存", false))?;
        self.connection.execute("INSERT INTO settings(id,record) VALUES (1,?1) ON CONFLICT(id) DO UPDATE SET record=excluded.record", [json]).map_err(database_error)?;
        Ok(())
    }
}
fn database_error(error: rusqlite::Error) -> AppError {
    let code = error.sqlite_error_code();
    if code == Some(rusqlite::ErrorCode::DiskFull) {
        return AppError::new("disk_full", "磁盘空间不足，队列无法保存", false);
    }
    AppError::new(
        "database_error",
        "本地队列读写失败，原始数据库与临时文件已保留",
        false,
    )
}
