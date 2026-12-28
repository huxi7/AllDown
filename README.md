# AllDown

本机音视频、图文与小鹅通课程下载器。
Tauri 2、React、TypeScript 与 Rust 驱动界面和持久队列。
yt-dlp 获取媒体，FFmpeg 导出，ffprobe 验证成品。

## 打开应用

交付应用位于 `build/AllDown.app`。
`npm run app` 将 Tauri 应用产物移到该路径。
构建结束只保留这一份应用包，避免 Spotlight 显示重复结果。
当前版本面向 Apple Silicon macOS 12 及以上。
应用内包含下载工具。网站登录和抖音作者页使用已安装的 Google Chrome。
实际验收状态见 [验证记录](docs/verification.md)。

## 使用

1. 打开「新建下载」（⌘N），粘贴链接、分享文案或 B 站 BV 号。输入框下方可预选保存位置或「仅音频」。回车解析，Shift 加回车换行。每批最多 32 条链接。
2. 公开链接直接解析。需要登录时，从解析提示或设置的「网站登录（可选）」打开 AllDown 专属 Chrome。登录完成后重新解析。
3. 选择条目。勾选多篇图文后点“解析所选图文”。小鹅通单课可点“查看所属课程”。
4. 检查画质、音频和预估大小，按 ⌘↩ 加入队列。B 站会员画质另行标注，普通可用画质仍可直接下载。
5. 在「下载任务」（⌘1）暂停、继续、取消或重试。遇到“等待登录”，点该行“去登录”，完成后点“已登录，继续”。
6. 点击侧栏最近完成的文件可在 Finder 定位。在「已完成」（⌘2）中按文件名、标题、平台或格式搜索。双击打开媒体，点文件夹在 Finder 中定位。
7. “清除已停止”和“清空记录”需再次点击确认。清除记录会保留已完成的文件。

## 图文与公开预览

多图作品自动显示缩略图网格。混合列表可按类型筛选，Shift 点击连选。
筛选会保留已勾选的条目。只想下载当前看到的内容时，点“取消隐藏项勾选”。
正文默认不勾选。选中后单独保存为 UTF-8 TXT。实况的静图和短片可分别选择。
目录标题旁的返回键可恢复上一层的筛选、选择与滚动位置。
重复导入同一目录、同一输出的任务会复用已有记录。移除记录后可以重新下载。

公开 t.me 消息和频道链接可直接粘贴。只保存公开网页中的图片和视频预览。
预览的分辨率和时长取决于公开页面。私聊、私有频道和账号原件不在范围内。
微信视频号分享码通过腾讯元宝解析。请仅提交愿意交给该服务的分享码。
Pixiv 插画、漫画和画师作品目录需要登录 Pixiv。

[平台与适配范围](docs/references.md) · [实测范围](docs/verification.md)

## 输出与队列

选择中仅含原件时隐藏转换选项。混合目录按条目确定输出。视频保留原声。
视频优先 MP4。无法兼容的编码保留为 MKV，避免无必要的重编码。
音频默认原始音轨，直接复制；MP3、M4A 可以指定码率。
课程转文字推荐 MP3 64 kbps 单声道，一小时约 29 MB。
MP3、M4A 支持 32、64、96、128、192、320 kbps，默认 128 kbps。
严格体积限制可选 32 kbps 单声道，102 分钟约 25 MB，音质低于 64 kbps。
预估随质量选择更新，缺失来源信息时标明假设或未知。
下载进度显示源流量，压缩后成品大小单独预估。
自动模式从 3 个任务起步，受并发上限约束。上限默认为 4，可调整至 1–8。
分片连接按 32 路总预算分配，每任务 4–8 路。一次导出一个任务。应用未设置下载限速。
小鹅通自动解析与下载使用后台 Chrome，只在主动登录时显示窗口。
传输错误最多重试 3 次，任务执行最多 4 次。遇到限流会遵守来源等待时间。

