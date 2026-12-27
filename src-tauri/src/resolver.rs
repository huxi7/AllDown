// [INPUT]: 依赖平台适配器、专用浏览器与打包工具。
// [OUTPUT]: 按导航目标或媒体身份合并多来源目录，执行时返回 Delivery。
// [POS]: 统一适配入口，队列通过 MediaResolver 请求新播放地址。小鹅通 HTTP 链接升级为 HTTPS。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
use crate::{
    adapters,
    browser::{sites, Browser},
    generic, links,
    models::*,
    tools::Tools,
    xiaoe,
};
use futures_util::{stream, StreamExt};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub struct Resolver {
    pub browser: Arc<Browser>,
    pub tools: Tools,
    pub(crate) gallery: crate::gallery::Gallery,
}

pub fn validate_url(raw: &str) -> AppResult<url::Url> {
    let url = url::Url::parse(raw.trim())
        .map_err(|_| AppError::new("INVALID_URL", "请输入完整的 http 或 https 链接。", false))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(AppError::new(
            "INVALID_URL",
            "链接必须使用 HTTP(S)，且不能含账户凭证。",
            false,
        ));
    }
    Ok(url)
}

pub fn is_xiaoe(url: &url::Url) -> bool {
    crate::browser::policy::is_xiaoe_url(url.as_str())
}

// 作者目录间共享 next:2 等局部编号。导航按完整目标（含翻页片段）合并。
fn catalog_key(item: &ResolvedItem) -> (String, Option<String>, bool, String) {
    let navigation = is_navigation(&item.kind);
    let identity = if navigation {
        &item.source_url
    } else {
        &item.resource_id
    };
    (
        item.platform.clone(),
        item.shop_id.clone(),
        navigation,
        identity.clone(),
    )
}

