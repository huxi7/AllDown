// [INPUT]: 专属 Chrome 端点、已解析的网页地址。
// [OUTPUT]: 站点归属、固定登录入口、按来源筛选的会话与抖音作者页标签。
// [POS]: 浏览器与媒体解析器的权限边界。小鹅通独立使用 policy。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use super::{browser_error, verify_socket, Browser, Cdp, Visibility};
use crate::models::AppResult;
use serde_json::{json, Value};
use std::time::Duration;
use url::Url;

pub(crate) struct Site {
    pub name: &'static str,
    pub home: &'static str,
    aliases: &'static [&'static str],
    cookies: &'static [&'static str],
}

macro_rules! site {
    ($name:literal,$home:literal,[$($alias:literal),*],[$($domain:literal),*]) => {
        Site { name:$name, home:concat!("https://",$home,"/"), aliases:&[$($alias),*], cookies:&[$($domain),*] }
    }
}

static SITES: &[Site] = &[
    site!(
        "douyin",
        "www.douyin.com",
        ["douyin.com", "iesdouyin.com"],
        ["douyin.com"]
    ),
    site!(
        "kuaishou",
        "www.kuaishou.com",
        [
            "kuaishou.com",
            "kuaishouapp.com",
            "chenzhongtech.com",
            "gifshow.com"
        ],
        ["kuaishou.com"]
    ),
    site!(
        "xiaohongshu",
        "www.xiaohongshu.com",
        [
            "xiaohongshu.com",
            "rednote.com",
            "xhslink.com",
            "xhslink.cn"
        ],
        ["xiaohongshu.com"]
    ),
    site!(
        "weixin",
        "yuanbao.tencent.com",
        ["weixin.qq.com", "yuanbao.tencent.com"],
        ["yuanbao.tencent.com"]
    ),
    site!(
        "bilibili",
        "www.bilibili.com",
        ["bilibili.com", "b23.tv", "bili2233.cn"],
        ["bilibili.com"]
    ),
    site!("pixiv", "www.pixiv.net", ["pixiv.net"], ["pixiv.net"]),
    site!(
        "tiktok",
        "www.tiktok.com",
        ["tiktok.com", "tiktokv.com"],
        ["tiktok.com"]
    ),
    site!(
        "twitter",
        "x.com",
        ["x.com", "twitter.com"],
        ["x.com", "twitter.com"]
    ),
    site!(
        "instagram",
        "www.instagram.com",
        ["instagram.com"],
        ["instagram.com"]
    ),
    site!(
        "weibo",
        "weibo.com",
        ["weibo.com", "weibo.cn"],
        ["weibo.com", "weibo.cn", "sina.com.cn"]
    ),
    site!(
        "youtube",
        "www.youtube.com",
        ["youtube.com", "youtu.be"],
        ["youtube.com"]
    ),
    site!("vimeo", "vimeo.com", ["vimeo.com"], ["vimeo.com"]),
    site!(
        "facebook",
        "www.facebook.com",
        ["facebook.com", "fb.watch"],
        ["facebook.com"]
    ),
    site!("twitch", "www.twitch.tv", ["twitch.tv"], ["twitch.tv"]),
    site!(
        "niconico",
        "www.nicovideo.jp",
        ["nicovideo.jp"],
        ["nicovideo.jp"]
    ),
    site!(
        "reddit",
        "www.reddit.com",
        ["reddit.com", "redd.it"],
        ["reddit.com"]
    ),
];

pub(crate) fn matches_domain(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

pub(crate) fn lookup(url: &Url) -> Option<&'static Site> {
    if url.port().is_some()
        || !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let host = url.host_str()?;
    SITES.iter().find(|site| {
        site.aliases
            .iter()
            .any(|domain| matches_domain(host, domain))
    })
}

impl Site {
    pub fn use_generic_without_session(&self) -> bool {
        matches!(
            self.name,
            "youtube" | "vimeo" | "facebook" | "twitch" | "niconico" | "reddit"
        )
    }

    fn accepts(&self, domain: &str) -> bool {
        let host = domain.trim_start_matches('.');
        self.cookies
            .iter()
            .any(|allowed| matches_domain(host, allowed))
            || (self.name == "weixin" && host == "tencent.com")
    }
}

pub(crate) struct AuthorPage {
    pub socket: String,
    close_url: String,
    client: reqwest::Client,
    _guard: tokio::sync::OwnedMutexGuard<()>,
}

impl Drop for AuthorPage {
    fn drop(&mut self) {
        let request = self.client.get(&self.close_url);
        tokio::spawn(async move {
            let _ = request.send().await;
        });
    }
}

impl Browser {
    pub(crate) async fn cookies(&self, site: &Site, interactive: bool) -> AppResult<Vec<Value>> {
        if !self.profile.is_dir() || super::chrome_executable().is_none() {
            return Ok(vec![]);
        }
        let _guard = self.operation.lock().await;
        let endpoint = self
            .ensure_started(Visibility::Background, interactive)
            .await?;
        let mut cdp = Cdp::connect(&endpoint.socket).await?;
        let mut response = cdp
            .call("Storage.getCookies", json!({}), Duration::from_secs(5))
            .await?;
        let mut cookies = response["cookies"]
            .as_array_mut()
            .map(std::mem::take)
            .ok_or_else(browser_error)?;
        cookies.retain(|cookie| cookie["domain"].as_str().is_some_and(|d| site.accepts(d)));
        Ok(cookies)
    }

    pub(crate) async fn author_page(&self) -> AppResult<AuthorPage> {
        let guard = self.operation.clone().lock_owned().await;
        let endpoint = self.ensure_started(Visibility::Background, true).await?;
        let target: Value = self
            .client
            .put(format!("{}/json/new?about:blank", endpoint.base))
            .send()
            .await
            .map_err(|_| browser_error())?
            .json()
            .await
            .map_err(|_| browser_error())?;
        let socket = target["webSocketDebuggerUrl"]
            .as_str()
            .ok_or_else(browser_error)?;
        verify_socket(socket, &endpoint.base)?;
        let id = target["id"]
            .as_str()
            .filter(|s| s.chars().all(|c| c.is_ascii_hexdigit()))
            .ok_or_else(browser_error)?;
        Ok(AuthorPage {
            socket: socket.into(),
            close_url: format!("{}/json/close/{id}", endpoint.base),
            client: self.client.clone(),
            _guard: guard,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolate_site_sessions_and_login_targets() {
        for site in SITES {
            assert_eq!(
                lookup(&Url::parse(site.home).unwrap()).unwrap().name,
                site.name
            );
            assert!(!site.accepts(".other.example"));
        }
        let site = lookup(&Url::parse("https://b23.tv/123").unwrap()).unwrap();
        assert!(site.accepts(".bilibili.com"));
        assert!(!site.accepts("evilbilibili.com"));
        for url in [
            "https://x.com.evil.test/",
            "https://notx.com/",
            "https://x.com:8000",
            "https://u@x.com",
        ] {
            assert!(lookup(&Url::parse(url).unwrap()).is_none());
        }
    }
}
