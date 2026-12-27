// [INPUT]: 依赖受监督子进程入口与应用组合根。
// [OUTPUT]: 启动 AllDown 桌面程序或工具监督子进程。
// [POS]: 原生可执行入口，监督模式优先于图形运行时。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
fn main() {
    alldown_lib::engine::supervise::maybe_run();
    alldown_lib::run();
}
