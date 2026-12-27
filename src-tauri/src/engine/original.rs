// [INPUT]: 原件来源、任务私有目录、进度通道与取消令牌。
// [OUTPUT]: 返回通过内容校验的原件，恢复时复核扩展名与内容。
// [POS]: 原件传输入口，复核 Pixiv 页路径。files 负责命名和提交。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
use super::{
    export,
    files::{self, PreparedOutput},
    process,
    progress::Meter,
    Progress,
};
use crate::{models::*, resolver::validate_url, tools::Tools};
use serde_json::json;
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;

const EXTENSIONS: &str = "jpg png gif webp avif heic heif bmp tiff mp4 mov webm txt";
pub(super) fn allowed(extension: &str) -> bool {
    EXTENSIONS.split_ascii_whitespace().any(|s| s == extension)
}
pub(super) fn invalid() -> AppError {
    AppError::new(
        "media_invalid",
        "原件格式无效或内容不完整，请重新解析。",
        false,
    )
}

pub(crate) fn identify(head: &[u8]) -> Option<&'static str> {
    if head.len() < 12 {
        return None;
    }
    Some(match head {
        [0xff, 0xd8, 0xff, ..] => "jpg",
        [137, 80, 78, 71, 13, 10, 26, 10, ..] => "png",
        _ if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") => "gif",
        _ if head.starts_with(b"RIFF") && &head[8..12] == b"WEBP" => "webp",
        _ if head.starts_with(b"BM") => "bmp",
        _ if head.starts_with(b"II*\0") || head.starts_with(b"MM\0*") => "tiff",
        _ if head.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) => "webm",
        _ if &head[4..8] == b"ftyp" => match &head[8..12] {
            b"avif" | b"avis" => "avif",
            b"heic" | b"heix" | b"hevc" | b"hevx" => "heic",
            b"mif1" | b"msf1" => "heif",
            b"qt  " => "mov",
            _ => "mp4",
        },
        _ => return None,
    })
}

async fn detected(path: &Path) -> AppResult<&'static str> {
    let mut file = fs::File::open(path).await.map_err(process::io_error)?;
    let mut head = [0; 32];
    let count = file.read(&mut head).await.map_err(process::io_error)?;
    let ext = identify(&head[..count]).ok_or_else(invalid)?;
    let size = file.metadata().await.map_err(process::io_error)?.len();
    if size < 32 {
        return Err(invalid());
    }
    if ext == "png" && &head[12..16] != b"IHDR" {
        return Err(invalid());
    }
    if ext == "webp" && u32::from_le_bytes(head[4..8].try_into().unwrap()) as u64 + 8 > size {
        return Err(invalid());
    }
    if matches!(ext, "jpg" | "png" | "gif") {
        use tokio::io::AsyncSeekExt;
        let mut tail = [0; 12];
        file.seek(std::io::SeekFrom::End(-12))
            .await
            .map_err(process::io_error)?;
        file.read_exact(&mut tail)
            .await
            .map_err(process::io_error)?;
        if !match ext {
            "jpg" => tail.windows(2).any(|w| w == [0xff, 0xd9]),
            "png" => &tail[4..8] == b"IEND",
            _ => tail.ends_with(b";"),
        } {
            return Err(invalid());
        }
    }
    Ok(ext)
}

pub(super) async fn validate(
    task: &TaskRecord,
    ready: &PreparedOutput,
    tools: &Tools,
    cancel: &CancellationToken,
) -> AppResult<()> {
    if !allowed(&ready.extension)
        || ready.bytes == 0
        || !fs::symlink_metadata(&ready.path)
            .await
            .map_err(process::io_error)?
            .is_file()
    {
        return Err(invalid());
    }
    match task.item.kind.as_str() {
        "image" | "animation" | "video" => {
            let format = detected(&ready.path).await?;
            let video = matches!(format, "mp4" | "mov" | "webm");
            if format != ready.extension || video != (task.item.kind != "image") {
                return Err(invalid());
            }
            if video {
                export::validate(&ready.path, &OutputMode::Original, None, tools, cancel).await?;
            }
        }
        "text" if ready.extension == "txt" && ready.bytes <= 16 * 1024 * 1024 => {
            if fs::read_to_string(&ready.path)
                .await
                .map_err(|_| invalid())?
                .trim()
                .is_empty()
            {
                return Err(invalid());
            }
        }
        _ => return Err(invalid()),
    }
    Ok(())
}

