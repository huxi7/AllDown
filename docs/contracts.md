# IPC 与运行边界

所有序列化字段使用 snake_case。时间戳单位为毫秒。
TaskRecord.progress 范围为 0 到 1，未知值为 null。
OutputSpec.mode 必填，可选 video、audio 和 original。
图片、正文、实况及 Telegram 公开预览保存为 original。
视频模式下的纯音频按原声输出。身份键按生效模式去重。
collection 打开目录，post 支持单篇或批量展开。两者均为导航项。
导航按完整目标去重，保留分页片段。
公开预览的资源编号带 web- 前缀。
quality 接受 best、1080、720、480。
audio_format 接受 m4a、mp3、original。
audio_quality 接受 original、32、64、96、128、192、320。
旧任务缺失 audio_quality 时恢复为 original。
original 音频格式只允许 original 质量。
指定 32 或 64 kbps 时使用单声道。
ResolvedItem 的大小、音频码率与各画质体积允许未知。
video_heights 按 quality 记录所选视频轨的像素高度，与 video_sizes 独立。
locked_formats 保存 B 站单视频明确报告的会员档位名称。
旧任务缺失这两项时恢复为空映射与空列表。
传输中 total_bytes 表示来源流量。
完成后 downloaded_bytes 和 total_bytes 都表示成品大小。
中断恢复核对硬链接身份和成品大小后沿用同一口径。
retry_wait 的快照取任务退避和同来源冷却中较晚的时刻。
导入成品预估独立计算，不作为传输进度分母。
CatalogResult 的 parent_url、parent_title 表示所属课程。
单课导入只返回该课。用户显式点击后解析所属课程。
AppError.code 统一为 lower_snake_case。
video 输出优先 MP4，必须含视频与音频轨。原件保留来源轨道。

## 前端命令

- resolve_link({request}) 接受分享文案与 BV 号，返回 CatalogResult。
- cancel_resolve({requestId}) 只取消对应的导入请求。
- preview_image({sourceUrl, resourceId}) 返回暂存缩略图数据或 null。
- create_tasks({items, output}) 返回事务新增任务数。重复项沿用已有记录。
- get_snapshot() 返回 QueueSnapshot。
- task_action({taskId, action}) 返回 null。action 为 pause、resume、cancel、retry、remove。
- clear_tasks({scope}) 返回移除数量。scope 为 completed、stopped、inactive。
- update_settings({settings}) 返回 Settings。
- choose_output_directory() 返回 string 或 null。
- open_task_output({taskId, reveal}) 返回 null。
- get_tool_status() 返回 ToolStatus[]。
- get_browser_status() 返回 BrowserStatus。
- open_login({url}) 返回 BrowserStatus。
- resume_waiting_login() 返回 null。

前端定期读取快照，重连后立即重读。
后端不发送推送事件，快照是唯一来源。
轮询间隔：活跃时 1 秒，空闲时 2.5 秒，窗口隐藏时 5 秒，失联时 2 秒。

## Rust 协作

models.rs 定义 MediaResolver trait。
解析器按输出选择返回临时 Delivery。
Page 交给 yt-dlp，Tracks 复用站点选轨。
Original 接收正文或带请求头的候选网址。
Telegram 以具体公开消息为来源，预览与图集共用临时缓存。
图集在内存中保留 120 秒，最多 1000 项。
每项执行时取走一次。重试或过期时按原帖刷新。
预览只访问已解析条目的缩略图，限制为 1 MiB 和 4 路并发。
MediaSource.headers 只存在内存，不持久化。
tools::Tools 包含 yt_dlp、ffmpeg、ffprobe、deno 的 PathBuf。
queue::Queue 接收 Tools、Arc<dyn MediaResolver> 与数据目录。
主入口在 Tauri 前调用 engine::supervise::maybe_run()。
Queue 的关闭方法必须停止并等待子进程。
remove 取消活跃执行并移除记录，保留已完成文件。
stopped 包含 paused、failed、cancelled。
inactive 包含 stopped 与 completed。
数据库确认移除后才清理续传材料。
状态转换同步持久化。持续进度只刷新内存。
后台解析采用无窗口 Chrome，显式登录才显示窗口。
两种浏览器模式共用专属资料，切换时正常退出旧进程。
站点登录导航到固定 HTTPS 首页。小鹅通仅接受店铺白名单。
Chrome 按当前平台筛选 Cookie，经监督器标准输入传给站点进程。
网站登录完成后，命令恢复等待登录的任务。
自动下载不打断可见登录，返回等待登录状态。

应用标识符为 local.alldown.app。
主窗口启用 decorations，使用 Overlay 与 hiddenTitle。
原生红绿灯参数为 x=19、y=28，保留系统窗口阴影。
该参数使按钮中心纵坐标为 26 点，匹配原生 unified 工具栏。
窗口 capability 只允许 main 的拖动、缩放和关闭、最小化。
App 的顶部区域使用 data-tauri-drag-region。
浏览器资料为 app_data_dir/chrome-profile。
SQLite 位于 app_data_dir。
任务临时文件位于输出目录 .alldown/<task-id>。

[PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
