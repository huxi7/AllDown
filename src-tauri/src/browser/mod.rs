// [INPUT]: 依赖专属资料目录、Chrome 可执行文件和 CDP。
// [OUTPUT]: 提供后台页面租用、分站点登录窗口与会话状态。
// [POS]: 专属会话所有者。自动操作无窗口；登录与后台共用本机资料。
//        重启后按无头标记接管遗留会话，不误关用户的登录窗口。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

pub mod cdp;
pub mod policy;
pub(crate) mod sites;

use crate::models::{AppError, AppResult, BrowserStatus};
use cdp::Cdp;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, OwnedMutexGuard};

pub struct Browser {
    profile: PathBuf,
    operation: Arc<Mutex<()>>,
    client: reqwest::Client,
    visibility: Mutex<Option<Visibility>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Visibility {
    Background,
    Login,
}

pub struct BrowserPage {
    pub cdp: Cdp,
    _guard: OwnedMutexGuard<()>,
}

struct Endpoint {
    base: String,
    socket: String,
    headless: bool,
}

// 启动轮询间隔。Chrome 冷启动实测约 350 毫秒。
const START_POLL: Duration = Duration::from_millis(50);
const START_TIMEOUT: Duration = Duration::from_secs(10);
const READY_POLL: Duration = Duration::from_millis(100);

impl Browser {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            profile: data_dir.join("chrome-profile"),
            operation: Arc::new(Mutex::new(())),
            visibility: Mutex::new(None),
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(3))
                .no_proxy()
                .build()
                .expect("本机 HTTP 客户端配置有效"),
        }
    }

    pub async fn status(&self) -> BrowserStatus {
        let installed = chrome_executable().is_some();
        let running = self.endpoint().await.is_ok();
        BrowserStatus {
            installed,
            running,
            message: if running {
                "专用浏览器会话已连接"
            } else if installed {
                "登录保存在 AllDown 专用 Chrome 资料中"
            } else {
                "请先安装 Google Chrome，再打开网站登录"
            }
            .into(),
        }
    }

    pub async fn open_login(&self, url: &str) -> AppResult<BrowserStatus> {
        let mut page = self
            .visit_with_visibility(url, Visibility::Login, true)
            .await?;
        page.cdp
            .call("Page.bringToFront", json!({}), Duration::from_secs(5))
            .await?;
        Ok(BrowserStatus {
            installed: true,
            running: true,
            message: "请在专用 Chrome 登录，完成后返回 AllDown 重新解析".into(),
        })
    }

    pub async fn visit(&self, url: &str) -> AppResult<BrowserPage> {
        self.visit_with_visibility(url, Visibility::Background, false)
            .await
    }

    pub async fn visit_catalog(&self, url: &str) -> AppResult<BrowserPage> {
        // 用户重新解析目录即结束登录。队列自动刷新不使用此入口。
        self.visit_with_visibility(url, Visibility::Background, true)
            .await
    }

    pub async fn finish_login(&self) -> AppResult<()> {
        self.close_visibility(Visibility::Login).await
    }

    pub async fn shutdown_background(&self) -> AppResult<()> {
        self.close_visibility(Visibility::Background).await
    }

    async fn close_visibility(&self, requested: Visibility) -> AppResult<()> {
        let _guard = self.operation.lock().await;
        let mut visibility = self.visibility.lock().await;
        let endpoint = self.endpoint().await.ok();
        if let Some(endpoint) = &endpoint {
            adopt(&mut visibility, endpoint);
        }
        if *visibility == Some(requested) {
            if let Some(endpoint) = &endpoint {
                self.close_session(endpoint).await?;
            }
            *visibility = None;
        }
        Ok(())
    }

    async fn visit_with_visibility(
        &self,
        url: &str,
        visibility: Visibility,
        finish_login: bool,
    ) -> AppResult<BrowserPage> {
        let destination = if visibility == Visibility::Login {
            match url::Url::parse(url).ok().as_ref().and_then(sites::lookup) {
                Some(site) => url::Url::parse(site.home).expect("固定的站点首页"),
                None => policy::validate_url(url)?,
            }
        } else {
            policy::validate_url(url)?
        };
        let guard = self.operation.clone().lock_owned().await;
        let endpoint = self.ensure_started(visibility, finish_login).await?;
        let pages: Vec<Value> = self
            .client
            .get(format!("{}/json/list", endpoint.base))
            .send()
            .await
            .map_err(|_| browser_error())?
            .json()
            .await
            .map_err(|_| browser_error())?;
        let target = if let Some(page) = pages.iter().find(|page| page["type"] == "page") {
            page.clone()
        } else {
            self.client
                .put(format!("{}/json/new?about:blank", endpoint.base))
                .send()
                .await
                .map_err(|_| browser_error())?
                .json()
                .await
                .map_err(|_| browser_error())?
        };
        let socket = target["webSocketDebuggerUrl"]
            .as_str()
            .ok_or_else(browser_error)?;
        verify_socket(socket, &endpoint.base)?;
        let mut cdp = Cdp::connect(socket).await?;
        cdp.call("Page.enable", json!({}), Duration::from_secs(5))
            .await?;
        let previous_frame = cdp
            .call("Page.getFrameTree", json!({}), Duration::from_secs(5))
            .await?;
        let previous_loader = previous_frame["frameTree"]["frame"]["loaderId"].clone();
        let navigation = cdp
            .call(
                "Page.navigate",
                json!({"url": destination.as_str()}),
                Duration::from_secs(15),
            )
            .await?;
        if navigation.get("errorText").is_some() {
            return Err(AppError::new(
                "NAVIGATION_FAILED",
                "网页加载失败，请检查网络连接",
                true,
            ));
        }
        // 登录窗口交给用户操作。不等待页面就绪，也不在其中执行脚本。
        if visibility == Visibility::Background {
            wait_until_ready(&mut cdp, &navigation, &previous_loader, &destination).await?;
        }
        Ok(BrowserPage { cdp, _guard: guard })
    }

    async fn ensure_started(
        &self,
        requested: Visibility,
        finish_login: bool,
    ) -> AppResult<Endpoint> {
        // 同一资料只能有一个 Chrome 进程。模式切换先正常退出，保留登录。
        let mut visibility = self.visibility.lock().await;
        if let Ok(endpoint) = self.endpoint().await {
            adopt(&mut visibility, &endpoint);
            if *visibility == Some(requested) {
                return Ok(endpoint);
            }
            if *visibility == Some(Visibility::Login) && !finish_login {
                return Err(AppError::new(
                    "LOGIN_REQUIRED",
                    "请完成登录，再返回 AllDown 继续任务",
                    false,
                ));
            }
            self.close_session(&endpoint).await?;
        }
        *visibility = None;
        let executable = chrome_executable().ok_or_else(|| {
            AppError::new(
                "CHROME_MISSING",
                "未找到 Google Chrome，请先安装 Chrome",
                false,
            )
        })?;
        std::fs::create_dir_all(&self.profile)
            .map_err(|_| AppError::new("BROWSER_PROFILE", "无法创建专用 Chrome 资料目录", false))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.profile, std::fs::Permissions::from_mode(0o700))
                .map_err(|_| {
                    AppError::new("BROWSER_PROFILE", "无法设置专用 Chrome 资料权限", false)
                })?;
        }
        if profile_released(&self.profile) {
            // 无进程持有资料时，旧端口文件只会让启动轮询连向失效端口。
            let _ = std::fs::remove_file(self.profile.join("DevToolsActivePort"));
        }
        let mut command = tokio::process::Command::new(executable);
        command
            .arg(format!(
                "--user-data-dir={}",
                self.profile.to_string_lossy()
            ))
            .args([
                "--remote-debugging-address=127.0.0.1",
                "--remote-debugging-port=0",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-timer-throttling",
                "--disable-renderer-backgrounding",
            ])
            .args(launch_arguments(requested));
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| AppError::new("CHROME_START", "无法启动专用浏览器会话", true))?;
        let deadline = Instant::now() + START_TIMEOUT;
        while Instant::now() < deadline {
            tokio::time::sleep(START_POLL).await;
            if let Ok(endpoint) = self.endpoint().await {
                *visibility = Some(requested);
                // 就绪会话独立保存资料；回收退出状态，避免僵尸进程。
                tokio::spawn(async move {
                    let _ = child.wait().await;
                });
                return Ok(endpoint);
            }
            if child.try_wait().map_err(|_| browser_error())?.is_some() {
                return Err(AppError::new(
                    "CHROME_START",
                    "专用浏览器会话未能启动，请关闭专用 Chrome 后重试",
                    true,
                ));
            }
        }
        // 启动失败不遗留不可见 Chrome。已登录资料不受影响。
        let _ = child.kill().await;
        let _ = child.wait().await;
        Err(AppError::new(
            "CHROME_START",
            "Chrome 调试连接未就绪，请关闭 AllDown 专用窗口后重试",
            true,
        ))
    }

    async fn close_session(&self, endpoint: &Endpoint) -> AppResult<()> {
        let mut cdp = Cdp::connect(&endpoint.socket).await?;
        // Browser.close 可以先断开 WebSocket。以端点退出作为完成依据。
        let _ = cdp
            .call("Browser.close", json!({}), Duration::from_secs(5))
            .await;
        for _ in 0..80 {
            if self.endpoint().await.is_err() && profile_released(&self.profile) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(AppError::new(
            "BROWSER_BUSY",
            "专用浏览器仍在退出，请稍后重试",
            true,
        ))
    }

    async fn endpoint(&self) -> AppResult<Endpoint> {
        let content = tokio::fs::read_to_string(self.profile.join("DevToolsActivePort"))
            .await
            .map_err(|_| browser_error())?;
        let mut lines = content.lines();
        let port: u16 = lines
            .next()
            .unwrap_or("")
            .parse()
            .map_err(|_| browser_error())?;
        let expected_path = lines.next().ok_or_else(browser_error)?;
        let base = format!("http://127.0.0.1:{port}");
        let version: Value = self
            .client
            .get(format!("{base}/json/version"))
            .send()
            .await
            .map_err(|_| browser_error())?
            .json()
            .await
            .map_err(|_| browser_error())?;
        let socket = version["webSocketDebuggerUrl"]
            .as_str()
            .ok_or_else(browser_error)?;
        verify_socket(socket, &base)?;
        let parsed = url::Url::parse(socket).map_err(|_| browser_error())?;
        if parsed.path() != expected_path {
            return Err(browser_error());
        }
        Ok(Endpoint {
            base,
            socket: socket.to_owned(),
            headless: version["User-Agent"]
                .as_str()
                .is_some_and(|agent| agent.contains("HeadlessChrome")),
        })
    }
}

