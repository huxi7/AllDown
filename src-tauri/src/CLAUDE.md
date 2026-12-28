# src-tauri/src/
> L2 | 父级: ../CLAUDE.md

成员清单
models.rs: IPC 目录画质、导航判定、逐项输出与执行期 Delivery 枚举。
main.rs: 原生入口，先识别工具监督模式。
lib.rs: 组合根，恢复队列，退出时限时回收队列与后台浏览器。
commands.rs: 取消导入，转交预览与网站登录，返回入队新增数。
tools.rs: 内嵌工具绝对路径、并行运行状态检测与共享格式排序。
resolver.rs: 并行解析多来源，按导航目标或媒体身份合并目录。
links.rs: 提取分享链接、BV 号与直链图片标题，检查来源和协议。
adapters.rs: 监督站点进程，转换目录、受限画质、公开预览与下载描述。
gallery.rs: 按作品或公开消息暂存原件，按需加载缩略图。
generic.rs: yt-dlp 通用目录，按执行期选轨返回各档高度与体积，跳过 YouTube HLS 清单。
browser/: AllDown 专属 Chrome 生命周期与 CDP。
xiaoe/: 小鹅通页面目录与媒体适配。
engine/: 子进程监督、下载与媒体验证。
queue/: SQLite 持久状态、恢复与自适应并发。

[PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
