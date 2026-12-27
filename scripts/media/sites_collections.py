# [INPUT]: 依赖 link-downloader 的 B 站、Pixiv、抖音列表解析器。
# [OUTPUT]: 输出分组与翻页入口、待解析图文作品和可直接入队的视频。
# [POS]: 站点目录边界。接收本次解析的会话，仅返回作品页和摘要。
# [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

import json
import re
import time
from urllib.parse import parse_qs, urlsplit

import requests
from websockets.sync.client import connect

from app import bili_lists, douyin_posts, extractors, pixiv, pixiv_lists


def _row(kind, key, title, url):
    return dict(kind=kind, resource_id=str(key), title=title, source_url=url)


def _works(rows):
    items = []
    for row in rows:
        if row.get('invalid'):
            continue
        item = _row('post' if row.get('image') else 'video',
                    row['id'], row['title'], row['url'])
        if duration := row.get('duration'):
            item['duration_seconds'] = duration
        items.append(item)
    return items


def _offset(url):
    # 只识别应用自己附加的分页片段，原始网址不带游标。
    cursor = parse_qs(urlsplit(url).fragment)
    page = next(iter(cursor.get('alldown_page', [])), '1')
    value = next(iter(cursor.get('offset', [])), '0')
    if not re.fullmatch(r'[1-9][0-9]{0,4}', page) or not re.fullmatch(r'[0-9]{1,30}', value):
        raise ValueError('invalid cursor')
    return int(page), value


def _next(url, cursor, offset):
    page = cursor['next']
    source = f'{url.split("#")[0]}#alldown_page={page}&offset={offset}'
    if cursor.get('alt'):
        source += '&alt=1'
    return _row('collection', f'next:{page}', '下一页', source)


def bilibili(ydl, url, match):
    with requests.Session() as session:
        session.headers.update({'User-Agent': extractors.DESKTOP_UA, 'Referer': 'https://www.bilibili.com/'})
        for cookie in ydl.cookiejar.get_cookies_for_url(bili_lists.API + '/'):
            session.cookies.set_cookie(cookie)
        if match['type'] != 'space':
            names = {'season': '合集', 'series': '系列', 'fav': '收藏夹', 'watchlater': '稍后再看'}
            source = dict(match, kind=names[match['type']])
            rows = bili_lists.load(source, s=session)
            reasons = ['已读取前 1000 项。'] if len(rows) == 1000 else []
            return dict(title=source.get('title') or source['kind'], items=_works(rows), reasons=reasons)

        uid = match['mid']
        base = f'https://space.bilibili.com/{uid}'
        home = re.fullmatch(r'/(?:space/)?[0-9]+/?', urlsplit(url).path)
        if home:
            title, groups = bili_lists.space_sources(uid, session)
            items = []
            for group in groups:
                kind = group['key'].split(':')[0]
                if kind == 'fav':
                    target = f'{base}/favlist?fid={group["fid"]}'
                elif kind in ('season', 'series'):
                    target = f'{base}/lists/{group["sid"]}?type={kind}'
                else:
                    target = f'{base}/upload/' + ('opus' if kind == 'opus' else 'video')
                items.append(_row('collection', group['key'], group['label'], target))
            return dict(title=title, items=items)
        kind = '图文投稿' if match.get('opus') else '投稿视频'
        page, offset = _offset(url)
        alt = parse_qs(urlsplit(url).fragment).get('alt') == ['1']
        state = dict(next=page, offset=offset if page != 1 else '', alt=alt)
        rows, cursor = bili_lists.post_page(dict(kind=kind, mid=uid), state, set(), s=session)
        items = _works(rows)
        # 投稿视频按服务端页宽计算尾页，图文只看游标，空页也能继续。
        page_size = 100 if cursor.get('alt') else 50
        note = cursor['note']
        if cursor['next'] and (not cursor['total'] or page * page_size < cursor['total']):
            items.append(_next(url, cursor, cursor.get('offset', 0)))
            if not rows:
                note = '这一页没有新图文，可打开下一页。'
        return dict(title=f'B站 · {kind}', items=items, reasons=[note] if note else [])


class _PixivSession(pixiv.PixivClient):
    """登录和请求共用 AllDown 的内存 CookieJar。"""

    def __init__(self, ydl):
        self.ydl = ydl
        self.uid = pixiv.verify_login(ydl)
        self._sig = pixiv._signature(ydl)


