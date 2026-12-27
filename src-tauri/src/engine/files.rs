// [INPUT]: 依赖任务身份、原件扩展名白名单及已验证临时成品。
// [OUTPUT]: 提供独占目录、无覆盖提交和提交窗口恢复。
// [POS]: 文件所有权边界。队列在状态锁内调用提交方法。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use super::process::io_error;
use crate::models::{AppError, AppResult, OutputMode, TaskRecord};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreparedOutput {
    pub path: PathBuf,
    pub extension: String,
    pub bytes: u64,
    pub mode: OutputMode,
    #[serde(default)]
    pub expected_duration: Option<f64>,
    #[serde(default)]
    pub integrity_version: u32,
}

pub fn prepare_directory(task: &TaskRecord) -> AppResult<PathBuf> {
    if uuid::Uuid::parse_str(&task.id).is_err() {
        return Err(ownership_error());
    }
    let output = Path::new(&task.output.directory);
    if !output.is_absolute() {
        return Err(AppError::new(
            "invalid_directory",
            "保存目录必须是绝对路径",
            false,
        ));
    }
    fs::create_dir_all(output).map_err(io_error)?;
    let parent = output.join(".alldown");
    reject_symlink(&parent)?;
    fs::create_dir_all(&parent).map_err(io_error)?;
    let directory = parent.join(&task.id);
    if Path::new(&task.temp_dir) != directory {
        return Err(ownership_error());
    }
    reject_symlink(&directory)?;
    if directory.exists() {
        verify_owner(task)?;
    } else {
        fs::create_dir(&directory).map_err(io_error)?;
        let mut marker = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(directory.join(".owner"))
            .map_err(io_error)?;
        marker.write_all(task.id.as_bytes()).map_err(io_error)?;
        marker.sync_all().map_err(io_error)?;
    }
    let probe = directory.join(format!(".link-check-{}", uuid::Uuid::new_v4()));
    if let Err(error) = fs::hard_link(directory.join(".owner"), &probe) {
        if [Some(libc::ENOSPC), Some(libc::EACCES), Some(libc::EPERM)]
            .contains(&error.raw_os_error())
        {
            return Err(io_error(error));
        }
        return Err(AppError::new(
            "unsupported_filesystem",
            "保存位置无法创建硬链接，请选择支持硬链接的本地目录",
            false,
        ));
    }
    fs::remove_file(probe).map_err(io_error)?;
    Ok(directory)
}
fn reject_symlink(path: &Path) -> AppResult<()> {
    if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return Err(ownership_error());
    }
    Ok(())
}
fn ownership_error() -> AppError {
    AppError::new(
        "temporary_ownership",
        "临时目录归属校验失败，已保留文件",
        false,
    )
}

pub fn verify_owner(task: &TaskRecord) -> AppResult<()> {
    let expected = Path::new(&task.output.directory)
        .join(".alldown")
        .join(&task.id);
    if expected != Path::new(&task.temp_dir) {
        return Err(ownership_error());
    }
    reject_symlink(expected.parent().expect("task directory has parent"))?;
    reject_symlink(&expected)?;
    if fs::read_to_string(expected.join(".owner")).map_err(io_error)? != task.id {
        return Err(ownership_error());
    }
    Ok(())
}

pub fn remember_prepared(task: &TaskRecord, prepared: &PreparedOutput) -> AppResult<()> {
    verify_owner(task)?;
    fs::File::open(&prepared.path)
        .map_err(io_error)?
        .sync_all()
        .map_err(io_error)?;
    let path = Path::new(&task.temp_dir).join(".prepared.json");
    let bytes = serde_json::to_vec(prepared).map_err(|_| ownership_error())?;
    let mut file = fs::File::create(&path).map_err(io_error)?;
    file.write_all(&bytes).map_err(io_error)?;
    file.sync_all().map_err(io_error)?;
    sync_directory(Path::new(&task.temp_dir))
}

pub fn previous_prepared(task: &TaskRecord) -> Option<PreparedOutput> {
    verify_owner(task).ok()?;
    let bytes = fs::read(Path::new(&task.temp_dir).join(".prepared.json")).ok()?;
    let prepared: PreparedOutput = serde_json::from_slice(&bytes).ok()?;
    if !(1..=2).contains(&prepared.integrity_version)
        || prepared.mode != task.output.mode
        || !valid_extension(&prepared)
    {
        return None;
    }
    if prepared.path != Path::new(&task.temp_dir).join(format!("ready.{}", prepared.extension)) {
        return None;
    }
    reject_symlink(&prepared.path).ok()?;
    (fs::metadata(&prepared.path).ok()?.len() == prepared.bytes && prepared.bytes > 0)
        .then_some(prepared)
}

