# AllDown - 本机音视频、图文与课程下载器
Tauri 2.12.5 + React 19.3.1 + TypeScript 7.0.2 + Rust + SQLite + CPython 3.12.13

<directory>
src/ - 用户界面与 IPC 契约。
src-tauri/ - 桌面后端与工具资源。
scripts/ - 依赖构建、站点适配与受控验收。
docs/ - 接口、来源与验收记录。
third-party/ - 第三方原始许可与固定来源清单。
.references/ - 固定提交的第三方参考源码。
</directory>
<config>
.gitattributes - 保留第三方原文行尾与空白。
.gitignore - 排除工具、构建、会话与验收数据。
package.json - 前端与应用构建命令、设置页版本。
scripts/package_app.py - 校验工具指纹，构建唯一交付应用包。
scripts/verify_queue.py - 隔离验收队列恢复、分片和成品轨道。
scripts/media/requirements.txt - 站点工具版本和散列。
scripts/native_icon.py - 编译、校验并装配原生分层图标。
package-lock.json - 固定 npm 依赖。
tsconfig.json - TypeScript 严格编译选项。
vite.config.ts - 开发端口与组件测试配置。
src-tauri/Cargo.toml - Rust 依赖与编译入口。
src-tauri/Cargo.lock - 固定 Rust 依赖。
src-tauri/tauri.conf.json - 应用标识、窗口、资源与 CSP。
</config>

Rust 持有任务与输出选择。React 读取快照。
原生红绿灯覆盖内容顶部，标题栏透明融入界面。
侧栏分离新建下载、下载任务、已完成与设置。
新建下载与设置共用品牌图标。
src/design/ 提供 Magpie Token、组件配方与守门测试。
全部圆角使用苹果连续曲率角，半径取设计系统职责值。
新建下载可预选仅音频与保存位置。
视频默认最佳可用画质，音频默认原音轨。
浏览器后台解析，只在主动登录时显示窗口。
浏览器会话只使用 AllDown 专属 Chrome 资料。
移除队列记录保留成品，并取消对应执行。
预估区分成品大小与传输流量。
预估与下载共用同一格式排序。
来源页每次执行只解析一次，各轨并行下载。
批量清除与丢弃续传进度的操作采用两段确认。
图集地址留在限时内存中，队列按作品身份刷新。
Telegram 公开预览与图集共用缓存和传输。
实现状态与验收结论分别记入 docs/verification.md。
项目用途为本机个人使用。项目许可证尚未选择。
