#!/usr/bin/env python3
# [INPUT]: 本机 FFmpeg、queue_fixture 的受控源和交付应用内的媒体工具。
# [OUTPUT]: test-results/quality 下保留每轮快照、源请求和逐轨验收报告。
# [POS]: 编译并运行 queue_verification，隔离队列与媒体，退出时释放测试源。
# [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
import json
import os
import shutil
import subprocess
import tempfile
import threading
from pathlib import Path

from package_app import DELIVERY, ROOT
from queue_fixture import create_server


CASES = {"concurrency", "pause_restart_resume", "cancel", "429_retry_after",
         "disconnect_resume", "forced_exit_recovery"}
EXPORTS = {
    "video": (".mp4", ["aac", "h264"]),
    "m4a": (".m4a", ["aac"]),
    "original": (".m4a", ["aac"]),
    "mp3": (".mp3", ["mp3"]),
}


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def build_example():
    output = subprocess.check_output([
        "cargo", "build", "--example", "queue_verification", "--message-format=json-render-diagnostics"
    ], cwd=ROOT / "src-tauri", text=True)
    for entry in map(json.loads, output.splitlines()):
        if entry.get("executable") and entry["target"]["name"] == "queue_verification":
            return entry["executable"]
    raise RuntimeError("Cargo 未返回验收程序路径")


def completed_file(task):
    require(task["state"] == "completed" and task["final_path"], f"任务未完成 {task['id']}")
    path = Path(task["final_path"])
    require(path.is_file() and path.stat().st_size == task["downloaded_bytes"] > 0, f"成品大小不符 {path}")
    return path


def verify_run(report):
    cases = report["cases"]
    require(report["passed"] is True and len(cases) == len(CASES)
            and {case["case"] for case in cases} == CASES, "队列场景不完整")
    for case in cases:
        name = case["case"]
        tasks = case["completed" if name == "429_retry_after" else "snapshot"]["tasks"]
        require(len(tasks) == (3 if name == "concurrency" else 1), f"任务数异常 {name}")
        if name == "cancel":
            require(tasks[0]["state"] == "cancelled" and not tasks[0]["final_path"], "取消后仍有成品")
        else:
            for task in tasks:
                completed_file(task)
    server = report["server"]
    require(server["disconnected"] and any(r["status"] == 429 for r in server["requests"]), "未触发断连与限流")
    resumed = {r["path"] for r in server["requests"]
               if r["method"] == "GET" and r["status"] == 206 and r["range_start"] > 0}
    for scenario in ("pause", "disconnect", "crash"):
        require(f"/{scenario}/a.mp4" in resumed, f"未观察到非零 Range 续传 {scenario}")


def verify_hls(report, tools, requests):
    tasks = report["good"]["tasks"]
    require(report["passed"] is True and Path(report["tools_directory"]) == tools, "HLS 工具或结果异常")
    require(len(tasks) == len(EXPORTS) == len({t["final_path"] for t in tasks}), "HLS 成品数异常")
    probes = {}
    for task in tasks:
        path = completed_file(task)
        spec = task["output"]
        kind = spec["audio_format"] if spec["mode"] == "audio" else spec["mode"]
        suffix, codecs = EXPORTS[kind]
        streams = json.loads(subprocess.check_output([
            tools / "ffprobe", "-v", "error", "-of", "json", "-show_entries",
            "stream=codec_name,duration", path]))["streams"]
        require(path.suffix == suffix and sorted(s["codec_name"] for s in streams) == codecs
                and all(abs(float(s["duration"]) - 40) < 1 for s in streams), f"HLS 轨道或时长异常 {kind}")
        probes[kind] = streams
    require(probes.keys() == EXPORTS.keys(), "HLS 缺少输出模式")
    rejected = report["missing_rejected"]
    require(any(r["path"] == "/hls/missing/001.ts" and r["status"] == 404 for r in requests)
            and rejected["state"] in ("failed", "retry_wait") and rejected["error"]
            and rejected["final_path"] is None, "未验证 HLS 缺片拒绝")
    return probes


def run(root, evidence, summary):
    tools = Path(summary["tools_directory"])
    ffmpeg = shutil.which("ffmpeg")
    require(ffmpeg, "需要本机 FFmpeg 合成测试素材")
    require(tools.is_dir(), "请先运行 npm run app 生成交付应用")
    binary = build_example()
    env = dict(os.environ, ALLDOWN_TEST_TOOL_DIR=str(tools), HOME=str(root), PATH="/usr/bin:/bin",
               NO_PROXY="127.0.0.1", no_proxy="127.0.0.1")
    with create_server(root / "source", ffmpeg) as server:
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            for mode in ("run", "hls"):
                subprocess.run([binary, mode, f"http://127.0.0.1:{server.server_port}", root / mode],
                               check=True, cwd=root, env=env)
                if mode == "run":
                    report = json.loads((root / mode / "verification.json").read_bytes())
                    verify_run(report)
                    summary["cases"] = sorted(CASES)
                else:
                    report = json.loads((root / mode / "hls-verification.json").read_bytes())
                    summary["streams"] = verify_hls(report, tools, server.fixture.snapshot()["requests"])
        finally:
            server.shutdown()
            thread.join()
            (evidence / "server.json").write_text(json.dumps(server.fixture.snapshot(), indent=2))
            for report in root.glob("*/*.json"):
                shutil.copyfile(report, evidence / report.name)


def main():
    base = ROOT / "test-results/quality"
    base.mkdir(parents=True, exist_ok=True)
    evidence = Path(tempfile.mkdtemp(prefix="queue-", dir=base))
    tools = os.environ.get("ALLDOWN_TEST_TOOL_DIR") or DELIVERY / "Contents/Resources/resources/tools"
    summary = {"passed": False, "tools_directory": str(Path(tools).resolve())}
    print(f"队列验收报告目录 {evidence}", flush=True)
    try:
        with tempfile.TemporaryDirectory(prefix="alldown-queue-") as workspace:
            run(Path(workspace).resolve(), evidence, summary)
        summary["passed"] = True
    except Exception as error:
        summary["error"] = str(error)
        raise
    finally:
        (evidence / "summary.json").write_text(json.dumps(summary, ensure_ascii=False, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