fn valid_extension(prepared: &PreparedOutput) -> bool {
    if prepared.mode == OutputMode::Original {
        return super::original::allowed(&prepared.extension);
    }
    [
        "mp4", "mkv", "m4a", "mp3", "opus", "ogg", "flac", "wav", "aac", "webm", "mka",
    ]
    .contains(&prepared.extension.as_str())
}

pub fn final_path(task: &TaskRecord, extension: &str) -> PathBuf {
    let chapter = task
        .item
        .chapter
        .as_deref()
        .filter(|value| !value.is_empty());
    let name = match chapter {
        Some(chapter) => format!("{} - {}", chapter, task.item.title),
        None => task.item.title.clone(),
    };
    let safe = safe_name(&name);
    Path::new(&task.output.directory).join(format!(
        "{:03} {} [{}].{}",
        task.item.position,
        safe,
        &task.id[..8],
        extension
    ))
}
fn safe_name(name: &str) -> String {
    let mut cleaned = String::new();
    for character in name.chars() {
        let character = if character.is_control() || "/\\:*?\"<>|".contains(character) {
            '_'
        } else {
            character
        };
        if cleaned.len() + character.len_utf8() > 200 {
            break;
        }
        cleaned.push(character);
    }
    let cleaned = cleaned.trim_matches([' ', '.']);
    if cleaned.is_empty() {
        "未命名媒体".into()
    } else {
        cleaned.into()
    }
}

pub fn commit(prepared: &PreparedOutput, destination: &Path) -> AppResult<()> {
    match fs::hard_link(&prepared.path, destination) {
        Ok(()) => sync_directory(destination.parent().expect("output parent")),
        Err(error)
            if error.kind() == std::io::ErrorKind::AlreadyExists
                && same_file(&prepared.path, destination) =>
        {
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Err(AppError::new(
            "file_conflict",
            "目标文件已经存在，已保留现有文件与本次临时成品",
            false,
        )),
        Err(error) => Err(io_error(error)),
    }
}

pub fn recover_commit(task: &TaskRecord) -> bool {
    match (previous_prepared(task), task.final_path.as_ref()) {
        (Some(prepared), Some(destination)) => {
            prepared.integrity_version >= 2 && same_file(&prepared.path, Path::new(destination))
        }
        _ => false,
    }
}
fn same_file(first: &Path, second: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (fs::symlink_metadata(first), fs::symlink_metadata(second)) {
            (Ok(a), Ok(b)) => {
                a.is_file() && b.is_file() && a.ino() == b.ino() && a.dev() == b.dev()
            }
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (first, second);
        false
    }
}
fn sync_directory(directory: &Path) -> AppResult<()> {
    #[cfg(unix)]
    fs::File::open(directory)
        .map_err(io_error)?
        .sync_all()
        .map_err(io_error)?;
    Ok(())
}
pub fn cleanup(task: &TaskRecord) -> AppResult<()> {
    if !Path::new(&task.temp_dir).exists() {
        return Ok(());
    }
    verify_owner(task)?;
    fs::remove_dir_all(&task.temp_dir).map_err(io_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_remove_path_syntax() {
        assert_eq!(safe_name("../a:b/c\0"), "_a_b_c_");
    }
    #[test]
    fn chinese_titles_fit_filesystem_byte_limit() {
        let title = safe_name(&"非常长的课程名称".repeat(100));
        assert!(title.len() <= 200);
        assert!(title.is_char_boundary(title.len()));
    }
    #[test]
    #[cfg(unix)]
    fn a_symlink_to_staging_is_not_a_committed_file() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("ready.mp4");
        let dest = root.path().join("final.mp4");
        fs::write(&source, b"new").unwrap();
        std::os::unix::fs::symlink(&source, &dest).unwrap();
        let prepared = PreparedOutput {
            path: source,
            extension: "mp4".into(),
            bytes: 3,
            mode: OutputMode::Video,
            expected_duration: None,
            integrity_version: 2,
        };
        assert_eq!(commit(&prepared, &dest).unwrap_err().code, "file_conflict");
    }
    #[test]
    fn atomic_commit_never_overwrites_unrelated_file() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("ready.mp4");
        let dest = root.path().join("final.mp4");
        fs::write(&source, b"new").unwrap();
        fs::write(&dest, b"old").unwrap();
        let prepared = PreparedOutput {
            path: source,
            extension: "mp4".into(),
            bytes: 3,
            mode: OutputMode::Video,
            expected_duration: None,
            integrity_version: 2,
        };
        assert_eq!(commit(&prepared, &dest).unwrap_err().code, "file_conflict");
        assert_eq!(fs::read(&dest).unwrap(), b"old");
    }
}
