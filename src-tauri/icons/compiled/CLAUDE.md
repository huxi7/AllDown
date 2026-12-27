# compiled/
> L2 | 父级: ../CLAUDE.md

成员清单
Assets.car: Xcode actool 编译的原生分层资产，含三种外观。
AllDown.icns: Apple 生成的旧系统兼容图标，含七档尺寸。
icon-info.plist: Apple 生成的图标名称与兼容文件元数据。
manifest.json: 素材和产物 SHA-256，记录云端构建身份。

构建机为 GitHub macos-26，使用 Xcode 26.6。
本机打包先核对当前素材摘要，再安装原生资源。
素材变更后必须重新云端编译，禁止使用过期产物。

[PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