fn adopt(visibility: &mut Option<Visibility>, endpoint: &Endpoint) {
    // 应用重启或启动被取消后，内存模式为空。无头会话可复用，可见窗口按登录处理。
    if visibility.is_none() {
        *visibility = Some(if endpoint.headless {
            Visibility::Background
        } else {
            Visibility::Login
        });
    }
}

async fn wait_until_ready(
    cdp: &mut Cdp,
    navigation: &Value,
    previous_loader: &Value,
    destination: &url::Url,
) -> AppResult<()> {
    let deadline = Instant::now() + Duration::from_secs(35);
    while Instant::now() < deadline {
        let frame = cdp
            .call("Page.getFrameTree", json!({}), Duration::from_secs(5))
            .await?;
        // SPA 重定向会再换 loader，只需确认旧文档已经离开。
        if navigation["loaderId"].is_string()
            && previous_loader.is_string()
            && frame["frameTree"]["frame"]["loaderId"] == *previous_loader
        {
            tokio::time::sleep(READY_POLL).await;
            continue;
        }
        let state = cdp.evaluate("({url:location.href,ready:document.readyState,text:document.body?.innerText?.length||0,media:!!document.querySelector('video,audio')})", Duration::from_secs(5)).await;
        if let Ok(state) = state {
            let page_url = state["url"].as_str().unwrap_or("");
            tracing::debug!(
                ready = state["ready"].as_str().unwrap_or(""),
                text_length = state["text"].as_u64().unwrap_or(0),
                media = state["media"] == true,
                destination_matches = policy::matches_destination(page_url, destination),
                "Chrome page readiness"
            );
            if matches!(state["ready"].as_str(), Some("interactive" | "complete"))
                && state["text"].as_u64().unwrap_or(0) > 15
                && policy::matches_destination(page_url, destination)
            {
                // 页面重定向后，脚本只能在允许的店铺域名执行。
                policy::validate_url(page_url)?;
                return Ok(());
            }
        }
        tokio::time::sleep(READY_POLL).await;
    }
    Err(AppError::new(
        "PAGE_NOT_READY",
        "课程页面加载超时，请检查网络或重新登录",
        true,
    ))
}

