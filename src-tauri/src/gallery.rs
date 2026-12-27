// [INPUT]: 站点进程的图集临时地址、正文与缩略图请求头。
// [OUTPUT]: 按作品或公开消息身份取走一次原件，按需读取受限缩略图。
// [POS]: Resolver 私有内存。目录和队列只接收稳定来源。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
use crate::{engine::original, models::ResolvedItem};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Mutex as AsyncMutex, Semaphore};

const TTL: Duration = Duration::from_secs(120);
const MAX_ENTRIES: usize = 1000;
const MAX_PREVIEW: usize = 1024 * 1024;
type Assets = HashMap<(String, String), (Instant, Value)>;

#[derive(Default)]
pub(crate) struct Gallery {
    assets: Arc<Mutex<Assets>>,
    refreshes: [AsyncMutex<()>; 16],
}
static PREVIEWS: Semaphore = Semaphore::const_new(4);

impl Gallery {
    pub fn clear(&self) {
        self.assets.lock().unwrap().clear();
    }
    pub async fn refresh(&self, url: &str) -> tokio::sync::MutexGuard<'_, ()> {
        let mut hash = DefaultHasher::new();
        url.hash(&mut hash);
        self.refreshes[hash.finish() as usize % self.refreshes.len()]
            .lock()
            .await
    }

    pub fn store(&self, url: &str, originals: Value) {
        if let Value::Object(entries) = originals {
            self.insert(
                entries
                    .into_iter()
                    .map(|(id, asset)| ((url.into(), id), asset)),
            );
        }
    }

    // 频道页由多条消息组成，任务恢复时仅重新解析所选消息。
    pub fn store_messages(&self, items: &[ResolvedItem], mut originals: Value) {
        if let Some(entries) = originals.as_object_mut() {
            self.insert(items.iter().filter_map(|item| {
                let mut asset = entries.remove(&item.resource_id)?;
                if item.kind == "image" {
                    asset["thumb"] = asset["urls"][0].clone();
                }
                Some(((item.source_url.clone(), item.resource_id.clone()), asset))
            }));
        }
    }

    fn insert(&self, entries: impl Iterator<Item = ((String, String), Value)>) {
        let entries: Vec<_> = entries.take(MAX_ENTRIES).collect();
        if entries.is_empty() {
            return;
        }
        let mut assets = self.assets.lock().unwrap();
        let sources: HashSet<_> = entries.iter().map(|((url, _), _)| url).collect();
        assets.retain(|(source, _), _| !sources.contains(source));
        if assets.len() + entries.len() > MAX_ENTRIES {
            assets.clear();
        }
        let now = Instant::now();
        assets.extend(entries.into_iter().map(|(key, asset)| (key, (now, asset))));
        let weak = Arc::downgrade(&self.assets);
        tokio::spawn(async move {
            tokio::time::sleep(TTL).await;
            if let Some(map) = weak.upgrade() {
                map.lock()
                    .unwrap()
                    .retain(|_, (issued, _)| issued.elapsed() < TTL);
            }
        });
    }

    pub fn take(&self, item: &ResolvedItem) -> Option<Value> {
        let (issued, asset) = self
            .assets
            .lock()
            .unwrap()
            .remove(&(item.source_url.clone(), item.resource_id.clone()))?;
        (issued.elapsed() < TTL).then_some(asset)
    }

    pub async fn preview(&self, url: String, id: String) -> Option<String> {
        let _permit = PREVIEWS.acquire().await.ok()?;
        let (issued, asset) = self.assets.lock().unwrap().get(&(url, id))?.clone();
        if issued.elapsed() >= TTL {
            return None;
        }
        let thumb = asset["thumb"].as_str()?;
        let headers = serde_json::from_value(asset["headers"].clone()).ok()?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .build()
            .ok()?;
        let mut response = original::web_request(&client, thumb, &headers)
            .ok()?
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?;
        if response
            .content_length()
            .is_some_and(|size| size > MAX_PREVIEW as u64)
        {
            return None;
        }
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if data.len() + chunk.len() > MAX_PREVIEW {
                return None;
            }
            data.extend_from_slice(&chunk);
        }
        let mime = match original::identify(&data)? {
            "jpg" => "jpeg",
            kind @ ("png" | "webp" | "gif" | "avif") => kind,
            _ => return None,
        };
        Some(format!(
            "data:image/{mime};base64,{}",
            STANDARD.encode(data)
        ))
    }
}
