# src/
> L2 | 父级 ../CLAUDE.md

前端收集导入选择，呈现 Rust 队列快照。
业务状态由 Rust 持久保存。
音视频可转换，图文和公开预览逐项保存。
导入默认目录跟随设置，自定义目录限于当前会话。
视觉遵循 design/ 的 Magpie Token 与组件配方，圆角统一为连续曲率。

成员清单
- design/ — 视觉底座：上游 Token、扩展 Token、原子组件与守门测试。见 design/CLAUDE.md。
- assets/ — 新建下载与设置共用浅深色应用图标，由原生预览缩放。见 assets/CLAUDE.md。
- main.tsx — 挂载 React 根节点，加载全局样式。
- App.tsx — 组合页面、侧栏、最近文件与窗口快捷键。协调任务登录和草稿。
- AppIcon.tsx — 按系统外观选择浅色或深色应用图标。
- App.test.tsx — 验证跨页草稿、快捷键隔离、保存、复检与登录。
- contracts.ts — 对齐 Rust 输出模式、原件、画质高度、受限档位与网站登录契约。
- api.ts — 封装窗口、导入取消、预览、网站登录与入队计数。
- useBackend.ts — 串行轮询快照。独立检测工具与浏览器并报告超时。
- useBackend.test.ts — 验证快照复用、检测节奏、超时、复检与迟到响应隔离。
- snapshot.ts — 快照结构共享与轮询间隔。队列和轮询共用活跃判定。
- snapshot.test.ts — 验证按 id 结构共享与轮询间隔。
- ImportPanel.tsx — 组合链接输入、单视频画质与批量目录。保留导航选择。
- media.ts — 统一媒体名称、图标、目录导航、选帖合并与原件判定。
- estimates.ts — 按码率或原件大小预估成品与流量。
- estimates.test.ts — 验证原件字节、体积汇总、未知字段与传输边界。
- queueStats.ts — 概览格纯规则。只统计无需用户操作即会继续的任务，未知大小单独计数。
- queueStats.test.ts — 验证剩余流量、未知计数与完成时间边界。
- QueueOverview.tsx — 下载页四格概览：下载速度、剩余流量、预计完成、同时下载。
- TaskList.tsx — 按调度状态筛选队列。提供来源登录、成品搜索与文件操作。
- StateView.tsx — 列表容器内的空态、无结果与读取失败，失败语气为 alert。
- Segmented.tsx — 分段控件，单选与按下两种语义，指示器按选中项滑动。
- ConfirmButton.tsx — 两段确认。确认态聚焦，失焦、Esc 或 3 秒后退出。
- SettingsPanel.tsx — 组合应用身份、下载偏好、折叠式网站登录、工具复检与保存栏。
- Select.tsx — 原生菜单外包设计系统选择器外观，禁用时外层降为 .5。
- Notice.tsx — 唯一反馈组件，就地提示与浮动提示共用；✓、!、× 图形区分语气，error 为 alert。
- format.ts — 格式化状态、大小、时长、重试时刻、路径与输出名称。
- styles.css — 样式入口。组合窗口、目录、输出选项、队列与设置。
- ImportPanel.test.tsx — 验证预选输出、画质权限、断连、导航恢复与入队。
- TaskList.test.tsx — 验证状态、搜索、确认、登录与清除范围。

[PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
