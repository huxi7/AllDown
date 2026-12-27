#!/usr/bin/env python3
# [INPUT]: 依赖 AllDown.icon、云端产物或 Xcode actool。
# [OUTPUT]: 编译和校验 Assets.car 与兼容 ICNS，装配目标应用。
# [POS]: 原生图标打包边界。编译失败不替换现有交付包。
# [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

import argparse
import hashlib
import json
import os
import plistlib
import shutil
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOCUMENT = ROOT / "src-tauri/icons/AllDown.icon"
CACHED = ROOT / "src-tauri/icons/compiled"


def source_hashes():
    document = json.loads((DOCUMENT / "icon.json").read_text())
    files = [DOCUMENT / "icon.json"]
    files.extend(DOCUMENT / "Assets" / layer["image-name"]
                 for group in document["groups"] for layer in group["layers"])
    return {str(path.relative_to(DOCUMENT)): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in sorted(set(files))}


def validate_compiled(directory):
    manifest = json.loads((directory / "manifest.json").read_text())
    if manifest.get("sources") != source_hashes():
        raise RuntimeError("已编译图标与当前素材不匹配，请重新执行云端编译")
    for name in ["Assets.car", "AllDown.icns", "icon-info.plist"]:
        path = directory / name
        if hashlib.sha256(path.read_bytes()).hexdigest() != manifest["outputs"].get(name):
            raise RuntimeError(f"图标产物校验失败：{name}")


def tool_environment():
    environment = os.environ.copy()
    candidates = []
    for app in Path("/Applications").glob("Xcode*.app"):
        try:
            info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
            version = tuple(int(part) for part in info["CFBundleShortVersionString"].split("."))
        except (OSError, ValueError, KeyError, plistlib.InvalidFileException):
            continue
        if version[0] >= 26:
            candidates.append((version, app))
    if "DEVELOPER_DIR" not in environment and candidates:
        environment["DEVELOPER_DIR"] = str(max(candidates)[1] / "Contents/Developer")
    result = subprocess.run(
        ["xcrun", "--find", "actool"], env=environment, capture_output=True, text=True,
    )
    if result.returncode != 0:
        raise RuntimeError(
            "缺少 actool。安装 Xcode 26+ 后执行 npm run app:native；"
            "无需打开 Xcode，也不修改全局 xcode-select。Command Line Tools 不包含 actool。"
        )
    tool = result.stdout.strip()
    version = subprocess.run(
        [tool, "--version"], env=environment,
        capture_output=True,
    )
    if version.returncode != 0:
        raise RuntimeError(f"actool 版本检测失败：{version.stderr.decode(errors='replace')}")
    info = plistlib.loads(version.stdout)["com.apple.actool.version"]
    if int(info["short-bundle-version"].split(".")[0]) < 26:
        raise RuntimeError("原生分层图标需要 Xcode 26+ 的 actool")
    return tool, environment


def validate_document():
    document = json.loads((DOCUMENT / "icon.json").read_text())
    for group in document["groups"]:
        for layer in group["layers"]:
            asset = (DOCUMENT / "Assets" / layer["image-name"]).resolve()
            if not asset.is_relative_to(DOCUMENT.resolve()) or not asset.is_file():
                raise RuntimeError("分层图标素材路径无效")


def compile_icon(destination):
    tool, environment = tool_environment()
    validate_document()
    destination.mkdir(parents=True, exist_ok=False)
    subprocess.run([
        tool, str(DOCUMENT), "--compile", str(destination),
        "--output-format", "human-readable-text", "--notices", "--warnings",
        "--output-partial-info-plist", str(destination / "icon-info.plist"),
        "--app-icon", "AllDown", "--include-all-app-icons",
        "--enable-on-demand-resources", "NO", "--development-region", "en",
        "--target-device", "mac", "--minimum-deployment-target", "26.0",
        "--platform", "macosx",
    ], env=environment, check=True)
    for name in ["Assets.car", "AllDown.icns", "icon-info.plist"]:
        if not (destination / name).is_file() or (destination / name).stat().st_size == 0:
            raise RuntimeError(f"原生图标编译缺少产物：{name}")
    manifest = {
        "sources": source_hashes(),
        "outputs": {name: hashlib.sha256((destination / name).read_bytes()).hexdigest()
                    for name in ["Assets.car", "AllDown.icns", "icon-info.plist"]},
        "github_repository": environment.get("GITHUB_REPOSITORY"),
        "github_run_id": environment.get("GITHUB_RUN_ID"),
        "github_commit": environment.get("GITHUB_SHA"),
    }
    (destination / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")


def install_icon(app, compiled):
    validate_compiled(compiled)
    info_path = app / "Contents/Info.plist"
    info = plistlib.loads(info_path.read_bytes())
    if info.get("CFBundleIdentifier") != "local.alldown.app":
        raise RuntimeError("拒绝写入 AllDown 以外的应用包")
    generated = plistlib.loads((compiled / "icon-info.plist").read_bytes())
    icon_info = {key: value for key, value in generated.items() if key.startswith("CFBundleIcon")}
    if icon_info.get("CFBundleIconName") != "AllDown":
        raise RuntimeError("actool 图标元数据缺少 AllDown 原生图标名称")
    resources = app / "Contents/Resources"
    shutil.copy2(compiled / "Assets.car", resources / "Assets.car")
    shutil.copy2(compiled / "AllDown.icns", resources / "AllDown.icns")
    for key in list(info):
        if key.startswith("CFBundleIcon"):
            del info[key]
    info.update(icon_info)
    info_path.write_bytes(plistlib.dumps(info))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="校验或编译 AllDown 原生分层图标")
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--output", type=Path)
    arguments = parser.parse_args()
    try:
        validate_document()
        if arguments.check:
            print(f"原生编译器：{tool_environment()[0]}")
        elif arguments.output:
            compile_icon(arguments.output.resolve())
            print(f"原生分层图标已编译：{arguments.output}")
        else:
            with tempfile.TemporaryDirectory(prefix="alldown-native-icon-") as temporary:
                output = Path(temporary) / "compiled"
                compile_icon(output)
                print("原生分层图标编译通过")
    except (RuntimeError, subprocess.SubprocessError, OSError, ValueError, KeyError) as error:
        parser.exit(1, f"{error}\n")
