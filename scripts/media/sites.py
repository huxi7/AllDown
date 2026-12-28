# [INPUT]: 依赖 yt-dlp 的 X 与微博提取器、link-downloader 和 sites_collections。
# [OUTPUT]: run 区分目录、待解析作品与媒体，执行时按作品身份返回单项下载描述。
# [POS]: 站点适配入口。目录与执行共用选轨，单视频目录附带 B 站受限画质。
# [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

import hashlib
import logging
import re
from http.cookiejar import Cookie
from urllib.parse import urlsplit

from yt_dlp import YoutubeDL
from yt_dlp.extractor.twitter import TwitterIE
from yt_dlp.extractor.weibo import WeiboIE
from yt_dlp.networking.exceptions import RequestError
from yt_dlp.utils import DownloadError, ExtractorError

from app import bili_lists, extractors, pixiv
import sites_collections


LIMIT = 1000
POST_EXTRACTORS = {'BilibiliOpus', 'Instagram', 'KuaishouShare', 'TikTok', 'TikTokPhoto',
                   'Twitter', 'Weibo', 'WeiboPost', 'WeixinChannels', 'XiaoHongShuNote'}
ESTIMATE_FIELDS = ('height', 'vcodec', 'acodec', 'filesize', 'filesize_approx', 'tbr', 'abr')
LOGGER = logging.getLogger('alldown.sites')
LOGGER.propagate = False
LOGGER.addHandler(logging.NullHandler())


class SiteLog(logging.LoggerAdapter):
    """yt-dlp 将 B 站受限画质写入 to_screen。每次请求只留最后一次报告的档位名。"""

    def __init__(self):
        super().__init__(LOGGER)
        self.locked_formats = []

    def debug(self, msg, *args, **kwargs):
        match = re.match(r'\[BiliBili(?:Bangumi)?\] Format\(s\) (.+?) are missing; '
                         r'you have to become a premium member to download them\.', str(msg))
        if match:
            labels = (value.strip() for value in match[1].split(','))
            self.locked_formats = list(dict.fromkeys(label for label in labels if 0 < len(label) <= 64))


def _error(code, message, retryable=False):
    return dict(error=code, message=message, retryable=retryable)


class DouyinUserIE(extractors.DouyinUserIE):
    """分享短链首次落到主页时返回可导航的规范地址。"""

    def _real_extract(self, url):
        target = self.canonical(url)
        return self.playlist_result([self.url_result(target, DouyinUserIE, self._match_id(url), '查看作者作品')],
                                    self._match_id(url), '抖音主页')


class DouyinShareIE(extractors.DouyinShareIE):
    def _lives(self, aweme_id):
        page = self._download_webpage(f'https://www.douyin.com/note/{aweme_id}', aweme_id,
                                      headers={'User-Agent': extractors.DESKTOP_UA}, fatal=False)
        return extractors.douyin_lives(page)


class WeiboPostIE(WeiboIE):
    """同一份微博详情同时提供图片和视频，保留混排帖中的两种资源。"""

    def _real_extract(self, url):
        key = self._match_id(url)
        data = self._weibo_download_json('https://weibo.com/ajax/statuses/show', key, query={'id': key})
        mixed = (data.get('mix_media_info') or {}).get('items') or []
        if mixed:
            # 空轨道会让 yt-dlp 中断整个播放列表，先隔离失效片段。
            videos = [v for v in self._entries(mixed) if v.get('id') and v.get('formats')]
            pictures = [m['data'] for m in mixed if isinstance(m, dict)
                        and m.get('type') == 'pic' and isinstance(m.get('data'), dict)]
        else:
            video = self._parse_video_info(data)
            videos = [video] if video['formats'] else []
            pictures = list((data.get('pic_infos') or {}).values())
        images = []
        for pic in pictures:
            urls = [(pic.get(k) or {}).get('url') for k in ('largest', 'original', 'large', 'bmiddle')]
            urls = list(dict.fromkeys(u for u in urls if _web(u)))
            if urls:
                images.append(dict(url=urls[0], alt_urls=urls[1:], http_headers={'Referer': 'https://weibo.com/'}))
        title = ' '.join((data.get('text_raw') or '').split())[:100] or f'微博 {key}'
        incomplete = len(videos) + len(images) < len(mixed)
        for video in videos:
            video['title'] = video.get('title') or title
        if images:
            fields = dict(id=str(data.get('idstr') or data.get('id') or key), title=title,
                          description=data.get('text_raw'), webpage_url=url)
            videos.append(extractors.gallery_info(fields, images))
        if not videos:
            raise ExtractorError('微博没有返回可用图片或视频', expected=True)
        result = videos[0] if len(videos) == 1 else self.playlist_result(videos, key, title)
        if incomplete:
            result['alldown_missing_media'] = True
        return result