fn launch_arguments(visibility: Visibility) -> &'static [&'static str] {
    match visibility {
        Visibility::Background => &["--headless=new", "--window-size=1280,900", "about:blank"],
        Visibility::Login => &["--new-window", "about:blank"],
    }
}

fn profile_released(profile: &std::path::Path) -> bool {
    // Chromium 的单实例锁在退出时删除。symlink_metadata 也识别悬空锁链接。
    std::fs::symlink_metadata(profile.join("SingletonLock")).is_err()
}

fn verify_socket(socket: &str, base: &str) -> AppResult<()> {
    let socket = url::Url::parse(socket).map_err(|_| browser_error())?;
    let base = url::Url::parse(base).map_err(|_| browser_error())?;
    if socket.scheme() != "ws"
        || socket.host_str() != Some("127.0.0.1")
        || socket.port() != base.port()
    {
        return Err(browser_error());
    }
    Ok(())
}

fn chrome_executable() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    let candidates = vec![PathBuf::from(
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    )];
    #[cfg(target_os = "windows")]
    let candidates: Vec<PathBuf> = ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|base| PathBuf::from(base).join("Google/Chrome/Application/chrome.exe"))
        .collect();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let candidates = vec![
        PathBuf::from("/usr/bin/google-chrome"),
        PathBuf::from("/usr/bin/chromium"),
    ];
    candidates.into_iter().find(|path| path.is_file())
}

