// [INPUT]: 读取稳定课程 JSON 与应用专属浏览器资料。
// [OUTPUT]: 连续运行三次正式媒体解析，输出脱敏时长与错误码。
// [POS]: 浏览器重解析验收入口，复用实际 Browser 与小鹅通适配器。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use alldown_lib::{browser::Browser, models::ResolvedItem, xiaoe};
use std::{path::PathBuf, time::Instant};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter("alldown_lib=debug")
        .with_target(false)
        .init();
    let item_path = std::env::args().nth(1).expect("browser_check ITEMS_JSON");
    let item: ResolvedItem = serde_json::from_slice(&std::fs::read(item_path).unwrap()).unwrap();
    let data_dir = PathBuf::from(std::env::var_os("HOME").unwrap())
        .join("Library/Application Support/local.alldown.app");
    let browser = Browser::new(data_dir);
    let mut failed = false;
    for attempt in 1..=3 {
        let start = Instant::now();
        match xiaoe::resolve_media(&browser, &item).await {
            Ok(media) => println!(
                "attempt={attempt} elapsed_ms={} media_present={} live={}",
                start.elapsed().as_millis(),
                !media.url.is_empty(),
                media.is_live
            ),
            Err(error) => {
                println!(
                    "attempt={attempt} elapsed_ms={} code={}",
                    start.elapsed().as_millis(),
                    error.code
                );
                failed = true;
            }
        }
    }
    if failed {
        std::process::exit(1);
    }
}
