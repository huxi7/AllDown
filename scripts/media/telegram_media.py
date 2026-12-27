# [INPUT]: Rust 提供 Telegram 公开网页 URL 与 include_originals 选项。
# [OUTPUT]: run 返回公开预览目录。按需附带以资源标识为键的临时媒体地址。
# [POS]: Telegram 网页解析器。Rust 图集缓存接收地址，原件引擎传输文件。
# [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
import hashlib
import json
import re
from dataclasses import dataclass
from html.parser import HTMLParser
from urllib.parse import parse_qs, urlsplit

import requests

PUBLIC_ONLY = 'Telegram 仅支持公开频道和公开消息的网页预览。'
MAX_PAGE_BYTES = 4 * 1024 * 1024
MAX_POST = 2**31 - 1
RESERVED = set(('addstickers addemoji addtheme addlist share proxy socks login iv setlanguage bg confirmphone '
                'invoice boost giftcode contact nft auth web apps blog faq privacy tos api addstickerset stickers emoji joinchat').split())


def _error(code, message, retry=False):
    return {'error': code, 'message': message, 'retryable': retry}


def _identity(*keys):
    return hashlib.sha256(json.dumps(keys).encode()).hexdigest()[:32]


@dataclass(frozen=True)
class Link:
    channel: str
    post: int = 0
    before: int = 0

    @property
    def page(self):
        if self.post:
            return f'https://t.me/{self.channel}/{self.post}?embed=1&mode=tme'
        return f'https://t.me/s/{self.channel}' + (f'?before={self.before}' if self.before else '')


def _number(raw):
    if not re.fullmatch(r'[1-9][0-9]{0,9}', raw) or int(raw) > MAX_POST:
        raise ValueError
    return int(raw)


def parse_link(raw):
    url = urlsplit(raw)
    if url.scheme not in ('http', 'https') or url.netloc.lower().removeprefix('www.') not in (
            't.me', 'telegram.me', 'telegram.dog'):
        raise ValueError
    path = url.path.strip('/').split('/')
    if path[0].lower() == 's' and len(path) > 1:
        path.pop(0)
    channel = path.pop(0).lower()
    if channel in RESERVED or not re.fullmatch(r'[a-z][a-z0-9_]{2,31}', channel) or len(path) > 2:
        raise ValueError
    # 公开话题链接在消息编号前另带话题编号。
    post = 0
    for part in path:
        post = _number(part)
    before = parse_qs(url.query, keep_blank_values=True).get('before', [])
    if len(before) > 1 or (before and post):
        raise ValueError
    return Link(channel, post, _number(before[0]) if before else 0)


def _cdn(src):
    try:
        url = urlsplit(src)
        return url.scheme == 'https' and re.fullmatch(
            r'cdn[0-9]*\.(?:telesco\.pe|telegram-cdn\.org|telegram\.org)', url.netloc.lower()
        ) and url.path.startswith('/file/') and len(url.path) > len('/file/')
    except ValueError:
        return False


class Embed(HTMLParser):
    """按 data-post 限定消息。引用、网页卡片、头像和视频封面不属于附件。"""
    IGNORED = {'tgme_widget_message_reply', 'tgme_widget_message_link_preview',
               'tgme_widget_message_user', 'tgme_widget_message_video_thumb'}

    def __init__(self, link):
        super().__init__()
        self.link = link
        self.parts = {}
        self.post = None
        self.parents = []

    def _target(self, post):
        match = re.fullmatch(re.escape(self.link.channel) + r'/([1-9][0-9]{0,9})', post)
        if not match:
            return False
        number = int(match[1])
        return (number <= MAX_POST and (not self.link.post or number == self.link.post)
                and (not self.link.before or number < self.link.before))

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        classes = (attrs.get('class') or '').split()
        if tag in ('div', 'a', 'span', 'blockquote'):
            self.parents.append((tag, self.post))
            if tag == 'div' and 'tgme_widget_message' in classes:
                post = (attrs.get('data-post') or '').lower()
                self.post = post if self._target(post) else None
                if self.post:
                    self.parts.setdefault(post, [])
            elif tag == 'blockquote' or self.IGNORED.intersection(classes):
                self.post = None
        if not self.post:
            return
        if 'tgme_widget_message_photo_wrap' in classes:
            photo = re.search(r"""background-image:\s*url\(['"]?([^)'"\s]+)""", attrs.get('style') or '')
            if photo:
                self._add('image', photo[1])
        elif tag == 'video':
            self._add('video', attrs.get('src') or '')

    def _add(self, kind, src):
        parts = self.parts[self.post]
        if _cdn(src) and (kind, src) not in parts:
            parts.append((kind, src))

    def handle_endtag(self, tag):
        if self.parents and self.parents[-1][0] == tag:
            _, self.post = self.parents.pop()


def _catalog(link, page, include_originals):
    parser = Embed(link)
    parser.feed(page.decode('utf-8', 'replace'))
    parser.close()
    items, originals = [], {}
    for post, parts in parser.parts.items():
        for index, (kind, src) in enumerate(parts, 1):
            identity = 'web-' + _identity(post, kind, index)
            items.append({'kind': kind, 'source_url': 'https://t.me/' + post,
                          'resource_id': identity, 'title': f'{post} · {index}'})
            if include_originals:
                originals[identity] = {'urls': [src], 'headers': {}}
    if not link.post and parser.parts:
        first = min(int(post.split('/')[1]) for post in parser.parts)
        if first > 1:
            url = Link(link.channel, before=first).page
            items.append({'kind': 'collection', 'title': '查看更早的消息',
                          'source_url': url, 'resource_id': _identity(url)})
    if not items:
        return _error('empty_catalog', '此页没有可保存的公开预览图片或视频。')
    result = {'title': f'@{link.channel} · 公开预览', 'items': items, 'reasons': []}
    if include_originals:
        result['originals'] = originals
    return result


def run(request):
    if request.get('action') != 'catalog' or not isinstance(request.get('url'), str):
        return _error('unsupported_link', PUBLIC_ONLY)
    try:
        link = parse_link(request['url'])
    except ValueError:
        return _error('unsupported_link', PUBLIC_ONLY)
    try:
        with requests.get(link.page, timeout=18, stream=True, allow_redirects=False) as response:
            if response.status_code == 429:
                error = _error('rate_limited', 'Telegram 暂时限制请求，请稍后重试。', True)
                delay = response.headers.get('Retry-After', '')
                if re.fullmatch('[0-9]{1,6}', delay):
                    error['retry_after_secs'] = max(1, int(delay))
                return error
            if response.status_code == 408 or response.status_code >= 500:
                return _error('network', 'Telegram 网页暂时不可用，请稍后重试。', True)
            if response.status_code != 200:
                return _error('telegram_unavailable', PUBLIC_ONLY)
            page = bytearray()
            for chunk in response.iter_content(64 * 1024):
                page.extend(chunk)
                if len(page) > MAX_PAGE_BYTES:
                    return _error('telegram_unavailable', '频道页面过大，请粘贴具体的公开消息链接。')
    except requests.RequestException:
        return _error('network', '无法读取 Telegram 网页，请检查网络后重试。', True)
    return _catalog(link, page, request.get('include_originals') is True)