def _register(ydl):
    # 注册提取阶段的扩展。格式下载、重试、校验仍由 Rust 引擎控制。
    for patch in (extractors._patch_bilibili, extractors._patch_twitter, extractors._patch_instagram):
        patch()
    for name in ('tiktok_web', 'tiktok_app'):
        extractors._patch_tiktok(extractors.PATCHES[name][0][2])
    for cls in (DouyinShareIE, DouyinUserIE, extractors.DouyinMixIE, extractors.KuaishouShareIE,
                extractors.XiaoHongShuNoteIE, extractors.BilibiliShareIE, extractors.BilibiliOpusIE,
                extractors.WeixinChannelsIE, extractors._tiktok_photo_ie(), WeiboPostIE):
        ydl.add_info_extractor(cls())
    ydl.add_default_info_extractors()


def _options(request):
    # X 的 /video/N 在目录中展开同帖视频。刷新时保留相同范围，再按资源编号取回所选片段。
    single = request['action'] == 'resolve' and not TwitterIE.suitable(request['url'])
    settings = dict(quiet=True, no_warnings=True, logger=SiteLog(), cachedir=False, socket_timeout=20,
                    playlistend=LIMIT + 1, extract_flat='in_playlist', noplaylist=single,
                    format_sort=['lang'], format_sort_force=True, simulate='list_only', skip_download=True)
    if request.get('deno'):
        settings['js_runtimes'] = {'deno': {'path': request['deno']}}
    if request.get('ffmpeg'):
        settings['ffmpeg_location'] = request['ffmpeg']
    return settings


def _add_cookies(ydl, cookies):
    for row in cookies:
        domain = row['domain']
        expires = int(row.get('expires') or -1)
        ydl.cookiejar.set_cookie(Cookie(
            version=0, name=row['name'], value=row['value'], port=None, port_specified=False,
            domain=domain, domain_specified=domain.startswith('.'), domain_initial_dot=domain.startswith('.'),
            path=row.get('path') or '/', path_specified=True, secure=bool(row.get('secure')),
            expires=expires if expires > 0 else None, discard=True, comment=None, comment_url=None, rest={}))


def _web(url):
    if not isinstance(url, str):
        return False
    parsed = urlsplit(url)
    return parsed.scheme in ('https', 'http') and bool(parsed.hostname) and parsed.username is None


def _extract(ydl, request):
    url = request['url']
    host = urlsplit(url).hostname or ''
    if host in ('b23.tv', 'www.b23.tv', 'bili2233.cn', 'www.bili2233.cn'):
        with ydl.urlopen(url) as response:
            target = response.url
        canonical = urlsplit(target).hostname or ''
        if canonical == 'bilibili.com' or canonical.endswith('.bilibili.com'):
            url, host = target, canonical
    if host == 'pixiv.net' or host.endswith('.pixiv.net'):
        return sites_collections.pixiv_source(ydl, url)
    if host == 'bilibili.com' or host.endswith('.bilibili.com'):
        if match := bili_lists.match(url):
            return sites_collections.bilibili(ydl, url, match)
    if DouyinUserIE.suitable(url) and not DouyinShareIE.suitable(url):
        return sites_collections.douyin(url, request.get('page_ws_url'))
    return ydl.extract_info(url, download=False)


def _flat(entry):
    url = entry.get('url')
    if not _web(url):
        return None
    key = entry.get('id')
    extractor = entry.get('ie_key')
    kind = 'collection'
    title = entry.get('title')
    if part := re.fullmatch(r'https?://(?:www\.)?bilibili\.com/video/(BV\w+)/?\?p=(\d+)', url):
        key, kind = f'{part[1]}_p{int(part[2])}', 'video'
        title = title or f'{part[1]} · P{part[2]}'
    elif extractor in POST_EXTRACTORS or entry.get('image') is True:
        kind = 'post'
    elif key and extractor == 'DouyinShare':
        cached = extractors._known_douyin_item(str(key)) or {}
        kind = 'post' if cached.get('images') else 'video'
    elif key and extractor in ('Youtube', 'BiliBili'):
        kind = 'video'
    return dict(kind=kind, resource_id=str(key or hashlib.sha256(url.encode()).hexdigest()),
                title=title or str(key or '查看作品'), source_url=url, duration_seconds=entry.get('duration'))


