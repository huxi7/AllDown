#!/usr/bin/env python3
# [INPUT]: 读取固定 FFmpeg 源码校验值与 LAME 静态库校验值。
# [OUTPUT]: 构建只链接系统动态库的 FFmpeg、ffprobe 与许可记录。
# [POS]: 本机工具准备步骤，编译依赖仅用于构建阶段。
# [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def build(root, target, spec):
    stamps = [target / f'{name}.source.json' for name in ('ffmpeg', 'ffprobe')]
    if all(path.exists() for path in stamps):
        records = [json.loads(path.read_text()) for path in stamps]
        if all(record.get('source_sha256') == spec['source_sha256'] and
               record.get('binary_sha256') == sha(target / record['name']) for record in records):
            print('FFmpeg verified cached build', flush=True)
            return records
    library = Path(spec['lame_static_path'])
    if not library.exists() or sha(library) != spec['lame_static_sha256']:
        raise RuntimeError('构建需要 tools.lock.json 指定的 LAME 3.100 arm64 静态库。')
    source_root = root / '.references/tool-sources'
    source_root.mkdir(parents=True, exist_ok=True)
    archive = source_root / f"ffmpeg-n{spec['version']}.tar.gz"
    if not archive.exists():
        subprocess.run(['curl', '--fail', '--location', '--retry', '3', '--silent', '--show-error',
                        '--output', str(archive), spec['source_url']], check=True)
    if sha(archive) != spec['source_sha256']:
        raise RuntimeError('FFmpeg 源码 SHA-256 不匹配。')
    source = source_root / f"FFmpeg-n{spec['version']}"
    if not source.exists():
        with tarfile.open(archive) as bundle:
            for member in bundle.getmembers():
                extracted = (source_root / member.name).resolve()
                if source_root.resolve() not in extracted.parents or member.issym() or member.islnk():
                    raise RuntimeError('源码归档包含不受支持的路径。')
            bundle.extractall(source_root)
    work = root / 'build/ffmpeg'
    work.mkdir(parents=True, exist_ok=True)
    static = work / 'static'
    static.mkdir(exist_ok=True)
    shutil.copy2(library, static / library.name)
    flags = [str(source / 'configure'), '--disable-shared', '--enable-static', '--disable-debug',
             '--disable-doc', '--disable-ffplay', '--disable-autodetect', '--enable-videotoolbox',
             '--enable-audiotoolbox', '--enable-libmp3lame',
             '--extra-cflags=-I' + spec['lame_include'], '--extra-ldflags=-L' + str(static)]
    with (root / 'build/ffmpeg-build.log').open('w') as log:
        print('Building FFmpeg from verified source', flush=True)
        subprocess.run(flags, cwd=work, check=True, stdout=log, stderr=subprocess.STDOUT)
        subprocess.run(['make', '-j', str(min(os.cpu_count() or 4, 8)), 'ffmpeg', 'ffprobe'],
                       cwd=work, check=True, stdout=log, stderr=subprocess.STDOUT)
    records = []
    for name in ('ffmpeg', 'ffprobe'):
        destination = target / name
        shutil.copy2(work / name, destination)
        subprocess.run(['strip', str(destination)], check=True)
        subprocess.run(['codesign', '--force', '--sign', '-', str(destination)], check=True, capture_output=True)
        dependencies = subprocess.check_output(['otool', '-L', str(destination)], text=True)
        if '/opt/homebrew/' in dependencies:
            raise RuntimeError('FFmpeg 仍依赖 Homebrew 动态库。')
        shutil.copy2(source / 'COPYING.LGPLv2.1', target / f'{name}.LICENSE')
        record = dict(spec, name=name, binary_sha256=sha(destination), configure=flags[1:])
        (target / f'{name}.source.json').write_text(json.dumps(record, indent=2) + '\n')
        records.append(record)
    shutil.copy2(source / 'LICENSE.md', target / 'FFmpeg-LICENSE.md')
    print('FFmpeg and ffprobe built', spec['version'], flush=True)
    return records
