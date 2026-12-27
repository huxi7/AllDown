// [INPUT]: 依赖 url 的标准 URL 解析。
// [OUTPUT]: 提供专用课程浏览器的店铺域名与导航校验。
// [POS]: 浏览器会话权限边界，小鹅通适配器复用同一校验。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use crate::models::{AppError, AppResult};
use url::Url;

const SHOP_DOMAINS: &[&str] = &["h5.xet.citv.cn", "h5.xet.pomoho.com", "h5.xiaoeknow.com"];

fn allowed_host(host: &str) -> bool {
    SHOP_DOMAINS
        .iter()
        .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
}

pub fn is_xiaoe_url(raw: &str) -> bool {
    Url::parse(raw)
        .ok()
        .and_then(|url| url.host_str().map(allowed_host))
        .unwrap_or(false)
}

pub fn validate_url(raw: &str) -> AppResult<Url> {
    let url = Url::parse(raw)
        .map_err(|_| AppError::new("INVALID_URL", "请输入完整的小鹅通课程链接", false))?;
    if url.scheme() != "https"
        || !url.host_str().map(allowed_host).unwrap_or(false)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return Err(AppError::new(
            "UNSUPPORTED_SHOP",
            "该地址不在已支持的小鹅通 HTTPS 店铺域名中",
            false,
        ));
    }
    Ok(url)
}

pub(crate) fn matches_destination(raw: &str, destination: &Url) -> bool {
    let Ok(current) = validate_url(raw) else {
        return false;
    };
    let same_shop = current.host_str().and_then(|host| host.split('.').next())
        == destination
            .host_str()
            .and_then(|host| host.split('.').next());
    if !same_shop {
        return false;
    }
    if current.path().split('/').any(|part| part == "login") {
        return true;
    }
    current.path().trim_end_matches('/').rsplit('/').next()
        == destination.path().trim_end_matches('/').rsplit('/').next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirects_preserve_shop_and_resource_identity() {
        let destination =
            validate_url("https://app1.h5.xet.pomoho.com/v1/course/video/v_abc").unwrap();
        assert!(matches_destination(
            "https://app1.h5.xiaoeknow.com/p/course/video/v_abc",
            &destination
        ));
        assert!(matches_destination(
            "https://app1.h5.xet.pomoho.com/p/login/auth",
            &destination
        ));
        assert!(!matches_destination(
            "https://app1.h5.xet.pomoho.com/v1/course/video/v_other",
            &destination
        ));
        assert!(!matches_destination(
            "https://app2.h5.xet.pomoho.com/p/login/auth",
            &destination
        ));
    }
}
