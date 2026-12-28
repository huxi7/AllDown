// [INPUT]: 依赖 browser 的受控页面与 models 的资源、目录及媒体契约。
// [OUTPUT]: 提供小鹅通域名识别、目录解析和执行时媒体刷新。
// [POS]: 平台适配边界。目录可结束显式登录；任务刷新仅租用后台页面。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

pub use crate::browser::policy::{is_xiaoe_url, validate_url};
use crate::{
    browser::Browser,
    models::{AppError, AppResult, CatalogResult, MediaSource, ResolveRequest, ResolvedItem},
};
use serde_json::Value;
use std::{collections::BTreeMap, time::Duration};
use url::Url;

const CATALOG_SCRIPT: &str = include_str!("catalog.js");
const MEDIA_SCRIPT: &str = include_str!("media.js");

pub async fn resolve_catalog(
    browser: &Browser,
    request: &ResolveRequest,
) -> AppResult<CatalogResult> {
    let source = validate_url(&request.url)?;
    let mut page = browser.visit_catalog(source.as_str()).await?;
    let result = page
        .cdp
        .evaluate(CATALOG_SCRIPT, Duration::from_secs(90))
        .await?;
    if result["login_required"] == true {
        return Err(login_error());
    }
    let raw_items = result["items"]
        .as_array()
        .ok_or_else(|| AppError::new("PAGE_STRUCTURE", "页面没有可读取的课程目录", false))?;
    let shop_id = source
        .host_str()
        .and_then(|host| host.split('.').next())
        .map(str::to_owned);
    let items = raw_items
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let raw_url = row["source_url"].as_str().unwrap_or("");
            let valid_url = validate_url(raw_url).is_ok();
            let available = row["available"] == true && valid_url;
            let kind = match row["resource_type"].as_u64().unwrap_or(0) {
                3 => "audio",
                4 => "video",
                2 => "replay_or_live",
                6 | 8 => "collection",
                _ => "unsupported",
            };
            ResolvedItem {
                platform: "xiaoe".into(),
                shop_id: shop_id.clone(),
                resource_id: row["resource_id"].as_str().unwrap_or("").into(),
                title: row["title"].as_str().unwrap_or("未命名课程").into(),
                chapter: row["chapter"]
                    .as_str()
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
                position: (index + 1) as u32,
                source_url: raw_url.into(),
                kind: kind.into(),
                available,
                unavailable_reason: unavailable_reason(row, valid_url),
                duration_seconds: row["duration_seconds"]
                    .as_f64()
                    .filter(|duration| duration.is_finite() && *duration > 0.0),
                estimated_size_bytes: None,
                audio_bitrate_kbps: None,
                video_sizes: Default::default(),
                video_heights: Default::default(),
                locked_formats: Default::default(),
            }
        })
        .collect::<Vec<_>>();
    if items.is_empty() {
        return Err(AppError::new(
            "CATALOG_EMPTY",
            "尚未找到音视频章节，请在专用 Chrome 打开课程目录后重新解析",
            false,
        ));
    }
    Ok(CatalogResult {
        request_id: request.request_id.clone(),
        title: result["title"].as_str().unwrap_or("小鹅通课程").into(),
        items,
        completeness: result["completeness"].as_str().unwrap_or("unknown").into(),
        reasons: result["reasons"]
            .as_array()
            .map(|reasons| {
                reasons
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        parent_url: result["parent"]["url"]
            .as_str()
            .filter(|value| validate_url(value).is_ok())
            .map(str::to_owned),
        parent_title: result["parent"]["title"].as_str().map(str::to_owned),
    })
}

pub async fn resolve_media(browser: &Browser, item: &ResolvedItem) -> AppResult<MediaSource> {
    validate_url(&item.source_url)?;
    let mut page = browser.visit(&item.source_url).await?;
    let result = page
        .cdp
        .evaluate(MEDIA_SCRIPT, Duration::from_secs(60))
        .await?;
    if let Some(code) = result["error"].as_str() {
        return Err(match code {
            "LOGIN_REQUIRED" => login_error(),
            "PROTECTED_MEDIA" => {
                AppError::new(code, "课程使用受保护的播放方式，当前版本无法导出", false)
            }
            "LIVE_UNSUPPORTED" => {
                AppError::new(code, "当前页面正在直播，首版支持点播与已有回放", false)
            }
            "ACCESS_DENIED" => AppError::new(code, "当前登录账号没有这节课的观看权限", false),
            "TRIAL_ONLY" => AppError::new(
                code,
                "当前只取得试看或试听片段，尚未取得整课媒体。请切换完整课程播放后重试",
                false,
            ),
            _ => AppError::new(
                "MEDIA_NOT_FOUND",
                "未找到可用播放地址，请在专用 Chrome 确认该课能播放后重试",
                false,
            ),
        });
    }
    let raw_url = result["url"]
        .as_str()
        .ok_or_else(|| AppError::new("MEDIA_NOT_FOUND", "页面未返回媒体地址", false))?;
    let media_url = Url::parse(raw_url)
        .map_err(|_| AppError::new("INVALID_MEDIA", "课程返回了无效媒体地址", false))?;
    if !matches!(media_url.scheme(), "https" | "http")
        || !media_url.username().is_empty()
        || media_url.password().is_some()
    {
        return Err(AppError::new(
            "INVALID_MEDIA",
            "课程媒体协议不受支持",
            false,
        ));
    }
    let mut headers = BTreeMap::new();
    headers.insert(
        "Referer".into(),
        result["referer"]
            .as_str()
            .unwrap_or(&item.source_url)
            .into(),
    );
    Ok(MediaSource {
        url: media_url.to_string(),
        headers,
        is_live: false,
    })
}

fn unavailable_reason(row: &Value, valid_url: bool) -> Option<String> {
    // 页面已给出的原因更具体，例如图文或无权限。缺链接只作为兜底原因。
    row["availability_reason"]
        .as_str()
        .filter(|reason| !reason.is_empty())
        .map(str::to_owned)
        .or_else(|| (!valid_url).then(|| "章节缺少已支持的店铺链接".into()))
}

fn login_error() -> AppError {
    AppError::new(
        "LOGIN_REQUIRED",
        "请先在 AllDown 专用 Chrome 登录该店铺，然后重新解析或继续任务",
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_reason_precedes_missing_link_reason() {
        let text = serde_json::json!({"availability_reason": "此条目不是音视频"});
        assert_eq!(
            unavailable_reason(&text, false).as_deref(),
            Some("此条目不是音视频")
        );
        let unlinked = serde_json::json!({"availability_reason": null});
        assert_eq!(
            unavailable_reason(&unlinked, false).as_deref(),
            Some("章节缺少已支持的店铺链接")
        );
        assert_eq!(unavailable_reason(&unlinked, true), None);
    }

    #[test]
    fn accepts_actual_shop_and_rejects_lookalikes() {
        assert!(
            validate_url("https://appm1dwjnky5483.h5.xet.pomoho.com/v4/course/alive/l_abc").is_ok()
        );
        assert!(validate_url("https://app1.h5.xet.citv.cn/v1/course/video/v_abc").is_ok());
        for url in [
            "http://app1.h5.xet.pomoho.com/",
            "https://h5.xet.pomoho.com.evil.test/",
            "https://evil-h5.xet.pomoho.com/",
            "https://user:secret@app1.h5.xet.pomoho.com/",
            "https://app1.h5.xet.pomoho.com:444/",
        ] {
            assert!(validate_url(url).is_err());
        }
    }
}
