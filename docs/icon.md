# AllDown 图标方案

## 方向与产物

使用 Codex 内置 ImageGen，工具未返回底层模型名称。
珍珠白底板、石墨下载箭头与银色托盘形成清楚层次。
图标不包含品牌文字。小尺寸以下载轮廓识别。
生成模型返回透明 PNG，尺寸为 1254×1254。
logo-preview.png 与 logo-dark-preview.png 为官方渲染结果。
AllDown.icon 保存背景渐变与透明前景两个独立层。
原始 PNG 保留模型输出，不以代码重绘生成内容。

## 当前状态

icon.png 与 icon.icns 已替换为 Apple 生成的兼容图标。
Icon Composer 1.2 下载自 Apple 官方资源地址。
下载 SHA-256 与公开软件清单一致。
用户明确同意首次许可，已通过官方对话框接受。
官方 ictool 已验证文档并导出浅色、深色与 32 像素图标。
GitHub macos-26 构建机的 Xcode 26.6 已完成 actool 编译。
Assets.car 包含三组原生 IconImageStack 与 IconGroup。
直接生成的完整 PNG 曾有杂边，现由官方渲染器生成外轮廓。
透明前景不重绘，背景材质与外轮廓交给 Apple 工具。
新建下载与设置共用的图标位于 src/assets/，显示尺寸为 48 点。
96 像素素材由浅深色官方预览缩放，不重绘外轮廓。

## 编译与应用

OpenSidian 通过 Xcode 26+ 的 actool 编译 .icon。
其 GitHub macOS 流水线提供 Xcode，不依赖本机 CLT。
Command Line Tools 不包含 actool，xcrun 只负责定位它。
本机重新编译图标需要 Xcode，使用云端产物打包无需 Xcode。
scripts/native_icon.py 已提供编译与应用包装配入口。
脚本只用进程级 DEVELOPER_DIR，不修改全局工具选择。
编译失败先退出，不替换现有交付包。
编译产物必须含 Assets.car、AllDown.icns 与图标元数据。
装配后重新签名，再执行原有严格签名校验。
scripts/icon_workflow.yml 是独立私有图标仓库的构建模板。
仓库只上传图标与编译脚本，不含应用业务数据。
compiled/manifest.json 记录源码与产物 SHA-256。
本机装配先拒绝源码不一致和损坏产物。
隔离应用装配和产物篡改拒绝验证通过。
本轮不启动应用，Dock 实际观感由用户验收。

```sh
npm run app
```

仅当本机重新编译分层素材时使用 npm run app:native。

云端构建：[成功运行](https://github.com/huxi7/alldown-icon-build/actions/runs/42218953723)。
云端提交：b5a621edb794b7ffcba72990b083ff000f5efa50。

## 提示词

前景生成使用以下完整提示词。

```text
Use case: logo-brand. Asset type: production macOS application icon foreground artwork, for a lightweight refined desktop downloader called AllDown. Generate one finished icon foreground on genuine transparent alpha, square 1024x1024 canvas. The subject is a bold perfectly centered downward arrow hovering just above a separate low U-shaped receiving tray. Strong instantly legible download silhouette at 32px, compact symmetric proportions, generous negative space. Front-facing orthographic composition, no perspective tilt. Arrow is a single sculpted smooth graphite-black and smoke-silver glass piece with very subtle translucent edges and polished pearl highlights. Tray is satin silver metal with a gentle thick rounded rim, visually behind and below the arrow. Think exceptionally restrained Apple macOS Liquid Glass application icon artwork: calm tactile material, soft studio top-left illumination, very shallow extrusion, elegant continuous rounded corners, clear two-level depth, realistic but extremely clean. Foreground occupies about central 56 percent of the canvas width and 62 percent height, all within the middle safe area. All empty space including outside the subject must be genuinely transparent, no opaque background, no checkerboard baked into pixels, no surrounding squircle tile. Do not draw app-name text, letters, logos from another company, blue color, neon, rainbow, sparkles, extra arrows, clouds, document pages, decorative badges, large cast shadows or scene mockup. Deliver a single finished foreground artwork, not a grid or choices.
```

完整方案合成使用以下提示词。

```text
Use case: compositing. Asset type: final flattened macOS app icon for AllDown, square production icon. Edit the supplied transparent download-symbol image. Preserve the exact centered graphite downward arrow and silver receiving tray silhouette and material identity. Set this symbol, resized as necessary, at comfortable safe-area scale in front of one pearl-white and very pale cool-gray smooth rounded-square icon tile. The tile is front facing, with subtle frosted-glass translucency, a thin soft silver bevel, quiet depth, a faint top-left glow and shallow contact shadow under the floating symbol. The arrow and tray should be two foreground levels and the tile a third background level. Keep the center mark crisp and legible at 32px. The entire rounded-square tile occupies about 82% of the square canvas width and height and is centered, leaving standard macOS icon margin. The download artwork occupies about 53% of the tile width and 62% of tile height. Overall aesthetic is an elegant restrained Apple macOS Liquid Glass icon: soft white and graphite, sculptural but light, clean and calm, strong silhouette, not photorealism of an object sitting in a room. Everything outside the tile must be genuine transparent alpha. No scene backdrop, no white square canvas, no text, no app name, no blue, no color badges, no glow effects, no tiny secondary shapes, no mockup grid. Return one finished centered app icon suitable for ICNS export.
```

边缘修整使用以下提示词。该次输出仍有杂边。

```text
Precise image edit for a production application icon. Preserve the existing pearl-white rounded-square icon tile, centered graphite download arrow and silver tray, their sizes, spacing, colors and soft materials. Change ONLY the exterior cutout and edge cleanliness. Remove every stray white speck, patch, broken fringe and fragment outside the tile. The tile silhouette must have one perfectly smooth continuous rounded-square boundary. All pixels outside this single silhouette must be fully transparent alpha, with at most a very short soft natural shadow close to its boundary. No extra bright debris, no fuzzy halo, no irregular white shapes or particles. Preserve a clean antialiased edge. Keep all artwork inside the tile unchanged. This is the final shipping macOS icon, so the transparent cutout must be immaculate, especially against a dark Dock background. Return square artwork with genuine transparency and no text.
```

## 来源

- [Apple Icon Composer](https://developer.apple.com/icon-composer/)
- [Apple 官方下载](https://devimages-cdn.apple.com/design/resources/download/Icon-Composer-1.2.dmg)

[PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
