# [INPUT]: yt-dlp 命令行，或 Rust 监督管道中的单个站点请求。
# [OUTPUT]: 返回站点目录、公开预览与临时下载描述。
# [POS]: 打包工具唯一入口，将私密请求与通用下载命令隔离。
# [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
import json
import sys


def dispatch():
    import sites
    import telegram_media
    import yt_dlp.plugins
    yt_dlp.plugins.plugin_dirs.value = []
    if sys.argv[1] == '--alldown-check':
        from app import extractors
        for name in ('bilibili', 'instagram', 'twitter', 'tiktok_web', 'tiktok_app'):
            extractors.check_patch(name)
        return
    try:
        request = json.load(sys.stdin.buffer)
        adapter = telegram_media if request.pop('provider') == 'telegram' else sites
        result = json.dumps(adapter.run(request), allow_nan=False, ensure_ascii=False)
    except Exception:
        # 不回传第三方异常，异常字符串可携带会话或签名链接。
        result = json.dumps({'error': 'adapter_failed', 'message': '站点解析异常，请检查链接或更新工具。'})
    print(result, flush=True)


if __name__ == '__main__':
    if sys.argv[1:] in (['--alldown-media'], ['--alldown-check']):
        dispatch()
    else:
        import yt_dlp
        yt_dlp.main()
