# [INPUT]: 合成 Telegram 公开网页与模拟的 requests 响应。
# [OUTPUT]: unittest 覆盖公开链接、消息范围、预览身份、分页与网络错误。
# [POS]: Telegram 网页解析器的离线契约测试，接入 build_media.py 的测试发现。
# [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
import hashlib
import json
import unittest
from unittest.mock import MagicMock, patch

import telegram_media as tg


PHOTO = """<a class="tgme_widget_message_photo_wrap" style="background-image:url('https://cdn1.telesco.pe/file/photo')"></a>"""
VIDEO = '<video src="https://cdn2.telegram-cdn.org/file/movie" poster="https://cdn1.telesco.pe/file/cover"></video>'


def post(key, html):
    return f'<div class="tgme_widget_message" data-post="{key}">{html}</div>'


def response(html='', status=200, headers=None):
    result = MagicMock(status_code=status, headers=headers or {})
    result.__enter__.return_value = result
    result.iter_content.return_value = [html.encode()]
    return result


class Telegram(unittest.TestCase):
    def setUp(self):
        fetch = patch.object(tg.requests, 'get')
        self.fetch = fetch.start()
        self.addCleanup(fetch.stop)

    def catalog(self, url='https://t.me/abc/7', **options):
        return tg.run({'action': 'catalog', 'url': url, **options})

    def test_only_public_http_links_and_catalog_are_accepted(self):
        for url in ('https://t.me/+invitation', 'https://t.me/joinchat/hash', 'https://t.me/c/44/56',
                    'tg://saved', 'tg://dialogs', 'tg://resolve?domain=abc', 'https://t.me/share/1',
                    'https://t.me@outside.org/abc', 'https://t.me.other/abc', 'file:///tmp/a',
                    'https://t.me/abc/0', 'https://t.me/s/abc?before=-1', 'https://t.me/s/abc?before=4&before=3'):
            result = self.catalog(url)
            self.assertEqual(result['error'], 'unsupported_link', url)
            self.assertIn('公开', result['message'])
            self.assertNotRegex(result['message'], '账号|登录')
        for action in ('send', 'code', 'password', 'status', 'logout', 'download'):
            result = tg.run({'action': action, 'url': 'https://t.me/abc/7'})
            self.assertEqual(result['error'], 'unsupported_link')
        self.fetch.assert_not_called()

    def test_public_aliases_resolve_to_one_embed_without_media_requests(self):
        self.fetch.return_value = response(post('ABC/7', PHOTO))
        for url in ('https://telegram.dog/ABC/7', 'https://t.me/s/abc/7?single',
                    'http://telegram.me/abc/9/7', 'https://www.t.me/abc/7/'):
            result = self.catalog(url)
            self.fetch.assert_called_once_with('https://t.me/abc/7?embed=1&mode=tme', timeout=18,
                                               stream=True, allow_redirects=False)
            self.fetch.reset_mock()
            self.assertIn('公开预览', result['title'])
            self.assertEqual(result['items'][0]['source_url'], 'https://t.me/abc/7')
            self.assertEqual(result['reasons'], [])
            self.assertNotIn('originals', result)
            self.assertNotIn('telesco.pe', json.dumps(result))

    def test_album_excludes_replies_cards_covers_and_other_posts(self):
        ignored = ('<div class="tgme_widget_message_reply">' + VIDEO + '</div>'
                   '<a class="tgme_widget_message_link_preview">' + PHOTO + '</a>'
                   '<img src="https://cdn1.telesco.pe/file/avatar">'
                   '<video src="https://cdn1.telesco.pe.evil/file/fake"></video>'
                   '<video src="http://cdn1.telesco.pe/file/plain"></video>')
        album = post('abc/7', ignored + PHOTO + PHOTO + VIDEO)
        self.fetch.return_value = response(post('abc/6', PHOTO) + album + post('other/7', VIDEO))
        result = self.catalog(include_originals=True)
        self.fetch.assert_called_once()
        self.assertEqual([row['kind'] for row in result['items']], ['image', 'video'])
        keys = ['web-' + hashlib.sha256(raw).hexdigest()[:32]
                for raw in (b'["abc/7", "image", 1]', b'["abc/7", "video", 2]')]
        self.assertEqual([row['resource_id'] for row in result['items']], keys)
        self.assertEqual(result['originals'], {
            keys[0]: {'urls': ['https://cdn1.telesco.pe/file/photo'], 'headers': {}},
            keys[1]: {'urls': ['https://cdn2.telegram-cdn.org/file/movie'], 'headers': {}},
        })
        self.assertNotIn('/file/', json.dumps(result['items']))

    def test_channel_pagination_keeps_concrete_message_urls_and_stable_identity(self):
        self.fetch.side_effect = [response(post('abc/8', VIDEO) + post('abc/7', PHOTO) + post('abc/4', 'text')),
                                  response(post('abc/4', PHOTO) + post('abc/1', VIDEO)),
                                  response(post('abc/7', PHOTO.replace('/photo', '/refreshed')))]
        page = self.catalog('https://t.me/abc', include_originals=True)
        self.assertEqual(self.fetch.call_args.args[0], 'https://t.me/s/abc')
        video, image, older = page['items']
        self.assertEqual(video['source_url'], 'https://t.me/abc/8')
        self.assertEqual(older['kind'], 'collection')
        self.assertEqual(older['source_url'], 'https://t.me/s/abc?before=4')
        self.assertNotIn(older['resource_id'], page['originals'])
        last = self.catalog(older['source_url'])
        self.assertEqual(self.fetch.call_args.args[0], older['source_url'])
        self.assertEqual([row['source_url'] for row in last['items']], ['https://t.me/abc/1'])
        refresh = self.catalog(image['source_url'], include_originals=True)
        self.assertEqual(refresh['items'][0], image)
        self.assertIn('/refreshed', refresh['originals'][image['resource_id']]['urls'][0])

    def test_empty_pages_and_out_of_scope_media(self):
        for html in ('', post('abc/7', 'text'), post('other/7', PHOTO), post('abc/6', VIDEO)):
            self.fetch.return_value = response(html)
            result = self.catalog()
            self.assertEqual(result['error'], 'empty_catalog')
            self.assertNotRegex(result['message'], '账号|登录')
        self.fetch.return_value = response(post('abc/3', 'text'))
        self.assertEqual(self.catalog('https://t.me/s/abc')['items'][0]['source_url'], 'https://t.me/s/abc?before=3')

    def test_rate_limit_redirect_and_network_failures(self):
        self.fetch.return_value = response(status=429, headers={'Retry-After': '30'})
        limited = self.catalog()
        self.assertEqual(limited['error'], 'rate_limited')
        self.assertTrue(limited['retryable'])
        self.assertEqual(limited['retry_after_secs'], 30)
        for status in (302, 403, 404):
            self.fetch.return_value = response(status=status)
            blocked = self.catalog()
            self.assertFalse(blocked['retryable'])
            self.assertIn('公开', blocked['message'])
        self.fetch.return_value = response(status=503)
        self.assertEqual(self.catalog()['error'], 'network')
        self.fetch.side_effect = tg.requests.Timeout('temporary detail')
        failed = self.catalog()
        self.assertTrue(failed['retryable'])
        self.assertNotIn('temporary detail', failed['message'])