impl Resolver {
    pub fn new(browser: Arc<Browser>, tools: Tools) -> Self {
        Self {
            browser,
            tools,
            gallery: Default::default(),
        }
    }
    pub async fn catalog(&self, request: &ResolveRequest) -> AppResult<CatalogResult> {
        let links = links::extract(&request.url)?;
        if links.len() == 1 {
            return self
                .single(&ResolveRequest {
                    url: links[0].clone(),
                    ..request.clone()
                })
                .await;
        }
        let count = links.len();
        let jobs = stream::iter(links.into_iter().map(|url| async move {
            self.single(&ResolveRequest {
                url,
                ..request.clone()
            })
            .await
        }))
        .buffered(3);
        futures_util::pin_mut!(jobs);
        let mut items = vec![];
        let mut reasons = vec![];
        let mut seen = std::collections::HashSet::new();
        let mut index = 0;
        while let Some(result) = jobs.next().await {
            index += 1;
            match result {
                Ok(catalog) => {
                    if catalog.completeness == "unknown" {
                        reasons.push(format!("第 {index} 条链接的目录总数未知。"));
                    }
                    reasons.extend(
                        catalog
                            .reasons
                            .into_iter()
                            .map(|r| format!("第 {index} 条链接 · {r}")),
                    );
                    for mut item in catalog.items {
                        if !seen.insert(catalog_key(&item)) {
                            continue;
                        }
                        if items.len() == 1000 {
                            reasons.push("仅显示前 1000 项，请分批导入。".into());
                            break;
                        }
                        item.position = items.len() as u32 + 1;
                        items.push(item);
                    }
                }
                Err(error) => reasons.push(format!("第 {index} 条链接 · {}", error.message)),
            }
        }
        if items.is_empty() {
            return Err(AppError::new("empty_catalog", reasons.join(" "), false));
        }
        Ok(CatalogResult {
            request_id: request.request_id.clone(),
            title: format!("{count} 条链接"),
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

    async fn single(&self, request: &ResolveRequest) -> AppResult<CatalogResult> {
        let url = links::parse(&request.url)?;
        if links::telegram(&url) {
            return self.telegram_catalog(request).await;
        }
        if links::image(&url) {
            let title = url
                .path_segments()
                .and_then(|mut p| p.next_back())
                .unwrap_or("图片");
            let id = hex::encode(Sha256::digest(url.as_str().as_bytes()));
            return adapters::catalog(
                json!({"title":title,"items":[{"kind":"image","resource_id":id,"title":title,"source_url":url.as_str()}]}),
                request,
                "image",
            );
        }
        if let Some(site) = sites::lookup(&url) {
            return self.site_catalog(site, request).await;
        }
        if is_xiaoe(&url) {
            // 店铺只接受 HTTPS。用户粘贴的 HTTP 链接在导航前升级，而非拒绝。
            let request = ResolveRequest {
                url: secure_shop_url(url).into(),
                ..request.clone()
            };
            xiaoe::resolve_catalog(&self.browser, &request).await
        } else {
            generic::resolve_catalog(&self.tools, request).await
        }
    }
}

fn secure_shop_url(mut url: url::Url) -> url::Url {
    if url.scheme() == "http" {
        let _ = url.set_scheme("https");
    }
    url
}

#[async_trait::async_trait]
impl MediaResolver for Resolver {
    async fn resolve_media(&self, item: &ResolvedItem, output: &OutputSpec) -> AppResult<Delivery> {
        let url = links::validate_item_url(item)?;
        if links::telegram(&url) {
            return self.telegram_preview(item).await;
        }
        if item.platform == "image" && links::image(&url) {
            return Ok(Delivery::Original(OriginalSource::Web {
                urls: vec![url.into()],
                headers: Default::default(),
            }));
        }
        if item.platform == "xiaoe" || is_xiaoe(&url) {
            return xiaoe::resolve_media(&self.browser, item)
                .await
                .map(Delivery::Page);
        }
        if let Some(site) = sites::lookup(&url) {
            if let Some(delivery) = self.site_media(site, item, output).await? {
                return Ok(delivery);
            }
        }
        Ok(Delivery::Page(MediaSource {
            url: url.into(),
            headers: Default::default(),
            is_live: false,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn author_links_keep_separate_pagination_but_merge_duplicate_media() {
        let url = "https://space.bilibili.com/1/upload/opus#alldown_page=2";
        let request = ResolveRequest {
            request_id: "batch".into(),
            url: url.into(),
            session_ref: None,
        };
        let mut row = adapters::catalog(
            json!({"items":[{
                "kind":"collection", "title":"下一页", "resource_id":"next:2", "source_url":url
            }]}),
            &request,
            "bilibili",
        )
        .unwrap()
        .items
        .remove(0);
        for kind in ["collection", "post", "image", "video"] {
            row.kind = kind.into();
            let mut second = row.clone();
            second.source_url = url.replace("/1/", "/2/");
            assert_eq!(
                catalog_key(&row) == catalog_key(&second),
                matches!(kind, "image" | "video")
            );
        }
    }

    #[test]
    fn routes_known_shop_without_suffix_confusion() {
        assert!(is_xiaoe(
            &validate_url("https://app1.h5.xet.pomoho.com/v4/course/alive/l_1").unwrap()
        ));
        assert!(!is_xiaoe(
            &validate_url("https://h5.xet.pomoho.com.evil.example/a").unwrap()
        ));
        assert!(validate_url("file:///etc/passwd").is_err());
        assert!(validate_url("https://user:pass@example.com").is_err());
    }

    #[test]
    fn plain_http_shop_links_are_upgraded_before_navigation() {
        let upgraded = secure_shop_url(
            validate_url(" http://app1.h5.xet.citv.cn/p/course/video/v_1 ").unwrap(),
        );
        assert_eq!(
            upgraded.as_str(),
            "https://app1.h5.xet.citv.cn/p/course/video/v_1"
        );
        assert!(crate::browser::policy::validate_url(upgraded.as_str()).is_ok());
    }
}