def pixiv_source(ydl, url):
    item = pixiv.match(url)
    if item and item[0] == 'artwork':
        return pixiv.resolve(_PixivSession(ydl), item)
    match = pixiv_lists.match(url)
    if not match or 'novels' in match['tab']:
        raise pixiv.PixivError('请输入 Pixiv 插画、漫画或画师主页链接。')
    client = _PixivSession(ydl)
    uid, tab = match['uid'], match['tab']
    if tab == 'private' and client.uid != uid:
        raise pixiv.PixivUnavailable('私密收藏仅本人可见。')
    base = f'{pixiv.SITE}/users/{uid}'
    profile = client.get(f'/ajax/user/{uid}/profile/all')
    sources = pixiv_lists._sources(client, uid, profile, tab)
    routes = {'works': 'artworks', 'featured': 'featured',
              'bookmarks': 'bookmarks/artworks', 'private': 'bookmarks/artworks?rest=hide'}
    if urlsplit(url).path.rstrip('/').endswith('/' + uid):
        groups = [_row('collection', src['key'], src['label'], base + '/' + routes[src['tab']])
                  for src in sources if src['tab'] in routes]
        return dict(title=f'Pixiv · {uid}', items=groups)

    source = next(s for s in sources if s['tab'] == tab)
    if tab == 'featured':
        source['pickup'] = [entry for entry in source['pickup'] if entry[0] == 'artwork']
    number, offset = _offset(url)
    rows, cursor = pixiv_lists._page(client, source, {'next': number, 'offset': int(offset)}, set())
    items = _works(rows)
    if cursor['next']:
        items.append(_next(url, cursor, cursor['offset']))
    return dict(title=f'Pixiv · {source["label"]}', items=items,
                reasons=[cursor['note']] if cursor['note'] else [])


class _PostTab:
    """只连接 Rust 已租用的本机空白标签。Rust 归还标签时回收观察器。"""

    def __init__(self, socket):
        self.socket = socket
        self.sequence = 0

    def call(self, method, **params):
        self.sequence += 1
        self.socket.send(json.dumps(dict(id=self.sequence, method=method, params=params)))
        deadline = time.monotonic() + 8
        while True:
            message = json.loads(self.socket.recv(timeout=max(0, deadline - time.monotonic())))
            if message.get('id') == self.sequence:
                return message['result']

    def read(self, page):
        expression = douyin_posts.POLL.replace('__PAGE__', str(page)).replace('__GLIDE__', 'instant')
        deadline = time.monotonic() + 22
        while time.monotonic() < deadline:
            time.sleep(0.35)
            result = self.call('Runtime.evaluate', expression=expression, returnByValue=True)
            if raw := result.get('result', {}).get('value'):
                return json.loads(raw)
        return dict(block='timeout')


def douyin(url, endpoint):
    source = extractors.DouyinUserIE.canonical(url)
    uid = source.rsplit('/', 1)[-1]
    if not endpoint:
        return dict(error='browser_unavailable', message='请安装 Chrome 后重新解析抖音主页。', retryable=False)
    address = urlsplit(endpoint)
    if address.scheme != 'ws' or address.hostname not in ('127.0.0.1', 'localhost') or not address.path.startswith('/devtools/page/'):
        raise ValueError('invalid browser endpoint')
    target, _ = _offset(url)
    seen, items, reasons = set(), [], []
    deadline = time.monotonic() + 75
    with connect(endpoint, proxy=None, open_timeout=8, close_timeout=2) as socket:
        tab = _PostTab(socket)
        tab.call('Page.enable')
        tab.call('Page.addScriptToEvaluateOnNewDocument', source=douyin_posts.OBSERVE)
        tab.call('Page.navigate', url=source)
        title = '抖音作者'
        page = 0
        while time.monotonic() < deadline and len(items) < 950:
            page += 1
            data = tab.read(page)
            title = data.get('name') or title
            rows = douyin_posts._rows(uid, data, seen)
            seen.update(r['url'] for r in rows)
            if page >= target:
                items.extend(_works(rows))
            if block := data.get('block'):
                if not items and block in ('login', 'verify'):
                    return dict(error='login_required', message='请在抖音完成登录或验证后再试。', retryable=False)
                reasons.append(douyin_posts._MESSAGES.get(block, '抖音没有返回更多作品。'))
                break
            if not data.get('more') or not rows:
                break
        else:
            if page >= target:
                items.append(_next(source, {'next': page + 1}, 0))
    return dict(title=title, items=items, reasons=reasons)
