// [INPUT]: 接收主程序的专用启动参数，以及父进程标准输入上的分帧载荷与生命期管道。
// [OUTPUT]: 提供 maybe_run 与 frame；转交内存载荷到工具标准输入，父进程消失时停止工具进程组。
// [POS]: 工具进程的生命期边界。应用与验收入口均先调用它。process.rs 是唯一的帧写入方。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    time::Duration,
};

// ============================================================
//  标准输入协议
//  父进程先写 8 字节大端长度，再写载荷，随后保持管道打开。
//  长度为 0 表示工具标准输入为空。管道 EOF 表示父进程退出。
// ============================================================
const FRAME_LIMIT: u64 = 64 * 1024 * 1024;

pub fn frame(payload: Option<&[u8]>) -> Vec<u8> {
    let payload = payload.unwrap_or_default();
    let mut frame = Vec::with_capacity(8 + payload.len());
    frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    frame.extend_from_slice(payload);
    frame
}
fn read_frame(reader: &mut impl Read) -> Option<Vec<u8>> {
    let mut header = [0u8; 8];
    reader.read_exact(&mut header).ok()?;
    let length = u64::from_be_bytes(header);
    if length > FRAME_LIMIT {
        return None;
    }
    let mut payload = vec![0u8; length as usize];
    reader.read_exact(&mut payload).ok()?;
    Some(payload)
}

pub fn maybe_run() {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--alldown-supervise")) {
        return;
    }
    let Some(program) = args.next() else {
        std::process::exit(126)
    };
    // 父进程在载荷送达前退出时不启动工具。
    let Some(payload) = read_frame(&mut std::io::stdin()) else {
        std::process::exit(126)
    };
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(if payload.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(_) => std::process::exit(126),
    };
    if let Some(mut input) = child.stdin.take() {
        // 工具提前退出时写入返回 EPIPE，直接放弃剩余载荷。
        std::thread::spawn(move || {
            let _ = input.write_all(&payload);
        });
    }
    let pid = child.id();
    std::thread::spawn(move || {
        let mut buffer = [0u8; 64];
        while matches!(std::io::stdin().read(&mut buffer), Ok(count) if count > 0) {}
        #[cfg(unix)]
        unsafe {
            libc::kill(-(pid as i32), libc::SIGTERM);
            std::thread::sleep(Duration::from_millis(750));
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
        #[cfg(not(unix))]
        {
            let _ = Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .status();
        }
    });
    let code = child
        .wait()
        .ok()
        .and_then(|status| status.code())
        .unwrap_or(1);
    // 主工具先退出时仍须终止同组后代，避免中断延迟强杀线程。
    #[cfg(unix)]
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_round_trips_and_rejects_truncation() {
        let encoded = frame(Some(b"{\"id\":1}"));
        assert_eq!(read_frame(&mut encoded.as_slice()).unwrap(), b"{\"id\":1}");
        assert!(read_frame(&mut frame(None).as_slice()).unwrap().is_empty());
        assert!(read_frame(&mut &encoded[..encoded.len() - 1]).is_none());
        assert!(read_frame(&mut (FRAME_LIMIT + 1).to_be_bytes().as_slice()).is_none());
    }
}
