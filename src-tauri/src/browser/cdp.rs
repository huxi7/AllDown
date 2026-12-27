// [INPUT]: 依赖 tokio-tungstenite 的本机 WebSocket 与 serde_json。
// [OUTPUT]: 提供有超时的 CDP 调用和页面脚本求值。
// [POS]: 浏览器协议边界。只接收 browser 已核对的专属端点。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use crate::models::{AppError, AppResult};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::{connect_async, tungstenite::Message, MaybeTlsStream, WebSocketStream};

pub struct Cdp {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    next_id: u64,
}

impl Cdp {
    pub async fn connect(endpoint: &str) -> AppResult<Self> {
        let url = url::Url::parse(endpoint)
            .map_err(|_| AppError::new("BROWSER_CONNECTION", "Chrome 调试地址无效", true))?;
        if url.scheme() != "ws" || !matches!(url.host_str(), Some("127.0.0.1" | "localhost")) {
            return Err(AppError::new(
                "BROWSER_CONNECTION",
                "Chrome 调试地址必须位于本机",
                false,
            ));
        }
        let (socket, _) = tokio::time::timeout(Duration::from_secs(8), connect_async(endpoint))
            .await
            .map_err(|_| connection_error())?
            .map_err(|_| connection_error())?;
        Ok(Self { socket, next_id: 1 })
    }

    pub async fn call(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> AppResult<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.socket
            .send(Message::Text(
                json!({"id": id, "method": method, "params": params})
                    .to_string()
                    .into(),
            ))
            .await
            .map_err(|_| connection_error())?;
        tokio::time::timeout(timeout, async {
            while let Some(message) = self.socket.next().await {
                let message = message.map_err(|_| connection_error())?;
                if let Message::Text(text) = message {
                    let response: Value =
                        serde_json::from_str(&text).map_err(|_| connection_error())?;
                    if response["id"].as_u64() != Some(id) {
                        continue;
                    }
                    if response.get("error").is_some() {
                        return Err(AppError::new(
                            "BROWSER_PROTOCOL",
                            "Chrome 无法执行页面操作，请重新解析",
                            true,
                        ));
                    }
                    return Ok(response["result"].clone());
                }
            }
            Err(connection_error())
        })
        .await
        .map_err(|_| {
            AppError::new(
                "BROWSER_TIMEOUT",
                "页面响应超时，请确认页面已加载后重试",
                true,
            )
        })?
    }

    pub async fn evaluate(&mut self, expression: &str, timeout: Duration) -> AppResult<Value> {
        let response = self
            .call(
                "Runtime.evaluate",
                json!({
                    "expression": expression, "returnByValue": true,
                    "awaitPromise": true, "userGesture": true,
                }),
                timeout,
            )
            .await?;
        if response.get("exceptionDetails").is_some() {
            return Err(AppError::new(
                "PAGE_STRUCTURE",
                "页面脚本无法读取当前课程，请刷新课程页面后重试",
                false,
            ));
        }
        Ok(response["result"]["value"].clone())
    }
}

fn connection_error() -> AppError {
    AppError::new(
        "BROWSER_CONNECTION",
        "无法连接 AllDown 专用 Chrome，请重新打开登录窗口",
        true,
    )
}
