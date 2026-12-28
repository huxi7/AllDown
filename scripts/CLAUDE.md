# scripts/
> L2 | 父级: ../CLAUDE.md

成员清单
package_app.py: 校验缓存分层图标，构建应用后装配并重新签名。
native_icon.py: 编译原生图标，校验素材与产物摘要，限制应用身份。
icon_workflow.yml: 私有图标构建模板，在 macOS 26 选择 Xcode 编译。
prepare_tools.py: 组合媒体工具、Deno 与 FFmpeg 资源清单。
build_media.py: 从固定 Git 对象提取模块，打包并校验 yt-dlp。
media/: 站点目录、图集、公开预览和离线样本。
build_ffmpeg.py: 固定源码构建 FFmpeg 与静态 LAME，检查动态依赖。
tools.lock.json: Apple Silicon 工具版本、来源与校验值。
queue_fixture.py: 为命令行与验收入口生成本机 MP4、HLS 和异常响应。
verify_queue.py: 运行隔离队列和 HLS 验收，核对续传与成品轨道，归档 JSON 证据。
fetch_references.py: 按固定提交恢复第三方参考源码。

[PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
