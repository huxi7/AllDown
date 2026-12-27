# icons/
> L2 | 父级 ../CLAUDE.md

成员清单
- icon.png — 从 Apple 兼容图标导出的 PNG，供 Tauri 编译读取。
- icon.icns — Apple 生成的兼容图标，供旧系统使用。
- logo-preview.png — Apple ictool 渲染的浅色 1024 像素预览。
- logo-dark-preview.png — Apple ictool 渲染的深色 1024 像素预览。
- AllDown.icon/ — 背景与透明前景分层，官方渲染验证通过。
- compiled/ — GitHub Xcode 编译产物，本机装配前校验摘要。

npm run app 自动读取校验后的云端产物，无需本机 Xcode。
npm run app:native 使用本机 Xcode 重新编译后装配。

[PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
