#!/usr/bin/env python3
# [INPUT]: 接收隔离工作目录与应用内 FFmpeg 绝对路径。
# [OUTPUT]: 提供仅本机可访问的限速、429、断连与 Range 媒体测试源。
# [POS]: 队列受控验收基础设施，不访问真实课程或用户浏览器。
# [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

import argparse
import json
import re
import socket
import subprocess
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


class Fixture:
    def __init__(self, media):
        self.media = media
        self.hls = media.parent / "hls"
        self.lock = threading.Lock()
        self.active = {}
        self.maximum = {}
        self.requests = []
        self.rate_until = None
        self.disconnected = False

    def snapshot(self):
        with self.lock:
            return {
                "active": dict(self.active),
                "maximum": dict(self.maximum),
                "requests": list(self.requests),
                "disconnected": self.disconnected,
            }


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def do_HEAD(self):
        self.respond(False)

    def do_GET(self):
        self.respond(True)

    def respond(self, body):
        fixture = self.server.fixture
        if self.path == "/stats":
            data = json.dumps(fixture.snapshot()).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            if body:
                self.wfile.write(data)
            return
        hls_match = re.fullmatch(r"/hls/(good|missing)/(index\.m3u8|\d{3}\.ts)", self.path)
        if hls_match:
            scenario, name = hls_match.groups()
            missing = scenario == "missing" and name == "001.ts"
            with fixture.lock:
                fixture.requests.append({"path": self.path, "method": self.command, "range_start": 0, "time": time.time(), "status": 404 if missing else 200})
            if missing:
                self.send_response(404)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            path = fixture.hls / name
            if not path.exists():
                self.send_error(404)
                return
            data = path.read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", "application/vnd.apple.mpegurl" if name.endswith(".m3u8") else "video/mp2t")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            if body:
                try:
                    self.wfile.write(data)
                except (BrokenPipeError, ConnectionResetError):
                    pass
            return
        match = re.fullmatch(r"/(normal|pause|cancel|rate|disconnect|crash)/[a-z0-9]+\.mp4", self.path)
        if not match:
            self.send_error(404)
            return
        scenario = match.group(1)
        start = 0
        requested_range = self.headers.get("Range", "")
        if requested_range:
            range_match = re.match(r"bytes=(\d+)-", requested_range)
            if range_match:
                start = int(range_match.group(1))
        with fixture.lock:
            if scenario == "rate" and fixture.rate_until is None:
                fixture.rate_until = time.monotonic() + 2
            limited = scenario == "rate" and time.monotonic() < fixture.rate_until
            fixture.requests.append({"path": self.path, "method": self.command, "range_start": start, "time": time.time(), "status": 429 if limited else 206 if requested_range else 200})
        if limited:
            self.send_response(429)
            self.send_header("Retry-After", "2")
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        size = fixture.media.stat().st_size
        if start >= size:
            self.send_response(416)
            self.send_header("Content-Range", f"bytes */{size}")
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        self.send_response(206 if requested_range else 200)
        self.send_header("Content-Type", "video/mp4")
        self.send_header("Content-Length", str(size - start))
        self.send_header("Accept-Ranges", "bytes")
        if requested_range:
            self.send_header("Content-Range", f"bytes {start}-{size - 1}/{size}")
        self.end_headers()
        if not body:
            return
        speed = {"normal": 128, "pause": 192, "cancel": 64, "crash": 256}.get(scenario, 1024) * 1024
        with fixture.lock:
            fixture.active[scenario] = fixture.active.get(scenario, 0) + 1
            fixture.maximum[scenario] = max(fixture.maximum.get(scenario, 0), fixture.active[scenario])
        sent = 0
        try:
            with fixture.media.open("rb") as media:
                media.seek(start)
                while chunk := media.read(16384):
                    self.wfile.write(chunk)
                    self.wfile.flush()
                    sent += len(chunk)
                    with fixture.lock:
                        cut = scenario == "disconnect" and not fixture.disconnected and sent >= 524288
                        if cut:
                            fixture.disconnected = True
                    if cut:
                        self.connection.shutdown(socket.SHUT_RDWR)
                        self.connection.close()
                        return
                    time.sleep(len(chunk) / speed)
        except (BrokenPipeError, ConnectionResetError, OSError):
            pass
        finally:
            with fixture.lock:
                fixture.active[scenario] -= 1


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--ffmpeg", type=Path, required=True)
    args = parser.parse_args()
    args.root.mkdir(parents=True, exist_ok=True)
    media = args.root / "fixture.mp4"
    if not media.exists():
        encoders = subprocess.check_output([str(args.ffmpeg), "-hide_banner", "-encoders"], stderr=subprocess.DEVNULL, text=True)
        video_options = ["-c:v", "h264_videotoolbox", "-b:v", "800k"]
        if "libx264" in encoders:
            video_options = ["-c:v", "libx264", "-preset", "ultrafast", "-b:v", "800k", "-minrate", "800k", "-maxrate", "800k", "-bufsize", "1600k", "-x264-params", "nal-hrd=cbr:force-cfr=1"]
        subprocess.run([
            str(args.ffmpeg), "-nostdin", "-hide_banner", "-loglevel", "error", "-y",
            "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=24",
            "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=44100",
            "-t", "40", *video_options, "-pix_fmt", "yuv420p",
            "-c:a", "aac", "-b:a", "96k", "-movflags", "+faststart", str(media),
        ], check=True)
    hls = args.root / "hls"
    hls.mkdir(exist_ok=True)
    if not (hls / "index.m3u8").exists():
        subprocess.run([str(args.ffmpeg), "-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-i", str(media), "-map", "0", "-c", "copy", "-hls_time", "5", "-hls_list_size", "0", "-hls_segment_filename", str(hls / "%03d.ts"), str(hls / "index.m3u8")], check=True)
    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    server.daemon_threads = True
    server.fixture = Fixture(media)
    runtime = {"url": f"http://127.0.0.1:{server.server_port}", "bytes": media.stat().st_size}
    (args.root / "fixture-server.json").write_text(json.dumps(runtime), encoding="utf-8")
    print(json.dumps(runtime), flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
