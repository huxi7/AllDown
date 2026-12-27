# src/
> L2 | 父级 ../CLAUDE.md

前端收集导入选择，呈现 Rust 队列快照。
业务状态由 Rust 持久保存。
音视频可转换，图文和公开预览逐项保存。
导入默认目录跟随设置，自定义目录限于当前会话。
视觉遵循 design/ 的 Magpie Token 与组件配方，圆角统一为连续曲率。

成员清单
- design/ — 视觉底座：上游 Token、扩展 Token、原子组件与守门测试。见 design/CLAUDE.md。
- assets/ — 设置页浅深色应用图标，由原生预览缩放。见 assets/CLAUDE.md。
- main.tsx — 挂载 React 根节点，加载全局样式。
- App.tsx — 组合根。标题栏只展示页面名称与进行中摘要；保留原生红绿灯留白，切换页面保留草稿。
- App.test.tsx — 验证统一入口、草稿、网站登录、保存与快捷键。
- contracts.ts — 对齐 Rust 输出模式、原件、预估与网站登录契约。
- api.ts — 封装窗口、导入取消、预览、网站登录与入队计数。
- useBackend.ts — 唯一轮询者。串行读取快照，按活跃度调整节奏，工具检测只在启动与异常时执行。
- useBackend.test.ts — 验证快照引用稳定与工具检测不随轮询重复。
- snapshot.ts — 快照结构共享与轮询节奏的纯规则，未变任务保留旧引用。
- snapshot.test.ts — 验证按 id 结构共享与轮询间隔。
- ImportPanel.tsx — 批选作品、恢复目录，按内容呈现网格或列表。
- media.ts — 统一媒体名称、图标、目录导航、选帖合并与原件判定。
- estimates.ts — 按码率或原件大小预估成品与流量。
- estimates.test.ts — 验证原件字节、体积汇总、未知字段与传输边界。
- queueStats.ts — 概览格纯规则。只统计无需用户操作即会继续的任务，未知大小单独计数。
- queueStats.test.ts — 验证剩余流量、未知计数与完成时间边界。
- QueueOverview.tsx — 下载页四格概览：下载速度、剩余流量、预计完成、同时下载。
- TaskList.tsx — 队列与任务行。按媒体类型显示图标、输出和文件操作。
- StateView.tsx — 列表容器内的空态、无结果与读取失败，失败语气为 alert。
- Segmented.tsx — 分段控件，单选与按下两种语义，指示器按选中项滑动。
- ConfirmButton.tsx — 两段式确认按钮，3 秒、失焦或 Esc 退回，取代模态确认框。
- SettingsPanel.tsx — 呈现应用身份、下载偏好、网站会话与工具状态。
- Select.tsx — 原生菜单外包设计系统选择器外观，禁用时外层降为 .5。
- Notice.tsx — 唯一反馈组件，就地提示与浮动提示共用；✓、!、× 图形区分语气，error 为 alert。
- format.ts — 唯一展示格式来源：十进制大小、时长、时钟、日期、~ 路径、输出标签；*Parts 分离数值与单位。
- styles.css — 样式入口。引入 design/ 三层，只写窗口骨架与三页组合布局。
- ImportPanel.test.tsx — 验证批量选帖、导航恢复、预估、登录与入队计数。
- TaskList.test.tsx — 验证附件定位、确认、清除、状态、进度、筛选和排序。

[PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