fn browser_error() -> AppError {
    AppError::new("BROWSER_CONNECTION", "AllDown 专用 Chrome 尚未连接", true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const HEADLESS_AGENT: &str = "Mozilla/5.0 (Macintosh) HeadlessChrome/157.0.0.0 Safari/537.36";
    const VISIBLE_AGENT: &str = "Mozilla/5.0 (Macintosh) Chrome/157.0.0.0 Safari/537.36";

    async fn connected_browser(
        visibility: Option<Visibility>,
        user_agent: &'static str,
    ) -> (Browser, tempfile::TempDir, tokio::task::JoinHandle<()>) {
        let directory = tempfile::tempdir().unwrap();
        let browser = Browser::new(directory.path().to_owned());
        std::fs::create_dir_all(&browser.profile).unwrap();
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        std::fs::write(
            browser.profile.join("DevToolsActivePort"),
            format!("{port}\n/devtools/browser/session\n"),
        )
        .unwrap();
        *browser.visibility.lock().await = visibility;
        let task = tokio::spawn(async move {
            let (mut stream, _) = server.accept().await.unwrap();
            let mut request = [0; 2048];
            assert!(stream.read(&mut request).await.unwrap() > 0);
            let body = json!({
                "User-Agent": user_agent,
                "webSocketDebuggerUrl": format!("ws://127.0.0.1:{port}/devtools/browser/session"),
            })
            .to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len(),
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        (browser, directory, task)
    }

    #[tokio::test]
    async fn background_refresh_does_not_close_an_active_login() {
        let (browser, _directory, server) =
            connected_browser(Some(Visibility::Login), VISIBLE_AGENT).await;
        let result = browser.ensure_started(Visibility::Background, false).await;
        assert!(matches!(result, Err(error) if error.code == "login_required"));
        assert_eq!(*browser.visibility.lock().await, Some(Visibility::Login));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn restarted_app_keeps_a_leftover_login_window() {
        // 重启后内存模式为空。可见窗口按登录处理，后台刷新不得关闭它。
        let (browser, _directory, server) = connected_browser(None, VISIBLE_AGENT).await;
        let result = browser.ensure_started(Visibility::Background, false).await;
        assert!(matches!(result, Err(error) if error.code == "login_required"));
        assert_eq!(*browser.visibility.lock().await, Some(Visibility::Login));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn restarted_app_reuses_a_leftover_headless_session() {
        let (browser, _directory, server) = connected_browser(None, HEADLESS_AGENT).await;
        assert!(browser
            .ensure_started(Visibility::Background, false)
            .await
            .is_ok());
        assert_eq!(
            *browser.visibility.lock().await,
            Some(Visibility::Background)
        );
        server.await.unwrap();
    }

    #[tokio::test]
    async fn background_refresh_reuses_the_connected_session() {
        let (browser, _directory, server) =
            connected_browser(Some(Visibility::Background), HEADLESS_AGENT).await;
        assert!(browser
            .ensure_started(Visibility::Background, false)
            .await
            .is_ok());
        server.await.unwrap();
    }

    #[test]
    fn automatic_visits_never_request_a_window() {
        let background = launch_arguments(Visibility::Background);
        assert!(background.contains(&"--headless=new"));
        assert!(!background.contains(&"--new-window"));
        let login = launch_arguments(Visibility::Login);
        assert!(login.contains(&"--new-window"));
        assert!(!login
            .iter()
            .any(|argument| argument.starts_with("--headless")));
    }

    #[test]
    fn endpoint_cannot_connect_to_another_debugging_port() {
        assert!(verify_socket(
            "ws://127.0.0.1:9222/devtools/browser/a",
            "http://127.0.0.1:9222"
        )
        .is_ok());
        assert!(verify_socket(
            "ws://127.0.0.1:9223/devtools/browser/a",
            "http://127.0.0.1:9222"
        )
        .is_err());
        assert!(verify_socket(
            "ws://evil.test:9222/devtools/browser/a",
            "http://127.0.0.1:9222"
        )
        .is_err());
    }

    #[test]
    fn profile_lock_must_be_released_before_restarting() {
        let directory = tempfile::tempdir().unwrap();
        assert!(profile_released(directory.path()));
        std::fs::write(directory.path().join("SingletonLock"), "active").unwrap();
        assert!(!profile_released(directory.path()));
    }
}