def _assets(ydl, entry, url):
    """对目录和下载执行同一次映射。第一个值用于队列，第二个值仅留在进程内。"""
    if entry.get('_type') in ('url', 'url_transparent'):
        if row := _flat(entry):
            yield row, None
        return
    title = ' '.join((entry.get('title') or '未命名作品').split())[:160]
    key = str(entry['id'])
    if account := entry.get('vd_pixiv_uid'):
        key += ':' + hashlib.sha256(account.encode()).hexdigest()[:16]

    def item(kind, suffix='', label=''):
        return dict(kind=kind, resource_id=key + suffix, source_url=url,
                    title=title + (' · ' + label if label else ''))

    gallery = entry.get('vd_gallery') or []
    for number, image in enumerate(gallery, start=1):
        yield item('image', f':image:{number}', f'{number:02d}'), image
        if live := image.get('live'):
            clip = {'http_headers': image.get('http_headers'), **live}
            yield item('animation', f':animation:{number}', f'实况 {number:02d}'), clip
    if gallery and (body := (entry.get('description') or '').strip()):
        yield dict(item('text', ':text:1', '正文'), estimated_size_bytes=len(body.encode())), body

    formats = [f for f in ydl._get_formats(entry)
               if f.get('format_id') != extractors.GALLERY_FORMAT and not f.get('has_drm')
               and (f.get('acodec') != 'none' or f.get('vcodec') != 'none')]
    if not formats:
        return
    if entry.get('vd_gif') or (all(f.get('acodec') == 'none' for f in formats)
                               and formats[-1].get('protocol') in ('http', 'https')
                               and formats[-1].get('ext') in ('mp4', 'webm', 'mov')):
        yield item('animation', ':animation:1'), formats[-1]
        return
    if gallery:
        row = item('audio', ':audio:1', '配乐')
    elif all(f.get('vcodec') == 'none' for f in formats):
        row = item('audio')
    else:
        row = item('video')
    duration = entry.get('duration') or formats[-1].get('duration')
    estimates = [{k: f[k] for k in ESTIMATE_FIELDS if k in f} for f in formats]
    row.update(duration_seconds=duration, metadata={'formats': estimates, 'duration': duration})
    yield row, dict(entry, formats=formats, duration=duration)


def _resolve(ydl, request, row, payload):
    if row['kind'] == 'text':
        return dict(text=payload)
    if row['kind'] in ('image', 'animation'):
        urls = [payload.get('url'), *(payload.get('alt_urls') or []), payload.get('h264')]
        urls = list(dict.fromkeys(url for url in urls if _web(url)))
        if not urls:
            return _error('resource_unavailable', '没有找到可用原件，请重新解析。')
        headers = {k: v for k, v in (payload.get('http_headers') or {}).items()
                   if k.lower() in ('referer', 'user-agent', 'origin', 'accept')}
        return dict(urls=urls, headers=headers, extension=payload.get('ext') or extractors.image_ext(urls[0]))
    selector = ydl.build_format_selector(request.get('format') or 'bv+ba/b')
    selected = ydl._select_formats(payload['formats'], selector)
    if not selected:
        return _error('format_unavailable', '当前画质或音轨不可用，请改选原画或其他输出方式。')
    info = dict(payload, **selected[0])
    for name in ('vd_gallery', 'thumbnails', 'automatic_captions', 'subtitles', 'comments', 'entries'):
        info.pop(name, None)
    return dict(info=ydl.sanitize_info(info))


def _entries(info):
    if info and info.get('entries') is not None:
        for entry in info['entries']:
            yield from _entries(entry)
    else:
        yield info


def _matches_resource(request, row):
    key = request['resource_id']
    if row['resource_id'] == key:
        return True
    # B 站列表只给 BV 号。多 P 稿件在单项模式下返回首 P，显式分 P 仍按完整身份匹配。
    bare = re.fullmatch(r'https://www\.bilibili\.com/video/(BV[0-9A-Za-z]{10})/?', request['url'])
    return bool(bare and bare[1] == key and row['kind'] == 'video' and row['resource_id'] == f'{key}_p1')


