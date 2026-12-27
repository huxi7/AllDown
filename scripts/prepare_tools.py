#!/usr/bin/env python3
# [INPUT]: 依赖 tools.lock.json、build_ffmpeg 与 build_media 的版本锁。
# [OUTPUT]: 生成独立下载工具、来源清单和许可原文。
# [POS]: 打包前依赖准备入口，工具只进入本项目资源目录。
# [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import tempfile
import zipfile
import shutil
from build_ffmpeg import build
from build_media import package_media

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / 'src-tauri/resources/tools'
LOCK = json.loads((ROOT / 'scripts/tools.lock.json').read_text())


def download(url, path):
    subprocess.run(['curl', '--fail', '--location', '--retry', '3', '--silent',
                    '--show-error', '--output', str(path), url], check=True)


def prepare(asset):
    destination = TARGET / asset['name']
    stamp = TARGET / (asset['name'] + '.source.json')
    if destination.exists() and stamp.exists():
        record = json.loads(stamp.read_text())
        if record.get('source_sha256') == asset['sha256'] and record.get('binary_sha256') == hashlib.sha256(destination.read_bytes()).hexdigest():
            print(asset['name'], 'verified cached binary', flush=True)
            return record
    with tempfile.TemporaryDirectory(prefix='alldown-tool-') as folder:
        archive = Path(folder) / 'download'
        cache = ROOT / '.references/tool-sources' / asset['url'].rsplit('/', 1)[-1]
        if cache.is_file() and hashlib.sha256(cache.read_bytes()).hexdigest() == asset['sha256']:
            shutil.copy2(cache, archive)
        else:
            download(asset['url'], archive)
        actual = hashlib.sha256(archive.read_bytes()).hexdigest()
        if actual != asset['sha256']:
            raise RuntimeError(asset['name'] + ' SHA-256 mismatch')
        staged = Path(folder) / asset['name']
        if asset.get('archive_member'):
            with zipfile.ZipFile(archive) as bundle:
                staged.write_bytes(bundle.read(asset['archive_member']))
        else:
            archive.rename(staged)
        staged.chmod(0o755)
        # macOS 本机签名允许嵌入资源独立执行，校验先于签名。
        subprocess.run(['codesign', '--force', '--sign', '-', str(staged)], check=True, capture_output=True)
        os.replace(staged, destination)
    license_path = TARGET / (asset['name'] + '.LICENSE')
    download(asset['license_url'], license_path)
    record = dict(asset, source_sha256=actual,
                  binary_sha256=hashlib.sha256(destination.read_bytes()).hexdigest())
    stamp.write_text(json.dumps(record, indent=2) + '\n')
    print(asset['name'], 'prepared', asset['version'], flush=True)
    return record


def main():
    if platform.system() != 'Darwin' or platform.machine() != 'arm64':
        raise SystemExit('当前工具锁定 Apple Silicon macOS。')
    TARGET.mkdir(parents=True, exist_ok=True)
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as executor:
        results = list(executor.map(prepare, LOCK['assets']))
    results.append(package_media(TARGET))
    results.extend(build(ROOT, TARGET, LOCK['ffmpeg_build']))
    (TARGET / 'manifest.json').write_text(json.dumps({'target': LOCK['target'], 'tools': results}, indent=2) + '\n')
    for asset in results:
        flag = '-version' if asset['name'].startswith('ff') else '--version'
        result = subprocess.run([str(TARGET / asset['name']), flag], check=True, capture_output=True, text=True)
        print(result.stdout.splitlines()[0])


if __name__ == '__main__':
    main()