## 本机数据

- 队列与设置位于 `~/Library/Application Support/local.alldown.app/queue.sqlite`。
- 专属 Chrome 登录资料位于同目录的 `chrome-profile/`。
- 默认成品目录为 `~/Downloads/AllDown`。
- 任务临时内容位于所选目录的 `.alldown/<任务编号>/`。

重启会恢复队列。下载引擎在来源支持时尝试续传。
音视频按执行重新解析。图集和公开预览的临时地址在内存中最多保留两分钟。
任务保留来源页、标题、路径和输出选择。分享页地址本身可含访问参数。
同一数据目录由文件锁限制为单实例。
当前提交策略需要目录支持硬链接。APFS 已验收。
音视频逐轨核对时长，图片检查文件特征，正文验证 UTF-8。成品以无覆盖方式提交。
不支持硬链接的目录会在下载前提示更换保存位置。

## 开发与构建

本次开发使用 Node 26.3.0、npm 11.16.0、Rust 1.99.1 与 Apple Command Line Tools。
构建站点工具需要 Git 和 uv。Python 依赖与散列见 `scripts/media/requirements.txt`。
其余依赖由 `package-lock.json`、`src-tauri/Cargo.lock` 和 `scripts/tools.lock.json` 固定。

```sh
npm ci
python3 scripts/fetch_references.py
npm run tools
npm run check
npm run app
```

`npm run tools` 构建内嵌 yt-dlp 和站点工具，下载并校验固定版本的 Deno。
FFmpeg 8.0.1 从官方固定源码构建。LAME 3.100 静态库路径与散列由工具锁记录。
构建 FFmpeg 需要该静态库、对应头文件及 Apple 编译工具。
应用运行只使用打包资源，构建步骤才使用本机编译依赖。

```sh
npm run tauri dev
```

`tauri dev` 与本机应用使用同一队列身份。请先关闭另一实例。
依赖准备完成后可离线重新构建前后端。

新版分层图标位于 `src-tauri/icons/AllDown.icon`。
Apple 官方渲染已验证浅色、深色与小尺寸。
原生图标已由私有 GitHub macOS 构建机的 Xcode 编译。
`npm run app` 自动使用校验后的产物，本机无需 Xcode。
图标素材修改后，须重新云端编译或运行 `npm run app:native`。
本机重新编译需要 Xcode 26+；Command Line Tools 不含 actool。
图标摘要不一致或编译失败时保留当前交付包。

## 验收入口

```sh
cargo run --manifest-path src-tauri/Cargo.toml --example acceptance -- resolve URL OUTPUT_JSON
cargo run --manifest-path src-tauri/Cargo.toml --example acceptance -- import URL DATA_DIR OUTPUT_DIR video
cargo run --manifest-path src-tauri/Cargo.toml --example acceptance -- run ITEMS_JSON DATA_DIR OUTPUT_DIR
```

`acceptance` 与桌面应用共用正式解析器、队列和内嵌工具。
运行 `npm run app` 后，执行 `npm run verify:queue`。本机 FFmpeg 负责合成样本。
该命令编译当前 Rust 队列验收程序，默认调用交付包中的媒体工具。
验收含并发、暂停重启、取消、限流、断线续传、强退恢复及 HLS 四种输出和缺片拒绝。
临时队列和样本自动清理，报告写入 `test-results/quality/queue-*/`。

## 适用范围

支持点播与已有回放。实时直播、受保护媒体与仅有试看权限的资源会给出能力提示。
站点可用性取决于 yt-dlp、页面结构、账号权限与地区。可登录的网站见设置。
网盘、磁力、BT、Pixiv 小说和小鹅通课程图文及附件不在本次范围。
Windows 尚未构建验收。

当前用途为本机个人使用，项目自身发布许可证尚未选择。
参考源码、运行时许可与尚待补齐的公开分发材料见 [来源记录](docs/references.md) 和 [第三方说明](third-party/README.md)。
