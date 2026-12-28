// [INPUT]: 受监督的内嵌 yt-dlp、Chrome 站点会话、公开分享页。
// [OUTPUT]: 站点目录、画质权限、执行期媒体描述和公开预览。
// [POS]: 适配进程与 Rust 契约的唯一转换层。会话只走标准输入。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
use crate::{
    browser::sites::Site,
    engine::{self, process},
    generic, links,
    models::*,
    resolver::Resolver,
    tools::Tools,
};
use serde_json::{json, Value};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn invalid() -> AppError {
    AppError::new(
        "adapter_invalid",
        "媒体工具未返回有效的站点数据，请重新解析。",
        false,
    )
}

async fn call(tools: &Tools, request: Value) -> AppResult<Value> {
    let input = serde_json::to_vec(&request).map_err(|_| invalid())?;
    let output = process::run_with(
        &tools.yt_dlp,
        &["--alldown-media".into()],
        &CancellationToken::new(),
        process::RunOptions {
            input: Some(input.into()),
            on_line: None,
            idle_timeout: Some(Duration::from_secs(120)),
        },
    )
    .await?;
    if output.code != 0 {
        return Err(invalid());
    }
    let result: Value = serde_json::from_str(&output.stdout).map_err(|_| invalid())?;
    if let Some(code) = result["error"].as_str() {
        let mut error = AppError::new(
            code,
            result["message"].as_str().unwrap_or("站点未返回媒体"),
            result["retryable"] == true,
        );
        error.retry_after_secs = result["retry_after_secs"].as_u64();
        return Err(error);
    }
    if !result.is_object() {
        return Err(invalid());
    }
    Ok(result)
}

impl Resolver {
    pub(crate) async fn telegram_catalog(
        &self,
        request: &ResolveRequest,
    ) -> AppResult<CatalogResult> {
        let payload = json!({"action":"catalog","provider":"telegram","include_originals":true,"url":request.url});
        let mut reply = call(&self.tools, payload).await?;
        let originals = reply["originals"].take();
        let result = catalog(reply, request, "telegram")?;
        self.gallery.store_messages(&result.items, originals);
        Ok(result)
    }

    pub(crate) async fn telegram_preview(&self, item: &ResolvedItem) -> AppResult<Delivery> {
        let _guard = self.gallery.refresh(&item.source_url).await;
        if let Some(asset) = self.gallery.take(item) {
            return delivery(asset);
        }
        self.telegram_catalog(&ResolveRequest {
            url: item.source_url.clone(),
            session_ref: None,
            request_id: String::new(),
        })
        .await?;
        delivery(self.gallery.take(item).ok_or_else(|| {
            AppError::new(
                "resource_unavailable",
                "该公开预览已更改，请重新解析。",
                false,
            )
        })?)
    }

    async fn site_request(
        &self,
        site: &Site,
        url: &str,
        selection: Option<(&ResolvedItem, &OutputSpec)>,
        interactive: bool,
    ) -> AppResult<Option<Value>> {
        let cookies = self.browser.cookies(site, interactive).await?;
        if cookies.is_empty() && site.use_generic_without_session() {
            return Ok(None);
        }
        let mut payload = json!({"provider":"sites","action":"catalog","include_originals":selection.is_none(),"url":url,"cookies":cookies,
            "ffmpeg":self.tools.ffmpeg,"deno":self.tools.deno});
        let mut author = None;
        if let Some((item, output)) = selection {
            payload["action"] = json!("resolve");
            payload["resource_id"] = json!(item.resource_id);
            if output.mode != OutputMode::Original {
                payload["format"] = json!(engine::format_selector(output));
            }
        } else if interactive
            && site.name == "douyin"
            && ["/user/", "/share/user/"]
                .iter()
                .any(|p| links::parse(url).is_ok_and(|u| u.path().starts_with(p)))
        {
            let page = self.browser.author_page().await?;
            payload["page_ws_url"] = json!(page.socket);
            author = Some(page);
        }
        let reply = call(&self.tools, payload).await;
        drop(author);
        reply.map(Some)
    }

    pub(crate) async fn site_catalog(
        &self,
        site: &Site,
        request: &ResolveRequest,
    ) -> AppResult<CatalogResult> {
        if let Some(mut reply) = self.site_request(site, &request.url, None, true).await? {
            let originals = reply["originals"].take();
            let result = catalog(reply, request, site.name)?;
            self.gallery.store(&request.url, originals);
            return Ok(result);
        }
        generic::resolve_catalog(&self.tools, request)
            .await
            .map_err(|e| {
                if e.code == "platform_login_required" {
                    AppError::new(
                        "login_required",
                        "请在专用 Chrome 中登录该网站后重新解析。",
                        false,
                    )
                } else {
                    e
                }
            })
    }

