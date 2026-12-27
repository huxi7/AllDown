// [INPUT]: 依赖 tauri-build 读取应用配置。
// [OUTPUT]: 生成桌面资源与编译期权限元数据。
// [POS]: Cargo 构建入口，与 tauri.conf.json 协作。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
fn main() {
    tauri_build::build()
}