pub(super) async fn download(
    task: &TaskRecord,
    asset: OriginalSource,
    tools: &Tools,
    cancel: &CancellationToken,
    tx: mpsc::UnboundedSender<Progress>,
) -> AppResult<PreparedOutput> {
    let path = Path::new(&task.temp_dir).join("original.part");
    let _ = tx.send(Progress::state(TaskState::Downloading));
    let extension = match asset {
        OriginalSource::Text(text) => {
            let mut file = fresh(&path).await?;
            file.write_all(text.as_bytes())
                .await
                .map_err(process::io_error)?;
            file.flush().await.map_err(process::io_error)?;
            "txt".to_owned()
        }
        OriginalSource::Web { urls, headers } => {
            let client = reqwest::Client::builder()
                .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/130.0.0.0 Safari/537.36")
                .connect_timeout(Duration::from_secs(15))
                .read_timeout(Duration::from_secs(45))
                .build()
                .map_err(|_| invalid())?;
            let mut result = Err(invalid());
            for url in urls.iter().take(8) {
                result = tokio::select! {
                    res = transfer(&client, url, &headers, &path, &tx, task.item.platform == "pixiv") => res,
                    _ = cancel.cancelled() => return Err(process::cancelled())
                };
                if result.as_ref().err().is_none_or(|e| {
                    !matches!(
                        e.code.as_str(),
                        "network" | "media_invalid" | "access_denied"
                    )
                }) {
                    break;
                }
            }
            result?.to_owned()
        }
    };
    process::check_cancel(cancel)?;
    let ready = PreparedOutput {
        path: path.with_file_name(format!("ready.{extension}")),
        extension,
        mode: OutputMode::Original,
        bytes: fs::metadata(&path).await.map_err(process::io_error)?.len(),
        expected_duration: None,
        integrity_version: 2,
    };
    fs::rename(&path, &ready.path)
        .await
        .map_err(process::io_error)?;
    validate(task, &ready, tools, cancel).await?;
    files::remember_prepared(task, &ready)?;
    Ok(ready)
}

async fn fresh(path: &Path) -> AppResult<fs::File> {
    match fs::remove_file(path).await {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(process::io_error(e)),
        _ => {}
    }
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .await
        .map_err(process::io_error)
}
fn network(_: reqwest::Error) -> AppError {
    AppError::new("network", "无法完整读取原件，请检查网络后重试。", true)
}

fn same_pixiv_page(source: &str, target: &url::Url) -> bool {
    target.scheme() == "https"
        && target
            .host_str()
            .is_some_and(|host| host.ends_with(".pximg.net"))
        && target.port().is_none()
        && target.fragment().is_none()
        && target.path().starts_with("/img-original/img/")
        && validate_url(source).is_ok_and(|original| original.path() == target.path())
}

async fn transfer(
    client: &reqwest::Client,
    url: &str,
    headers: &BTreeMap<String, String>,
    path: &Path,
    tx: &mpsc::UnboundedSender<Progress>,
    pixiv: bool,
) -> AppResult<&'static str> {
    let request = web_request(client, url, headers)?;
    let mut response = request.send().await.map_err(network)?;
    match response.status().as_u16() {
        200 => {}
        429 => return Err(process::classify("HTTP Error 429: Too Many Requests", 1)),
        401 | 403 | 404 => {
            return Err(AppError::new(
                "access_denied",
                "来源未提供原件，请检查权限或重新解析。",
                false,
            ))
        }
        _ => {
            return Err(AppError::new(
                "network",
                "原件请求未成功，请稍后重试。",
                true,
            ))
        }
    }
    if response
        .headers()
        .contains_key(reqwest::header::CONTENT_RANGE)
        || (pixiv && !same_pixiv_page(url, response.url()))
    {
        return Err(invalid());
    }
    let size = response.content_length();
    let mut meter = Meter::new(vec![size]);
    let mut file = fresh(path).await?;
    let mut downloaded = 0u64;
    let mut last = Instant::now();
    while let Some(data) = response.chunk().await.map_err(network)? {
        downloaded += data.len() as u64;
        if downloaded > 2 * 1024 * 1024 * 1024 {
            return Err(invalid());
        }
        file.write_all(&data).await.map_err(process::io_error)?;
        if last.elapsed() >= Duration::from_millis(300) || Some(downloaded) == size {
            last = Instant::now();
            let _ = tx.send(meter.update(
                0,
                &json!({"downloaded_bytes":downloaded,"total_bytes":size}),
                last,
            ));
        }
    }
    if size.is_some_and(|expected| expected != downloaded) {
        return Err(invalid());
    }
    file.flush().await.map_err(process::io_error)?;
    detected(path).await
}

pub(crate) fn web_request(
    client: &reqwest::Client,
    url: &str,
    headers: &BTreeMap<String, String>,
) -> AppResult<reqwest::RequestBuilder> {
    let mut request = client.get(validate_url(url)?);
    for (key, value) in headers {
        if matches!(
            key.to_ascii_lowercase().as_str(),
            "referer" | "origin" | "user-agent" | "accept"
        ) {
            request = request.header(key, value);
        }
    }
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pixiv_redirects_keep_the_original_work_and_page() {
        let url = "https://i.pximg.net/img-original/img/2026/10/19/72_p0.jpg";
        let matches = |target: String| same_pixiv_page(url, &validate_url(&target).unwrap());
        assert!(matches(url.replace("i.pximg", "i2.pximg")));
        assert!(!matches(url.replace("p0", "p1")));
        assert!(!matches(url.replace("i.pximg.net", "other.example")));
        assert!(!matches(url.replace("img-original", "placeholder")));
    }

    #[tokio::test]
    async fn html_and_partial_images_are_not_saved_as_originals() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.jpg");
        for bytes in [
            b"<html>sign in</html>".as_slice(),
            b"\xff\xd8\xffdata without a valid end marker.............",
        ] {
            fs::write(&path, bytes).await.unwrap();
            assert_eq!(detected(&path).await.unwrap_err().code, "media_invalid");
        }
        assert!(!allowed("../payload"));
        assert!(!allowed("app"));
    }
}
