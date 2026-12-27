// [INPUT]: 读取稳定课程 JSON，使用正式浏览器解析与内嵌媒体工具。
// [OUTPUT]: 写入脱敏格式元数据，区分来源声明与媒体元数据时长。
// [POS]: 媒体查询验收入口，只运行元数据查询，不生成媒体成品。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use alldown_lib::{
    browser::Browser,
    engine::{process, supervise},
    models::{AppError, AppResult, ResolvedItem},
    tools::Tools,
    xiaoe,
};
use serde_json::{json, Value};
use std::{path::PathBuf, time::Duration};
use tokio_util::sync::CancellationToken;

fn main() {
    supervise::maybe_run();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    if let Err(error) = runtime.block_on(run()) {
        eprintln!("{} {}", error.code, error.message);
        std::process::exit(1);
    }
}

async fn run() -> AppResult<()> {
    let args: Vec<String> = std::env::args().collect();
    let item_path = PathBuf::from(args.get(1).expect("media_check ITEM_JSON METADATA_JSON"));
    let report_path = PathBuf::from(args.get(2).expect("metadata output"));
    let mut item: ResolvedItem =
        serde_json::from_slice(&std::fs::read(&item_path).unwrap()).unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf();
    let tools = Tools::from_directory(root.join("src-tauri/resources/tools"));
    tools.validate()?;
    let data = PathBuf::from(std::env::var_os("HOME").unwrap())
        .join("Library/Application Support/local.alldown.app");
    let browser = Browser::new(data);
    if args.get(3).map(String::as_str) == Some("inspect") {
        let mut page = browser.visit(&item.source_url).await?;
        let result = page
            .cdp
            .evaluate(
                include_str!("../src/xiaoe/media.js"),
                Duration::from_secs(60),
            )
            .await?;
        let facts = page.cdp.evaluate(r#"(() => {
          const root = document.querySelector('#app')?.__vue__ || document.querySelector('#root')?.__vue__;
          const state = root?.$store?.state || {};
          const components = [], seen = new Set();
          function walk(vm, depth) {
            if (!vm || seen.has(vm) || depth > 9 || seen.size > 600) return;
            seen.add(vm);
            const data = vm.$data || {};
            const keys = Object.keys(data).filter(key => /audio|play|video|permission|trial|try/i.test(key));
            if (keys.length) components.push({ name: vm.$options?.name, keys,
              current: Object.fromEntries(['audioDuration','isShowPartTryTips','audioLoaded','audioInstanceLoaded','playIndex','tryStatus','isTryResource'].filter(key=>['number','boolean'].includes(typeof data[key])).map(key=>[key,data[key]])),
              audioSrcPresent: typeof data.audioSrc === 'string' && data.audioSrc.length > 0,
              audioBaseInfoKeys: Object.keys(data.audioBaseInfo || {}), productTryInfoKeys: Object.keys(data.productTryInfo || {}) });
            for (const child of vm.$children || []) walk(child, depth + 1);
          }
          walk(root, 0);
          return { title: document.title, storeKeys: Object.keys(state), permission: Object.fromEntries(Object.entries(state.permission || {}).filter(([,value])=>['number','boolean'].includes(typeof value))), videoIsTry: state.videoIsTry === true, components,
            storeObjects: Object.fromEntries(Object.entries(state).filter(([key, value]) => value && typeof value === 'object' && /course|audio|permission|detail/i.test(key)).map(([key, value]) => [key, Object.keys(value)])),
            players: [...document.querySelectorAll('audio,video')].map(media => ({tag:media.tagName, hasSource:!!media.currentSrc, duration:Number.isFinite(media.duration)?media.duration:null})),
            controls: [...document.querySelectorAll('button,[role=button],[class*=play],[class*=audio]')].filter(element=>element.getClientRects().length).slice(0,35).map(element=>({tag:element.tagName,classes:element.className,text:element.children.length?null:element.textContent?.trim().slice(0,60)})),
            mediaRequests: performance.getEntriesByType('resource').filter(entry=>/\.(m3u8|mp3|m4a|aac|mp4)(?:[?#]|$)/i.test(entry.name)).map(entry=>{const parsed=new URL(entry.name);return {host:parsed.hostname,extension:parsed.pathname.split('.').pop()}})
          };
        })()"#, Duration::from_secs(10)).await?;
        let report = json!({"parser_error": result["error"], "media_present": result["url"].is_string(), "facts": facts});
        std::fs::write(&report_path, serde_json::to_vec_pretty(&report).unwrap())
            .map_err(process::io_error)?;
        println!(
            "parser_error={} media_present={}",
            result["error"],
            result["url"].is_string()
        );
        return Ok(());
    }
    let source = xiaoe::resolve_media(&browser, &item).await?;
    let cancel = CancellationToken::new();
    let mut metadata_args = tools.ytdlp_args();
    for (key, value) in &source.headers {
        metadata_args.extend(["--add-header".into(), format!("{key}:{value}")]);
    }
    metadata_args.extend([
        "--skip-download".into(),
        "--dump-single-json".into(),
        "--no-playlist".into(),
        "--format".into(),
        "best".into(),
        "--".into(),
        source.url.clone(),
    ]);
    let metadata_output = process::run(&tools.yt_dlp, &metadata_args, &cancel, None).await?;
    if metadata_output.code != 0 {
        return Err(process::classify(
            &metadata_output.stderr,
            metadata_output.code,
        ));
    }
    let metadata: Value = serde_json::from_str(&metadata_output.stdout)
        .map_err(|_| AppError::new("metadata_invalid", "元数据无法读取", false))?;
    if metadata["is_live"] == true || source.is_live {
        return Err(AppError::new("live_not_supported", "当前资源为直播", false));
    }

    let catalog_duration = item.duration_seconds;
    let metadata_duration = metadata["duration"]
        .as_f64()
        .filter(|value| value.is_finite() && *value > 0.0);
    if metadata_duration.is_some() {
        item.duration_seconds = metadata_duration;
    }
    let report = json!({"item": item, "catalog_duration": catalog_duration, "duration_seconds": item.duration_seconds,
        "duration_source": if metadata_duration.is_some() { "media_metadata" } else { "catalog" },
        "metadata_query_passed": true, "format_id": metadata["format_id"], "protocol": metadata["protocol"],
        "ext": metadata["ext"], "vcodec": metadata["vcodec"], "acodec": metadata["acodec"],
        "filesize": metadata["filesize"], "filesize_approx": metadata["filesize_approx"]});
    std::fs::write(&report_path, serde_json::to_vec_pretty(&report).unwrap())
        .map_err(process::io_error)?;
    std::fs::write(&item_path, serde_json::to_vec_pretty(&item).unwrap())
        .map_err(process::io_error)?;
    println!(
        "kind={} metadata_query_passed=true ext={} duration={:?}",
        item.kind, metadata["ext"], item.duration_seconds
    );
    Ok(())
}
