# [INPUT]: 固定 Git 对象、带散列的 Python 依赖与 media/ 适配器。
# [OUTPUT]: 准备隔离测试环境，生成 yt-dlp 目录版及许可清单。
# [POS]: prepare_tools 的站点工具构建步骤，按白名单提取上游模块。
# [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

from fetch_references import ROOT, MEDIA_REFERENCE, fetch

SOURCES = Path(__file__).parent.resolve() / 'media'
STAGE = ROOT / 'media-code'
PYTHON = ROOT / 'media-env/bin/python'
MODULES = ('__init__ extractors song_tags fsutil explain help_guide login_check pixiv '
           'pixiv_lists pixiv_novel douyin_posts collection bili_lists').split()
# 移除 Windows 应用初始化依赖。站点适配器注入 AllDown 会话。
REMOVE = {
    'collection': 'from . import bilibili\n',
    'bili_lists': 'from . import bilibili, fastdl\n',
    'pixiv': '    from . import core\n    core.yt()\n',
}


def prepare():
    ROOT.mkdir(exist_ok=True)
    fetch(MEDIA_REFERENCE)
    checkout = ROOT / MEDIA_REFERENCE[0]
    app = STAGE / 'app'
    if app.exists():
        shutil.rmtree(app)
    app.mkdir(parents=True)
    for module in MODULES:
        source = subprocess.check_output(['git', '-C', checkout, 'show',
                                          f'{MEDIA_REFERENCE[2]}:app/{module}.py']).decode()
        if module in REMOVE:
            if source.count(REMOVE[module]) != 1:
                raise RuntimeError(f'{module} 上游依赖需要重新核对')
            source = source.replace(REMOVE[module], '')
        (app / f'{module}.py').write_text(source)
    if not PYTHON.exists():
        subprocess.run(['uv', 'venv', '--python', '3.12.13', PYTHON.parents[1]], check=True)
    subprocess.run(['uv', 'pip', 'sync', '--python', PYTHON, '--require-hashes',
                    SOURCES / 'requirements.txt'], check=True)


def source_key():
    digest = hashlib.sha256(MEDIA_REFERENCE[2].encode())
    for path in [Path(__file__), SOURCES / 'requirements.txt', *sorted(SOURCES.glob('*.py'))]:
        if not path.name.startswith('test_'):
            digest.update(path.name.encode())
            digest.update(path.read_bytes())
    return digest.hexdigest()


def ensure_media(target):
    stamp = target / 'yt-dlp.source.json'
    if stamp.exists():
        record = json.loads(stamp.read_text())
        if record.get('source_key') == source_key() and (target / 'yt-dlp').is_file():
            if hashlib.sha256((target / 'yt-dlp').read_bytes()).hexdigest() == record['binary_sha256']:
                subprocess.run([target / 'yt-dlp', '--alldown-check'], check=True)
                return
    subprocess.run(['python3', SOURCES.parent / 'prepare_tools.py'], check=True)


def package_media(target):
    prepare()
    with tempfile.TemporaryDirectory(prefix='alldown-media-') as temp:
        subprocess.run([PYTHON, '-m', 'PyInstaller', '--log-level', 'WARN',
                        '--name', 'yt-dlp', '--onedir', '--paths', STAGE,
                        '--collect-submodules', 'yt_dlp.extractor',
                        '--collect-submodules', 'app',
                        SOURCES / 'entry.py'], cwd=temp, check=True)
        folder = Path(temp) / 'dist/yt-dlp'
        binary = folder / 'yt-dlp'
        version = subprocess.check_output([binary, '--version'], text=True).strip()
        subprocess.run([binary, '--alldown-check'], check=True)
        internal = folder / '_internal'
        licenses = internal / 'licenses'
        licenses.mkdir()
        for info in (PYTHON.parents[1] / 'lib/python3.12/site-packages').glob('*.dist-info'):
            for path in info.rglob('*'):
                if path.is_file() and ('licenses' in path.parts or path.name.lower().startswith(('license', 'copying', 'notice'))):
                    dest = licenses / info.name / path.relative_to(info)
                    dest.parent.mkdir(exist_ok=True, parents=True)
                    shutil.copyfile(path, dest)
        shutil.copyfile(next(licenses.glob('yt_dlp-*.dist-info/licenses/LICENSE')), target / 'yt-dlp.LICENSE')
        if (target / '_internal').exists():
            shutil.rmtree(target / '_internal')
        shutil.copytree(internal, target / '_internal')
        shutil.copy2(binary, target / 'yt-dlp')
        record = dict(name='yt-dlp', source_key=source_key(), version=version, reference=MEDIA_REFERENCE[2],
                      binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                      requirements_sha256=hashlib.sha256((SOURCES / 'requirements.txt').read_bytes()).hexdigest())
        (target / 'yt-dlp.source.json').write_text(json.dumps(record, indent=2) + '\n')
        return record


if __name__ == '__main__':
    prepare()
    subprocess.run([PYTHON, '-m', 'unittest', 'discover', '-s', SOURCES], cwd=STAGE, check=True)
