# 参考源码与复用记录

参考原件位于 `.references/`。站点工具从已固定的 Git 对象构建。

| 仓库 | 固定提交 | 实读文件 | 许可与使用方式 |
|---|---|---|---|
| [MoyerZhang-Claude/link-downloader](https://github.com/MoyerZhang-Claude/link-downloader/tree/a5bdd54ce74774f7bcad5afd86db3117f0cf4d49) | `a5bdd54ce74774f7bcad5afd86db3117f0cf4d49` | app/extractors.py、app/core、bili_lists.py、pixiv*.py、douyin_posts.py、tg.py、pan/internal/provider/telegram | GPL-3.0。选用 Python 站点模块，Telegram 独立解析公开网页 |
| Clearner1/xiaoetong-video-downloader | `800a9507a753a4b3d241c2c944eafaf59ebd022a` | README.md、src/main.js、src/core/xiaoe-parser.js、src/core/downloader.js | README 存在 MIT 徽章与非商业表述，未找到独立 LICENSE。仅核查流程，没有复制代码 |
| Code-Eat-Rabbit/XET-Video-Downloader | `1ce240beae6c3266e9301044698035c25a364551` | main.py、LICENSE | MIT，Copyright 2026 Yourton Ma。仅参考浏览器捕获与参数数组调用思路，没有复制 Python 实现 |
| jackwener/OpenCLI | `36bbbd7f60bd361a96e62e417a28ea09d6c2266b` | clis/xiaoe/catalog.js、play-url.js、content.js、LICENSE | Apache-2.0。小鹅通页面脚本移植目录字段、Vue 遍历和已授权播放接口逻辑 |
| yetone/magpie | `fcc0daa23e990dd02d7da66167283e6242af3b66` | internal/gui/assets/app.css、index.html | MIT。参考系统字体、紧凑侧栏、细分隔线与选择器视觉，未复制界面代码 |
| design-system-reference（Magpie `c7810ea5cc5aec34d7efed2b2f776f4786fe5b63`） | 本机 `~/Desktop/DesignerSystemReference` | tokens.css、tokens.json、DESIGN_SYSTEM.md、AGENTS.md、preview/ | MIT。`src/design/tokens.css` 逐字复制编译产物；组件配方与禁令按规范重写，许可原文见 `third-party/licenses/Magpie-c7810ea-MIT.txt` |

## 来源

- [Clearner1 固定版本](https://github.com/Clearner1/xiaoetong-video-downloader/tree/800a9507a753a4b3d241c2c944eafaf59ebd022a)
- [Code-Eat-Rabbit 固定版本](https://github.com/Code-Eat-Rabbit/XET-Video-Downloader/tree/1ce240beae6c3266e9301044698035c25a364551)
- [OpenCLI 固定版本](https://github.com/jackwener/OpenCLI/tree/36bbbd7f60bd361a96e62e417a28ea09d6c2266b)
- [Magpie 固定版本](https://github.com/yetone/magpie/tree/fcc0daa23e990dd02d7da66167283e6242af3b66)

界面另读取本机 FocusDesk 的 `Features/Shared/DesignSystem.swift`。
字段沿用其左标签右值、12 点内边距与细分隔线原则。
本轮只读取 FocusDesk 源码，未修改该项目。

## 站点适配

`scripts/build_media.py` 的 MODULES 对应构建时复制的文件名。
REMOVE 从 collection、bili_lists 与 pixiv 去除 Windows 应用初始化依赖。
站点工具按需注册提取器和五项 yt-dlp 补丁。构建时复核补丁函数签名。
站点会话由 AllDown 提供，存储和调度由 Rust 实现。
上游 GUI、Go 网盘引擎和种子服务均不参与构建。

| 来源 | 入口与媒体 | 适配路径 |
|---|---|---|
| 抖音 | 视频、短链、图集、实况、合集、作者 | 分享页与作品页，作者列表使用 Chrome 标签 |
| 快手 | 视频、图片、短链 | KuaishouShare |
| 微信视频号 | 视频、图集 | WeixinChannels，分享码通过已登录的腾讯元宝解析 |
| B 站 | 视频、分 P、动态、专栏、投稿、收藏夹、合集 | BilibiliShare、BilibiliOpus、bili_lists 与 yt-dlp |
| 小红书 | 笔记、视频、实况、短链 | XiaoHongShuNote，保留原始分享页 |
| X 与 Instagram | 视频、图片和混排帖 | Twitter 与 Instagram 提取补丁 |
| TikTok | 视频与 Photo 图集 | 网页和应用数据的图片提取补丁 |
| 微博 | 微博图片与视频 | WeiboPost 与 yt-dlp |
| Pixiv | 插画、漫画、作者、精选与收藏 | pixiv 与 pixiv_lists，账号绑定作品身份 |
| Telegram | 公开频道和消息的图片、视频预览 | 解析公开嵌入页与频道分页，按消息刷新地址 |
| YouTube 和通用站点 | 视频、音频与播放列表 | yt-dlp，登录入口见 browser/sites.rs |

表格描述代码路径。外站实测结果单列于[验证记录](verification.md)。
B 站列表中的裸 BV 对应首 P。粘贴视频页可展开多 P。
Telegram 仅使用网页公开预览。私聊、账号与原件浏览不在范围内。
抖音使用分享页可核对的画质，不含上游独立浏览器读取更高档位的兜底流程。

## 复用边界

`src-tauri/src/xiaoe/catalog.js` 迁移 OpenCLI 的课程目录字段与 Vue 入口。
脚本收集已暴露列表，保留章节顺序，并输出发现边界。
每轮最多展开 80 章、发现 5000 项，时限 60 秒。
目录完整性核对顶层分页与各章总数。
滚动稳定只结束滚动观察。
顶层分页到底且章节全部渲染时，跳过滚动观察。
完整性另要求已渲染章节数等于顶层条目数。

`src-tauri/src/xiaoe/media.js` 迁移 OpenCLI 的授权视频接口与媒体发现入口。
请求使用当前店铺的浏览器会话。签名 URL 只在执行时返回。
媒体描述不写入持久队列。

域名校验加入 `h5.xet.pomoho.com` 店铺后缀。
页面导航仅接受已列明的小鹅通 HTTPS 域名。
浏览器使用应用专属资料目录与本机动态调试端口。

Apache-2.0 全文保存在 `third-party/licenses/OpenCLI-Apache-2.0.txt`。
上游该提交没有独立 NOTICE 文件。
项目自身的发布许可证尚未选择。

## 源码核查结论

Clearner1 的媒体任务外层与分片循环均串行执行。
Code-Eat-Rabbit 逐个访问链接，设置五个分片并发。
它没有课程目录自动发现，也没有多媒体任务并发。
OpenCLI 的目录校验只接受 `h5.xet.citv.cn`。
其列表发现受组件深度、滚动次数与首个列表返回限制。

## 真实店铺验证边界

2026-11-06 已用应用专属 Chrome 打开用户提供的店铺链接。
CDP 连接成功，浏览器跳转到密码与验证码登录表单。
用户完成登录后，实际页面标题为“2026.8.17 分享一个自用的用 AI 完成学习的流程…”。
播放器时长为 6135.183 秒。媒体清单包含 ENDLIST 与 1238 个分片。
媒体清单 HTTP 200，首分片 Range 请求返回标准 TS。
FFprobe 成功识别 H.264 视频轨与 AAC 音频轨。
这些证据确认该入口为已有回放。
主回放已通过正式队列完成 MP4 与 M4A，时长约 6135.18 秒。
同课程纯音频条目已由正式队列完成 M4A，6163.957 秒单 AAC 音轨。

单课页面提供唯一父课程“「2025」浪前成长前哨站”。
父课程包含三章，共 104 项，其中 103 项为音视频。
另 1 项为图文，适配器标记不可下载。
顶层目录总数为 3，前后分页状态均为 no-more。
各章发现 2、54、48 项，分别等于页面 section_num。
目录结果据此标记 complete。
单课入口仍返回一项，另提供父课程链接供显式解析。

## 小鹅通覆盖矩阵

| 场景 | 本轮证据 | 边界 |
|---|---|---|
| 专属 Chrome 与登录 | 真机已打开独立资料，登录前返回登录页，用户登录后可读回放 | 保留会话后的长期有效性尚未验证 |
| 用户回放媒体 | 实际清单、TS 分片和 ffprobe 通过 | 最终成品以队列验收记录为准 |
| 父课程与完整目录 | 真机发现三章 104 项，分页和各章总数一致 | 尚未遍历下载全部 103 项音视频 |
| 图文条目 | 真机发现 1 项并标记不可用 | 首版范围为音视频 |
| 新版资源类型 | 真机确认字段与旧版含义不同，18 个页面脚本回归测试通过 | 以资源编号前缀统一视频、音频与回放类型 |
| 纯音频课程 | 正式队列下载并导出 M4A，单 AAC 音轨 6163.957 秒 | 已与目录声明 6163 秒核对 |
| 登录失效 | 页面脚本夹具返回 LOGIN_REQUIRED，初始未登录页面已实测 | 登录后的强制会话失效尚未实测 |
| 无权限章节 | 夹具验证 ACCESS_DENIED，并拒绝预告素材作为成品源 | 尚未取得真实无权限章节样本 |
| 试看与试听 | 夹具覆盖带试看 URL 的未购买页面与 detail 权限拒绝 | 真实未购买试听样本尚未实测 |
| 实时直播 | 夹具验证独立错误，有限时长回放免于文本误判 | 实时直播样本尚未实测，下载引擎另检查 is_live |
| DRM 与专有保护 | 夹具验证受保护播放器错误；未移植专有解密代码 | 尚未取得真实保护样本 |
| 重定向与同课重解析 | 正式 Rust 入口连续三次解析成功，耗时 3.949、3.030、3.096 秒 | 长回放两个并发任务已完成，跨店铺长期使用仍需观察 |
| 嵌套专栏 | 收集已暴露专栏并报告 partial | 嵌套专栏需要用户单独解析，未实测深层目录 |

页面脚本通过 `node --test src-tauri/src/xiaoe/*.test.mjs` 执行。
Rust 重定向测试由 `cargo test --lib browser::policy::tests` 执行。
`browser_check` 例程复用正式 Browser 与媒体解析入口。
已消除 document.readyState 必须 complete 的等待约束。
页面达到 interactive 且目标内容出现后即可读取。
play() 的缓冲 Promise 由媒体轮询独立观察。
夹具验证永久 pending 的 play() 不阻塞地址发现。
当前播放器试看状态优先于已捕获的播放 URL。
已获完整权限时，允许页面保留试看配置。
权限提示只读取当前接口和播放器内的可见提示。
单课有限播放时长与章节 video_length 会传入资源契约。
纯音频页面通过 AudioContent.audioBaseInfo 提供签名源。
该页面没有 audio DOM，签名源优先于未签名源。
单课声明时长从 audio_length 传入资源契约。
折叠章节依据 Vue 展开状态执行，兼容缺失的 ARIA 属性。
修复后的正式目录解析再次返回 104 项 complete。
此前两次 54 项结果均保持 partial。
本地验收 JSON 位于 `test-results/`，该目录已被 Git 忽略。
这些 JSON 包含稳定课程身份与目录结果，不含短期媒体签名。

[PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