def _map(ydl, request, info):
    if 'error' in info:
        return info
    resolving = request['action'] == 'resolve'
    if 'items' in info:
        if not resolving:
            return info if info['items'] else _error('empty_catalog', next(iter(info.get('reasons', [])), '目录中没有可用作品。'))
        return _error('resource_unavailable', '请先打开作品，再选择需要的媒体。')
    items, reasons, seen = [], [], set()
    if info.get('alldown_missing_media'):
        reasons.append('部分附件无法读取，已保留可用内容。')
    originals = {}
    for entry in _entries(info):
        if not entry:
            reasons.append('部分作品无法读取。')
            continue
        if entry.get('is_live') or entry.get('live_status') in ('is_live', 'is_upcoming'):
            reasons.append('仅支持点播与已有回放。')
            continue
        for row, payload in _assets(ydl, entry, request['url']):
            if resolving:
                if payload is not None and _matches_resource(request, row):
                    return _resolve(ydl, request, row, payload)
                continue
            if len(items) >= LIMIT:
                reasons.append('目录只显示前 1000 项。')
                break
            # 报告中没有作品编号。多条目目录不能把某一集的权限套到其他集上。
            if entry is info and row['kind'] == 'video' and ydl.params['logger'].locked_formats:
                row['locked_formats'] = ydl.params['logger'].locked_formats
            identity = (row['resource_id'], row['source_url'])
            if identity not in seen:
                seen.add(identity)
                items.append(row)
                if request.get('include_originals') and payload and row['kind'] in ('image', 'text', 'animation'):
                    asset = _resolve(ydl, request, row, payload)
                    if 'error' not in asset:
                        if row['kind'] == 'image' and _web(payload.get('thumb')):
                            asset['thumb'] = payload['thumb']
                        originals[row['resource_id']] = asset
    if resolving:
        return _error('resource_unavailable', '原作品已更改或账号已切换，请重新解析。')
    if not items:
        return _error('empty_catalog', reasons[0] if reasons else '没有可用的图片或音视频。')
    catalog = dict(title=info.get('title') or items[0]['title'], items=items, reasons=list(dict.fromkeys(reasons)))
    if originals:
        catalog['originals'] = originals
    return catalog


def _classify(exc):
    detail = str(exc).lower()
    if any(word in detail for word in ('频繁', 'http error 412', 'http error 429', '限流', '风控', 'too many requests')):
        return dict(_error('rate_limited', '来源暂时限制了访问频率，请稍后重试。', True), retry_after_secs=60)
    if any(word in detail for word in ('timeout', 'timed out', 'connection reset', 'network error',
                                          '网络连接', '连接超时', 'http error 50')):
        return _error('network_error', '无法连接来源，请检查网络后重试。', True)
    if '腾讯元宝' in detail and '登录' in detail:
        return _error('login_required', '视频号需要登录腾讯元宝，授权后再解析。')
    if isinstance(exc, pixiv.PixivLoginRequired) or any(word in detail for word in (
            'login required', 'please login', 'log in', 'sign in', 'requires login', 'cookies have expired',
            'fresh cookies', '登录', '人机验证', '安全验证', '验证码', 'http error 401', 'captcha')):
        return _error('login_required', '该作品需要登录或验证，请在专属浏览器中完成后重试。')
    if 'xsec_token' in detail:
        return _error('invalid_url', '请从小红书分享菜单复制完整链接，保留笔记的分享参数。')
    if any(word in detail for word in ('connection', 'network', '网络', '连接')):
        return _error('network_error', '无法连接来源，请检查网络后重试。', True)
    if isinstance(exc, pixiv.PixivError):
        return _error('resource_unavailable', '无法读取 Pixiv 插画或漫画，请检查作品链接与账号权限。')
    return _error('resource_unavailable', '未读取到媒体，请检查作品链接、访问权限和地区限制。')


def run(request):
    if not _web(request['url']):
        return _error('invalid_url', '请输入有效的网页链接。')
    try:
        with YoutubeDL(_options(request), auto_init=False) as ydl:
            _register(ydl)
            _add_cookies(ydl, request.get('cookies') or [])
            return _map(ydl, request, _extract(ydl, request))
    except (DownloadError, ExtractorError, pixiv.PixivError, bili_lists.ListError,
            RequestError, ConnectionError, TimeoutError) as exc:
        return _classify(exc)