    pub(crate) async fn site_media(
        &self,
        site: &Site,
        item: &ResolvedItem,
        output: &OutputSpec,
    ) -> AppResult<Option<Delivery>> {
        let reply = if output.mode == OutputMode::Original {
            // 同帖多个排队任务在重启后共享首次刷新，成功取走的条目重试时重新获取。
            let _guard = self.gallery.refresh(&item.source_url).await;
            if let Some(asset) = self.gallery.take(item) {
                asset
            } else {
                let Some(mut catalog) = self
                    .site_request(site, &item.source_url, None, false)
                    .await?
                else {
                    return Ok(None);
                };
                self.gallery
                    .store(&item.source_url, catalog["originals"].take());
                self.gallery.take(item).ok_or_else(|| {
                    AppError::new(
                        "resource_unavailable",
                        "原作品或登录账号已更改，请重新解析。",
                        false,
                    )
                })?
            }
        } else {
            let Some(reply) = self
                .site_request(site, &item.source_url, Some((item, output)), false)
                .await?
            else {
                return Ok(None);
            };
            reply
        };
        delivery(reply).map(Some)
    }
}

fn delivery(mut reply: Value) -> AppResult<Delivery> {
    let delivery = if reply["info"].is_object() {
        Delivery::Tracks(reply["info"].take())
    } else if let Some(text) = reply["text"].as_str().filter(|s| !s.is_empty()) {
        Delivery::Original(OriginalSource::Text(text.to_string()))
    } else {
        let urls = serde_json::from_value(reply["urls"].take()).map_err(|_| invalid())?;
        let headers = if reply["headers"].is_null() {
            Default::default()
        } else {
            serde_json::from_value(reply["headers"].take()).map_err(|_| invalid())?
        };
        Delivery::Original(OriginalSource::Web { urls, headers })
    };
    Ok(delivery)
}

pub(crate) fn catalog(
    reply: Value,
    request: &ResolveRequest,
    platform: &str,
) -> AppResult<CatalogResult> {
    let mut reasons: Vec<String> =
        serde_json::from_value(reply.get("reasons").cloned().unwrap_or_else(|| json!([])))
            .map_err(|_| invalid())?;
    let rows = reply["items"].as_array().ok_or_else(invalid)?;
    if rows.len() > 1000 {
        reasons.push("仅显示前 1000 项，请分批导入。".into());
    }
    let mut items = Vec::new();
    for row in rows.iter().take(1000) {
        let field = |key: &str| {
            row[key]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(String::from)
                .ok_or_else(invalid)
        };
        let kind = field("kind")?;
        let estimates = generic::media_estimates(&row["metadata"]);
        let item = ResolvedItem {
            platform: platform.into(),
            shop_id: None,
            resource_id: field("resource_id")?,
            title: field("title")?,
            chapter: row["chapter"].as_str().map(String::from),
            position: items.len() as u32 + 1,
            source_url: field("source_url")?,
            available: !is_navigation(&kind),
            kind,
            unavailable_reason: None,
            duration_seconds: row["duration_seconds"].as_f64().filter(|d| *d > 0.),
            estimated_size_bytes: row["estimated_size_bytes"].as_u64().or(estimates.size),
            audio_bitrate_kbps: estimates.audio_bitrate,
            video_sizes: estimates.video_sizes,
            video_heights: estimates.video_heights,
            locked_formats: row["locked_formats"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect(),
        };
        links::validate_item_url(&item)?;
        items.push(item);
    }
    if items.is_empty() {
        return Err(AppError::new(
            "empty_catalog",
            reasons
                .first()
                .map(String::as_str)
                .unwrap_or("未找到可下载的媒体。"),
            false,
        ));
    }
    Ok(CatalogResult {
        request_id: request.request_id.clone(),
        title: reply["title"].as_str().unwrap_or(platform).into(),
        items,
        completeness: if reasons.is_empty() {
            "complete"
        } else {
            "partial"
        }
        .into(),
        reasons,
        parent_url: None,
        parent_title: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn gallery_data_stays_in_memory_and_is_consumed_once() {
        let request = ResolveRequest {
            url: "https://x.com/user/status/55".into(),
            session_ref: None,
            request_id: "test".into(),
        };
        let mut response = json!({"title":"图库","items":[{"title":"第一张","kind":"image","resource_id":"image:1","source_url":request.url}],
            "originals":{"image:1":{"urls":["https://example.test/cdn?token=SECRET"]}}});
        let cache = crate::gallery::Gallery::default();
        cache.store(&request.url, response["originals"].take());
        let result = catalog(response, &request, "twitter").unwrap();
        assert!(!serde_json::to_string(&result).unwrap().contains("SECRET"));
        assert!(cache.take(&result.items[0]).is_some());
        assert!(cache.take(&result.items[0]).is_none());
    }

    #[tokio::test]
    async fn channel_previews_are_cached_by_concrete_message_and_need_no_account() {
        let request = ResolveRequest {
            url: "https://t.me/demo".into(),
            session_ref: None,
            request_id: "test".into(),
        };
        let mut response = json!({"items":[
            {"title":"照片","kind":"image","resource_id":"web-1","source_url":"https://t.me/demo/1"},
            {"title":"短片","kind":"video","resource_id":"web-2","source_url":"https://t.me/demo/2"}],
            "originals":{"web-1":{"urls":["https://cdn1.telesco.pe/file/sample"]},"web-2":{"urls":["https://cdn1.telesco.pe/file/second"]}}});
        let originals = response["originals"].take();
        let result = catalog(response, &request, "telegram").unwrap();
        let cache = crate::gallery::Gallery::default();
        cache.store_messages(&result.items, originals);
        for row in result.items {
            assert!(matches!(
                delivery(cache.take(&row).unwrap()).unwrap(),
                Delivery::Original(OriginalSource::Web { .. })
            ));
        }
    }
}
