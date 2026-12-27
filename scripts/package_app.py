#!/usr/bin/env python3
# [INPUT]: 依赖媒体工具指纹、Tauri 配置、分层图标与签名校验。
# [OUTPUT]: 构建并保留 build/AllDown.app 唯一交付包。
# [POS]: 应用打包入口。搬移构建产物，避免重复应用被索引。
# [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

import plistlib
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from build_media import ensure_media
from native_icon import CACHED, compile_icon, install_icon, validate_compiled


ROOT = Path(__file__).resolve().parent.parent
GENERATED = ROOT / "src-tauri/target/release/bundle/macos/AllDown.app"
DELIVERY = ROOT / "build/AllDown.app"
STAGING = ROOT / "build/.package-staging.noindex"


def verify_bundle(path):
    if path.is_symlink():
        raise RuntimeError(f"应用路径不能是符号链接：{path}")
    info = plistlib.loads((path / "Contents/Info.plist").read_bytes())
    if info.get("CFBundleIdentifier") != "local.alldown.app":
        raise RuntimeError(f"应用身份不匹配：{path}")


def package(compiled_icon=None):
    ensure_media(ROOT / 'src-tauri/resources/tools')
    if DELIVERY.parent.is_symlink() or STAGING.exists():
        raise RuntimeError("交付目录状态异常，请检查 build 目录")
    if DELIVERY.exists():
        verify_bundle(DELIVERY)
    subprocess.run(
        ["npm", "exec", "--", "tauri", "build", "--bundles", "app"],
        cwd=ROOT,
        check=True,
    )
    verify_bundle(GENERATED)
    subprocess.run([GENERATED / 'Contents/Resources/resources/tools/yt-dlp', '--alldown-check'], check=True)
    if compiled_icon is not None:
        install_icon(GENERATED, compiled_icon)
        subprocess.run(["codesign", "--force", "--deep", "--sign", "-", str(GENERATED)], check=True)
    subprocess.run(
        ["codesign", "--verify", "--deep", "--strict", str(GENERATED)],
        check=True,
    )
    DELIVERY.parent.mkdir(exist_ok=True)
    STAGING.mkdir()
    previous = STAGING / "AllDown.app"
    try:
        if DELIVERY.exists():
            DELIVERY.rename(previous)
        try:
            GENERATED.rename(DELIVERY)
        except OSError:
            if previous.exists():
                previous.rename(DELIVERY)
            raise
        if previous.exists():
            shutil.rmtree(previous)
    finally:
        if not any(STAGING.iterdir()):
            STAGING.rmdir()
    print(f"唯一交付应用：{DELIVERY}")


def main():
    if sys.argv[1:] == ["--native-icon"]:
        with tempfile.TemporaryDirectory(prefix="alldown-native-icon-") as temporary:
            output = Path(temporary) / "compiled"
            compile_icon(output)
            package(output)
    elif not sys.argv[1:]:
        if CACHED.exists():
            validate_compiled(CACHED)
            package(CACHED)
        else:
            package()
    else:
        raise RuntimeError("只支持 --native-icon 参数")


if __name__ == "__main__":
    main()
