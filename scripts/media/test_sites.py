# [INPUT]: 依赖打包后的同版提取器、yt-dlp 与受控站点响应。
# [OUTPUT]: 验证平台路由、选轨、受限画质、混排帖刷新、失效附件、作者作品和目录翻页。
# [POS]: 站点适配器的离线验收。网络响应均由本文件提供。
# [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

import json
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import patch

from yt_dlp import YoutubeDL
from yt_dlp.extractor.bilibili import BiliBiliIE
from yt_dlp.extractor.instagram import InstagramIE
from yt_dlp.extractor.twitter import TwitterIE
from yt_dlp.globals import plugin_dirs

from app import bili_lists, extractors, pixiv
import sites
import sites_collections


SOURCE = 'https://www.douyin.com/note/777'
IMAGE = 'https://static.example.org/pic.jpg?token=SECRET'


def request(url=SOURCE, key=None, **kwargs):
    return dict(url=url, action='resolve' if key else 'catalog', resource_id=key, **kwargs)


class SitesTest(TestCase):
    @classmethod
    def setUpClass(cls):
        plugin_dirs.value = []
        cls.ydl = YoutubeDL(sites._options(request()), auto_init=False)
        sites._register(cls.ydl)

    @classmethod
    def tearDownClass(cls):
        cls.ydl.close()

    def test_extractors_precede_default_matchers(self):
        cases = {
            SOURCE: 'DouyinShare',
            'https://v.douyin.com/abc/': 'DouyinShare',
            'https://www.douyin.com/collection/234': 'DouyinMix',
            'https://www.douyin.com/user/abc': 'DouyinUser',
            'https://v.kuaishou.com/abc': 'KuaishouShare',
            'https://xhslink.cn/a/abc': 'XiaoHongShuNote',
            'https://m.bilibili.com/video/BVabcdefghij': 'BilibiliShare',
            'https://www.bilibili.com/read/cv121': 'BilibiliOpus',
            'https://t.bilibili.com/1222': 'BilibiliOpus',
            'https://www.tiktok.com/@user/photo/123': 'TikTokPhoto',
            'https://weixin.qq.com/sph/abcd': 'WeixinChannels',
            'https://weibo.com/100/AbCd': 'WeiboPost',
            'https://x.com/user/status/123/photo/1': 'Twitter',
            'https://www.instagram.com/p/AbCdEf/': 'Instagram',
            'https://www.youtube.com/watch?v=BaW_jenozKc': 'Youtube',
        }
        for url, key in cases.items():
            with self.subTest(url=url):
                actual = next(k for k, ie in self.ydl._ies.items() if ie.suitable(url))
                self.assertEqual(actual, key)

    def test_short_post_split_and_media_refresh(self):
        data = dict(desc='第一行\n第二行', images=[
            dict(url_list=[IMAGE], video=dict(play_addr=dict(url_list=['https://cdn.example.org/live.mp4']))),
            dict(url_list=['https://cdn.example.org/2.jpg'])])
        with patch.object(sites.DouyinShareIE, '_fetch_item', return_value=data), \
                patch.object(sites.DouyinShareIE, '_lives', return_value={}):
            catalog = sites.run(request())
            self.assertEqual([r['kind'] for r in catalog['items']], ['image', 'animation', 'image', 'text'])
            self.assertNotIn('SECRET', json.dumps(catalog))
            self.assertEqual(sites.run(request(key='777:text:1')), dict(text=data['desc']))
            data['images'][0]['url_list'] = ['https://cdn.example.org/new.jpg']
            image = sites.run(request(key='777:image:1'))
            self.assertEqual(image['urls'], data['images'][0]['url_list'])
            self.assertEqual(sites.run(request(key='777:image:3'))['error'], 'resource_unavailable')

    def test_xhs_live_photo_and_note(self):
        key = 'a' * 24
        url = 'https://www.xiaohongshu.com/explore/' + key
        note = dict(type='normal', desc='旅行', imageList=[
            dict(urlDefault=IMAGE, livePhoto=True, stream=dict(h264=[dict(masterUrl='https://cdn.example.org/l.mp4')]))])
        state = {'note': {'noteDetailMap': {key: {'note': note}}}}
        html = 'window.__INITIAL_STATE__=' + json.dumps(state)
        with patch.object(extractors.XiaoHongShuNoteIE, '_download_webpage_handle', return_value=(html, SimpleNamespace(url=url))):
            catalog = sites.run(request(url))
            self.assertEqual([r['kind'] for r in catalog['items']], ['image', 'animation', 'text'])

    def test_x_and_instagram_galleries(self):
        status = {'full_text': '内容', 'extended_entities': {'media': [
            dict(type='photo', media_url_https='https://pbs.twimg.com/media/xyz.jpg')]}}
        with patch.object(TwitterIE, '_extract_status', return_value=status):
            info = TwitterIE(self.ydl)._real_extract('https://x.com/user/status/431/photo/1')
        self.assertIn('name=orig', info['vd_gallery'][0]['url'])
        post = dict(media_type=1, caption=dict(text='图注'), image_versions2=dict(candidates=[
            dict(url=IMAGE, width=800, height=600), dict(url='https://example.org/s.jpg', width=160, height=120)]))
        info = InstagramIE(self.ydl)._extract_product(post, 'abcd', get_comments=False)
        self.assertEqual(info['vd_gallery'][0]['url'], IMAGE)

    def test_x_numbered_link_refreshes_each_listed_video_by_media_id(self):
        url = 'https://x.com/user/status/431/video/2'
        media = [dict(type='video', id_str=key, video_info=dict(variants=[
            dict(url=f'https://cdn.example.org/{key}.mp4')])) for key in ('101', '202')]
        status = dict(full_text='两个片段', extended_entities=dict(media=media))
        with patch.object(TwitterIE, '_extract_status', return_value=status):
            rows = sites.run(request(url))['items']
            self.assertEqual([row['resource_id'] for row in rows], ['101', '202'])
            for row in rows:
                key = row['resource_id']
                result = sites.run(request(row['source_url'], key))
                self.assertEqual(result['info']['url'], f'https://cdn.example.org/{key}.mp4')
            media.pop(0)
            self.assertEqual(sites.run(request(url, '101'))['error'], 'resource_unavailable')

    def test_weibo_broken_video_preserves_other_attachments_and_marks_partial(self):
        url = 'https://weibo.com/100/AbCd'
        clip = 'https://cdn.example.org/clip.mp4'
        media = [dict(type='video', data=dict(object_id='111', media_info={})),
                 dict(type='pic', data=dict(large=dict(url=IMAGE)))]
        post = dict(id='234', text_raw='图文', mix_media_info=dict(items=media))
        with patch.object(sites.WeiboPostIE, '_weibo_download_json', return_value=post):
            catalog = sites.run(request(url, include_originals=True))
            self.assertEqual([row['kind'] for row in catalog['items']], ['image', 'text'])
            self.assertEqual(catalog['originals']['234:image:1']['urls'], [IMAGE])
            self.assertTrue(catalog['reasons'])
            media.append(dict(type='video', data=dict(object_id='222', media_info=dict(
                playback_list=[dict(play_info=dict(url=clip))]))))
            catalog = sites.run(request(url))
            self.assertEqual([row['kind'] for row in catalog['items']], ['video', 'image', 'text'])
            self.assertTrue(catalog['reasons'])
            self.assertEqual(sites.run(request(url, '222'))['info']['url'], clip)
            self.assertEqual(sites.run(request(url, '111'))['error'], 'resource_unavailable')
            media.pop(0)
            self.assertEqual(sites.run(request(url))['reasons'], [])

    def test_weibo_and_weixin_images(self):
        weibo = dict(id='234', text_raw='图片', pic_infos={'x': {'large': {'url': IMAGE}}})
        with patch.object(sites.WeiboPostIE, '_weibo_download_json', return_value=weibo):
            result = sites.run(request('https://weibo.com/100/AbCd'))
            self.assertEqual([i['kind'] for i in result['items']], ['image', 'text'])
        url = 'https://weixin.qq.com/sph/abc'
        self.assertEqual(sites.run(request(url))['error'], 'login_required')
        feed = {'data': {'feedInfo': {'description': '图', 'picInfo': [{'url': IMAGE}]}}}
        with patch.object(extractors.WeixinChannelsIE, '_ask_yuanbao', return_value=('secret', '123')), \
                patch.object(extractors.WeixinChannelsIE, '_post', return_value=feed):
            result = sites.run(request(url))
            self.assertEqual([i['kind'] for i in result['items']], ['image', 'text'])
            self.assertNotIn('secret', json.dumps(result).lower())

    def test_pixiv_rechecks_user_and_page_identity(self):
        url = 'https://www.pixiv.net/artworks/99'
        self.assertEqual(sites.run(request(url))['error'], 'login_required')
        page = 'https://i.pximg.net/img-original/img/2026/01/02/00/00/00/99_p0.png'
        data = dict(id='99', title='绘画', illustType=0, pageCount=1)
        with patch.object(pixiv, 'verify_login', side_effect=['123', '456', '123']), \
                patch.object(pixiv, '_signature', return_value=b'account'), \
                patch.object(pixiv.PixivClient, 'get', side_effect=[data, [dict(urls=dict(original=page))]] * 3):
            row = sites.run(request(url))['items'][0]
            self.assertNotIn('123', row['resource_id'].split(':'))
            self.assertEqual(sites.run(request(url, row['resource_id']))['error'], 'resource_unavailable')
            self.assertEqual(sites.run(request(url, row['resource_id']))['urls'], [page])

    def test_connection_and_cookie_diagnostics_do_not_prompt_for_login(self):
        for message, code in [('Connection timed out while loading cookies', 'network_error'),
                              ('验证文件完整性失败', 'resource_unavailable'),
                              ('HTTP Error 412: login required', 'rate_limited'),
                              ('腾讯元宝的登录过期了', 'login_required'),
                              ('Sign in to confirm your age', 'login_required')]:
            with self.subTest(message=message):
                self.assertEqual(sites._classify(Exception(message))['error'], code)

    def test_only_single_video_receives_reported_bilibili_premium_formats(self):
        query = request('https://www.bilibili.com/video/BVabcdefghij')
        video = dict(id='BVabcdefghij', formats=[dict(vcodec='avc1', height=1080, url='https://cdn.example/v')])
        play = dict(support_formats=[dict(quality=120, new_description='4K'),
                                     dict(quality=112, new_description='1080P 高码率'),
                                     dict(quality=80, new_description='1080P')])
        with YoutubeDL(sites._options(query), auto_init=False) as ydl:
            BiliBiliIE(ydl)._check_missing_formats(play, [dict(quality=80)])
            row = sites._map(ydl, query, video)['items'][0]
            self.assertEqual(row['locked_formats'], ['4K', '1080P 高码率'])
            playlist = sites._map(ydl, query, dict(entries=[video]))
            self.assertNotIn('locked_formats', playlist['items'][0])
        with YoutubeDL(sites._options(query), auto_init=False) as other:
            self.assertNotIn('locked_formats', sites._map(other, query, video)['items'][0])

    def test_bilibili_paging_and_multi_part_identity(self):
        url = 'https://space.bilibili.com/88/upload/opus'
        page = dict(items=[dict(opus_id='123', content='动态')], has_more=True, offset='1234567890123456789')
        with patch.object(bili_lists, '_get', return_value=page) as fetch:
            catalog = sites.run(request(url))
            self.assertEqual([row['kind'] for row in catalog['items']], ['post', 'collection'])
            self.assertEqual(catalog['items'][0]['source_url'], 'https://www.bilibili.com/opus/123')
            sites.run(request(catalog['items'][-1]['source_url']))
            self.assertEqual(fetch.call_args.args[2]['offset'], page['offset'])
        part = sites._flat(dict(url='https://www.bilibili.com/video/BVabcdefghij?p=2'))
        self.assertEqual(part['resource_id'], 'BVabcdefghij_p2')

    def test_bilibili_empty_page_keeps_progress_but_stops_on_repeated_cursor(self):
        url = 'https://space.bilibili.com/88/upload/opus'
        offset = '1234567890123456789'
        pages = [dict(items=[], has_more=True, offset=offset),
                 dict(items=[dict(opus_id='123')], has_more=True, offset=offset)]
        with patch.object(bili_lists, '_get', side_effect=pages):
            empty = sites.run(request(url))
            self.assertIn('下一页', empty['reasons'][0])
            self.assertEqual([row['kind'] for row in empty['items']], ['collection'])
            last = sites.run(request(empty['items'][0]['source_url']))
        self.assertEqual([row['kind'] for row in last['items']], ['post'])
        self.assertIn('停止读取', last['reasons'][0])

    def test_bilibili_last_video_page_counts_source_slots_before_deduplication(self):
        url = 'https://space.bilibili.com/88/upload/video'
        video = dict(bvid='BV1xx411c7mD', title='视频')
        for alt, size in ((False, 50), (True, 100)):
            data = dict(archives=[video] * size, page=dict(total=size * 2)) if alt else dict(
                list=dict(vlist=[video] * size), page=dict(count=size * 2))
            with self.subTest(alt=alt), patch.object(bili_lists, '_get', return_value=data):
                start = url + ('#alldown_page=1&alt=1' if alt else '')
                first = sites.run(request(start))
                self.assertEqual([row['kind'] for row in first['items']], ['video', 'collection'])
                last = sites.run(request(first['items'][-1]['source_url']))
                self.assertEqual([row['kind'] for row in last['items']], ['video'])

    def test_bilibili_list_resolves_only_the_first_part_of_its_own_video(self):
        key = 'BV1xx411c7mD'
        with patch.object(bili_lists, '_get', return_value=dict(archives=[dict(bvid=key)])):
            catalog = sites.run(request('https://space.bilibili.com/88/lists/11?type=season'))
        row = catalog['items'][0]
        url = row['source_url']
        self.assertEqual(row['resource_id'], key)
        first = self.ydl.process_ie_result(dict(id=key + '_p1', title='P1', extractor='BiliBili',
            extractor_key='BiliBili', formats=[dict(url='https://example.org/1.mp4', format_id='1',
                                                   ext='mp4', vcodec='h264', acodec='aac')]), download=False)
        resolved = sites._map(self.ydl, request(url, key), first)
        self.assertEqual(resolved['info']['id'], key + '_p1')
        for source, requested, actual in [(url, key, key + '_p2'), (url, key + '_p2', key + '_p1'),
                                         (url + '?p=2', key, key + '_p1'), (SOURCE, key, key + '_p1'),
                                         (url, key, 'BVabcdefghij_p1')]:
            with self.subTest(source=source, requested=requested, actual=actual):
                self.assertEqual(sites._map(self.ydl, request(source, requested), dict(first, id=actual))['error'],
                                 'resource_unavailable')

    def test_author_pages_distinguish_posts_from_navigation_and_direct_videos(self):
        url = 'https://www.pixiv.net/users/123'
        profile = dict(illusts={'88': None})
        with patch.object(pixiv, 'verify_login', return_value='123'), \
                patch.object(pixiv, '_signature', return_value=b'account'), \
                patch.object(pixiv.PixivClient, 'get', side_effect=[profile, profile, dict(works={'88': dict(id='88')})]):
            groups = sites.run(request(url))['items']
            self.assertEqual({row['kind'] for row in groups}, {'collection'})
            posts = sites.run(request(groups[0]['source_url']))['items']
        self.assertEqual([(row['kind'], row['source_url']) for row in posts],
                         [('post', 'https://www.pixiv.net/artworks/88')])
        page = dict(items=[dict(author='abc', id='12', image=True), dict(author='abc', id='34')])
        with patch.object(sites_collections, 'connect'), patch.object(sites_collections, '_PostTab') as tab:
            tab.return_value.read.return_value = page
            result = sites.run(request('https://www.douyin.com/user/abc', page_ws_url='ws://127.0.0.1/devtools/page/1'))
        self.assertEqual([r['kind'] for r in result['items']], ['post', 'video'])
        self.assertEqual(result['items'][0]['source_url'], 'https://www.douyin.com/note/12')

    def test_flat_post_links_include_mix_images_and_leave_profiles_as_collections(self):
        with patch.object(extractors, '_known_douyin_item', return_value=dict(images=[dict(url=IMAGE)])):
            post = sites._flat(dict(url=SOURCE, ie_key='DouyinShare', id='777'))
            self.assertEqual(post['kind'], 'post')
        for key, url in [('TikTok', 'https://www.tiktok.com/@artist/video/123'),
                         ('Instagram', 'https://www.instagram.com/p/abc/')]:
            self.assertEqual(sites._flat(dict(url=url, ie_key=key))['kind'], 'post')
        profile = sites._flat(dict(url='https://www.douyin.com/user/abc', ie_key='DouyinUser', id='abc'))
        self.assertEqual(profile['kind'], 'collection')

    def test_caps_and_multiple_tracks_keep_yt_dlp_download_shape(self):
        def track(key, video, audio, height=None):
            return dict(format_id=key, vcodec=video, acodec=audio, height=height, ext='mp4',
                        url=f'https://cdn.example.org/{key}.mp4?token=SECRET')
        formats = [track('aud', 'none', 'aac'), track('sd', 'h264', 'none', 480), track('hd', 'h264', 'none', 1080)]
        info = self.ydl.process_ie_result(dict(formats=formats, id='234', title='Test', extractor='test',
                                               extractor_key='Test'), download=False)
        catalog = sites._map(self.ydl, request(), info)
        self.assertNotIn('SECRET', json.dumps(catalog))
        payload = sites._map(self.ydl, request(key='234', format='bv[height<=?720]+ba/b'), info)['info']
        self.assertEqual([f['format_id'] for f in payload['requested_formats']], ['sd', 'aud'])
        self.assertEqual(len(payload['formats']), 3)

    def test_unavailable_and_sensitive_data_are_not_exported(self):
        self.assertEqual(sites._map(self.ydl, request(), dict(is_live=True))['error'], 'empty_catalog')
        self.assertNotIn('SECRET', json.dumps(sites._classify(Exception('cookie SECRET'))))
        self.assertEqual(sites.run(request('file:///etc/passwd'))['error'], 'invalid_url')

    def test_album_addresses_are_available_only_in_the_ephemeral_manifest(self):
        gallery = extractors.gallery_info(dict(id='123', title='post', description='caption'),
                                          [dict(url=IMAGE, thumb=IMAGE + '&small')])
        result = sites._map(self.ydl, request(include_originals=True), gallery)
        assets = result.pop('originals')
        self.assertNotIn('SECRET', json.dumps(result))
        self.assertEqual(assets['123:image:1']['urls'], [IMAGE])
        self.assertEqual(assets['123:text:1']['text'], 'caption')

    def test_short_video_and_album_links_keep_platform_identity(self):
        images = extractors._tiktok_images({'imagePost': {'images': [
            {'imageURL': {'urlList': ['https://example.org/a.webp', IMAGE]}}]}})
        self.assertEqual(images[0]['url'], IMAGE)
        self.assertEqual(images[0]['alt_urls'], ['https://example.org/a.webp'])
        for link in ['https://v.kuaishouapp.com/abc', 'https://v.kuaishou.com/abc',
                     'https://www.kuaishou.com/short-video/xyz']:
            self.assertTrue(extractors.KuaishouShareIE.suitable(link))
