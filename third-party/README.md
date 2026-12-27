# AllDown 第三方组件记录

本记录对应 Apple Silicon 本机构建。
AllDown 当前用于个人本机使用。
项目自身的发布许可证尚待用户决定。

工具版本、下载校验值由 `scripts/tools.lock.json` 固定。
构建产物校验值由 `src-tauri/resources/tools/manifest.json` 记录。
许可原文位于 `licenses/`，来源与文件校验值位于 `sources.json`。

## Magpie 设计 Token

界面的 `src/design/tokens.css` 逐字复制 design-system-reference 的编译产物。
其数值提取自 Magpie 固定提交 `c7810ea5cc5aec34d7efed2b2f776f4786fe5b63`，采用 MIT 许可。
许可原文位于 `licenses/Magpie-c7810ea-MIT.txt`，随前端产物一同分发。

## 站点与下载工具

应用内的 yt-dlp 2026.12.12 由 PyInstaller 6.22.3 打包。
同一工具包含 yt-dlp-ejs 0.9.0、curl-cffi 0.16.3 与站点适配器。
Python 依赖散列见 `scripts/media/requirements.txt`。随包保存各安装包提供的许可，位于 `_internal/licenses/`。
`licenses/` 中的 yt-dlp 2026.10.26 和 EJS 0.8.0 文件仅为来源存档。

[link-downloader 固定提交](https://github.com/MoyerZhang-Claude/link-downloader/tree/a5bdd54ce74774f7bcad5afd86db3117f0cf4d49) 采用 GPL-3.0。
构建时从该提交提取站点模块，去除 Windows 初始化依赖。
模块、修改内容和编译入口见 `scripts/build_media.py`，上游许可见 `licenses/link-downloader-a5bdd54-GPL-3.0.txt`。
Telegram 只解析公开网页预览。文件传输复用 Rust 原件引擎。
AllDown 通过子进程调用工具。站点选择、授权状态与下载描述经标准输入输出传递。

## FFmpeg 与 ffprobe 8.0.1

两项工具从官方 `n8.0.1` 源码在本机编译。
源码归档 SHA-256 为 `679aa13a19415d5ddab91e580084e3ab20c963c8240001e5cbb955a97bdd81b1`。
配置采用静态 FFmpeg 库、VideoToolbox、AudioToolbox 与 LAME。
实际 `ffmpeg -L` 输出 LGPL-2.1-or-later。
构建参数与成品散列由工具 manifest 保留。[固定源码](https://github.com/FFmpeg/FFmpeg/tree/n8.0.1)

归档包含 LGPL 2.1 全文、上游 LICENSE.md 和 IJG 声明。
`jfdctfst.c`、`jfdctint_template.c`、`jrevdct.c` 按 n8.0.1 原文编译。

This software is based in part on the work of the Independent JPEG Group.

## LAME 3.100

FFmpeg 静态链接本机 LAME 3.100 的 `libmp3lame.a`。
静态库 SHA-256 为 `07ef65f21dc40b2760c42dabf51061ec38bdfd55bad0b52a721d2e8e2886f94b`。
原始 COPYING 与 LICENSE 均从实际安装包复制。
LAME 使用 LGPL-2.0-or-later。
感谢 LAME 项目及其贡献者。[LAME 项目](https://lame.sourceforge.io/)

## Deno 2.9.8

应用使用官方 `deno-aarch64-apple-darwin.zip`。
归档 SHA-256 为 `9f0bf660393da2eaff044cdc7444cb08c73f235849b61d224d825a194ce7c98e`。
实际二进制报告 V8 `15.0.245.2-rusty` 与 TypeScript `6.0.3`。
Deno 主许可为 MIT。[固定版本](https://github.com/denoland/deno/tree/v2.9.8)

Deno 源码提交为 `fe7ed012d92c642fd8e5607ac5a45d517538b5c5`。
已保留该提交中的 Node 类型、Undici 与 WebGPU 许可。
TypeScript 6.0.3 的 Apache 2.0 与第三方声明已归档。

Deno 锁定 Rusty V8 150.4.0。
其源码提交为 `5c15a6995c9bb4bacd3e341b59fff32c909c80bf`。
该版本将 V8 固定于 `ac1e23989121713ca642f6650b34deff7b686896`。
Rusty V8 的 MIT 与该 V8 提交的 BSD 声明已归档。

本轮尚未生成 Deno 全部 Rust crate 的逐项许可清单。
V8 的 ICU、LLVM 等原生子模块声明仍需补齐。
固定子模块来源记录在 `DENO-NATIVE-SOURCES.md`。
本轮访问 Chromium Git 源时发生 TLS 连接失败。

## OpenCLI 页面脚本

小鹅通页面脚本参考固定 OpenCLI 提交。
该提交为 `36bbbd7f60bd361a96e62e417a28ea09d6c2266b`。
Apache-2.0 全文已保留，修改说明位于脚本头部。
源码复用范围与实测记录见 `docs/references.md`。[OpenCLI 固定版本](https://github.com/jackwener/OpenCLI/tree/36bbbd7f60bd361a96e62e417a28ea09d6c2266b)

## 后续分发准备

公开分发前，应按实际构建完成全部第三方清单核对。
GPL 组件需要相应源码及构建信息的合规交付方式。
静态 LGPL 组件需要相应源码与可重新链接的材料。
当前工作区保存 FFmpeg 固定源码与本机构建对象。
它们尚未整理为可供外部接收者使用的源码交付包。
