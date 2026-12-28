# scripts/media/
> L2 | 父级 ../CLAUDE.md

成员清单
- entry.py — 内嵌工具入口，分派站点请求和 yt-dlp 命令。
- sites.py — 注册提取器，识别 B 站受限画质，隔离微博失效附件，按媒体身份刷新轨道。
- sites_collections.py — 拆分 B 站、Pixiv 和抖音的作品与翻页入口。
- telegram_media.py — 解析公开频道和消息，按消息归集预览地址。
- test_sites.py — 受控响应验证路由、分页、分 P、受限画质、混排帖选轨与图集身份。
- test_telegram_media.py — 验证公开范围、翻页、预览身份和错误分类。
- requirements.in — 构建与运行时的直接依赖。
- requirements.txt — uv 锁定传递版本和分发包散列。

[PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
