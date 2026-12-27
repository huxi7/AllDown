#!/usr/bin/env python3
# [INPUT]: 读取固定仓库地址和提交编号。
# [OUTPUT]: 在.references恢复可复核的第三方源码。
# [POS]: 源码审查复现入口，第三方原件保持独立。
# [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
from pathlib import Path
import subprocess
from concurrent.futures import ThreadPoolExecutor

ROOT = Path(__file__).resolve().parents[1] / '.references'
MEDIA_REFERENCE = ('link-downloader', 'MoyerZhang-Claude/link-downloader', 'a5bdd54ce74774f7bcad5afd86db3117f0cf4d49')
REFERENCES = [
    MEDIA_REFERENCE,
    ('clearner1', 'Clearner1/xiaoetong-video-downloader', '800a9507a753a4b3d241c2c944eafaf59ebd022a'),
    ('code-eat-rabbit', 'Code-Eat-Rabbit/XET-Video-Downloader', '1ce240beae6c3266e9301044698035c25a364551'),
    ('opencli', 'jackwener/OpenCLI', '36bbbd7f60bd361a96e62e417a28ea09d6c2266b'),
]


def fetch(entry):
    name, repo, commit = entry
    path = ROOT / name
    if not path.exists():
        subprocess.run(['git', 'init', str(path)], check=True, capture_output=True)
        subprocess.run(['git', '-C', str(path), 'remote', 'add', 'origin', 'https://github.com/' + repo + '.git'], check=True)
        subprocess.run(['git', '-C', str(path), 'fetch', '--depth', '1', 'origin', commit], check=True)
        subprocess.run(['git', '-C', str(path), 'checkout', '--detach', commit], check=True)
    actual = subprocess.check_output(['git', '-C', str(path), 'rev-parse', 'HEAD'], text=True).strip()
    if actual != commit:
        raise RuntimeError(name + ' 的当前版本不同，请保留现场后单独核查。')
    print(name, actual)


if __name__ == '__main__':
    ROOT.mkdir(exist_ok=True)
    with ThreadPoolExecutor(max_workers=3) as pool:
        list(pool.map(fetch, REFERENCES))
