// [INPUT]: 导入文案、队列来源页和 percent-encoding 的路径解码。
// [OUTPUT]: 提取有序去重链接，校验协议与类型，从图片路径提取标题。
// [POS]: 解析、登录与入队共用的链接边界。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
use crate::{browser::sites::matches_domain, models::*, resolver::validate_url};
use regex::Regex;
use std::{collections::HashSet, sync::LazyLock};
use url::Url;

const MAX_LINKS: usize = 32;
static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?-i:BV1[0-9A-Za-z]{9})|(?:https?://|\b(?:www\.)?(?:t\.me|telegram\.me|telegram\.dog)/)[^\s<>"“”‘’，。！？；、【】（）]+"#
    ).unwrap()
});

pub fn extract(raw: &str) -> AppResult<Vec<String>> {
    if raw.len() > 128 * 1024 {
        return Err(AppError::new(
            "input_limit",
            "分享内容过长，请分批导入。",
            false,
        ));
    }
    let mut seen = HashSet::new();
    let mut links = vec![];
    let normalized = raw
        .replace("](", "] (")
        .replace(",https://", " https://")
        .replace(",http://", " http://");
    for found in LINK.find_iter(&normalized) {
        let raw = found
            .as_str()
            .trim_end_matches(['.', ',', '!', ';', ':', '\'', ']', '}']);
        let raw = if raw.ends_with(')') && !raw.contains('(') {
            raw.trim_end_matches(')')
        } else {
            raw
        };
        let link = if raw.starts_with("BV1") {
            let adjacent = |ch: char| ch.is_ascii_alphanumeric();
            if normalized[..found.start()]
                .chars()
                .next_back()
                .is_some_and(adjacent)
                || normalized[found.end()..]
                    .chars()
                    .next()
                    .is_some_and(adjacent)
                || links.iter().any(|u: &String| u.contains(raw))
            {
                continue;
            }
            format!("https://www.bilibili.com/video/{raw}")
        } else if raw.contains("://") {
            raw.to_owned()
        } else {
            format!("https://{raw}")
        };
        if seen.insert(link.clone()) {
            if links.len() == MAX_LINKS {
                return Err(AppError::new(
                    "input_limit",
                    "一次最多解析 32 条链接，请分批导入。",
                    false,
                ));
            }
            links.push(link);
        }
    }
    if links.is_empty() {
        return Err(AppError::new(
            "invalid_url",
            "没有找到可解析的网页链接。",
            false,
        ));
    }
    Ok(links)
}

pub fn telegram(url: &Url) -> bool {
    matches!(url.scheme(), "https" | "http")
        && matches!(
            url.host_str()
                .unwrap_or_default()
                .trim_start_matches("www."),
            "t.me" | "telegram.me" | "telegram.dog"
        )
}

pub fn parse(raw: &str) -> AppResult<Url> {
    let url = validate_url(raw)?;
    let host = url.host_str().unwrap_or_default();
    if [
        "pan.baidu.com",
        "yun.baidu.com",
        "pan.quark.cn",
        "pan.xunlei.com",
        "drive.uc.cn",
        "123pan.com",
        "123684.com",
        "123865.com",
        "123912.com",
        "123592.com",
        "123pan.cn",
        "115.com",
        "mypikpak.com",
        "mega.nz",
        "mega.co.nz",
        "drive.google.com",
        "aliyundrive.com",
        "alipan.com",
        "onedrive.live.com",
        "1drv.ms",
        "dropbox.com",
    ]
    .iter()
    .any(|d| matches_domain(host, d))
        || url.path().to_ascii_lowercase().ends_with(".torrent")
    {
        return Err(AppError::new(
            "unsupported_link",
            "暂不支持网盘和种子链接。",
            false,
        ));
    }
    Ok(url)
}

pub fn validate_item_url(item: &ResolvedItem) -> AppResult<Url> {
    let url = parse(&item.source_url)?;
    if item.platform == "telegram"
        && item.available
        && !(item.resource_id.starts_with("web-")
            && matches!(item.kind.as_str(), "image" | "video"))
    {
        return Err(AppError::new(
            "unsupported_link",
            "仅支持 Telegram 网页公开预览。",
            false,
        ));
    }
    if telegram(&url) != (item.platform == "telegram") {
        return Err(AppError::new(
            "invalid_url",
            "来源页面与平台不一致。",
            false,
        ));
    }
    Ok(url)
}

fn image_format(s: &str) -> bool {
    matches!(
        s.to_ascii_lowercase().as_str(),
        "jpg" | "jpeg" | "png" | "webp" | "avif" | "gif" | "bmp" | "heif" | "heic" | "tiff" | "tif"
    )
}

pub fn image(url: &Url) -> bool {
    url.path()
        .rsplit_once('.')
        .is_some_and(|(_, ext)| image_format(ext))
        || (url.host_str() == Some("pbs.twimg.com")
            && url
                .query_pairs()
                .any(|(k, v)| k == "format" && image_format(&v)))
}

// 仅解码末段标题。下载和去重沿用完整 URL，最终扩展名取决于真实文件格式。
pub fn image_title(url: &Url) -> String {
    let segment = url
        .path_segments()
        .and_then(|mut parts| parts.next_back())
        .unwrap_or_default();
    let decoded = percent_encoding::percent_decode_str(segment).decode_utf8_lossy();
    let title = decoded
        .rsplit_once('.')
        .filter(|(_, ext)| image_format(ext))
        .map_or(decoded.as_ref(), |(stem, _)| stem)
        .trim();
    if title.is_empty() {
        "图片".into()
    } else {
        title.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_image_title_decodes_only_the_leaf_and_strips_one_image_suffix() {
        let url = parse("https://example.com/dir/%E6%B5%B7%E8%BE%B9+5.final.PNG?x=1").unwrap();
        assert_eq!(image_title(&url), "海边+5.final");
        let query = parse("https://pbs.twimg.com/media/clip.v2?format=jpg").unwrap();
        assert!(image(&query));
        assert_eq!(image_title(&query), "clip.v2");
        assert_eq!(
            image_title(&parse("https://example.com/.png").unwrap()),
            "图片"
        );
    }

    #[test]
    fn share_text_and_limits() {
        assert_eq!(
            extract("看这个BV1xx411c7mD [https://x.com/a](https://x.com/a)").unwrap(),
            [
                "https://www.bilibili.com/video/BV1xx411c7mD",
                "https://x.com/a"
            ]
        );
        assert!(extract("abcBV1xx411c7mD1").is_err());
        assert_eq!(
            extract(
                "复制【https://v.douyin.com/abc/】 t.me/channel/2。\nhttps://v.douyin.com/abc/"
            )
            .unwrap(),
            ["https://v.douyin.com/abc/", "https://t.me/channel/2"]
        );
        assert!(extract("magnet:?xt=urn:btih:a").is_err());
        assert!(extract(
            &(0..33)
                .map(|n| format!("https://example.com/{n} "))
                .collect::<String>()
        )
        .is_err());
        assert!(extract("tg://saved").is_err());
        assert!(telegram(&parse("https://t.me/telegram/457").unwrap()));
        assert!(!telegram(&parse("https://t.me.example.com/").unwrap()));
        for url in [
            "tg://login?secret=x",
            "file:///tmp/a",
            "https://pan.baidu.com/s/xx",
            "https://test.com/a.TORRENT?t=1",
        ] {
            assert!(parse(url).is_err());
        }
    }
}
