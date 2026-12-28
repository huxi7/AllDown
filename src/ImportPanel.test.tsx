/**
 * [INPUT]: 依赖导入组件、测试 IPC 替身与 DOM 用户操作。
 * [OUTPUT]: 验证输入预设、单视频画质、隐藏选择、断连与取消恢复、快捷键及登录。
 * [POS]: 导入流程回归测试，替身仅存在于测试运行期。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import '@testing-library/jest-dom/vitest';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ImportPanel from './ImportPanel';
import { api } from './api';
import type { CatalogResult, ResolvedItem } from './contracts';

vi.mock('./api', async (importOriginal) => {
  const original = await importOriginal<typeof import('./api')>();
  return { ...original, api: { resolve: vi.fn(), cancelResolve: vi.fn().mockResolvedValue(undefined), createTasks: vi.fn(), chooseDirectory: vi.fn(), resumeWaitingLogin: vi.fn() } };
});

const item: ResolvedItem = {
  platform: 'xiaoe',
  shop_id: 'shop',
  resource_id: 'resource',
  title: '第一课',
  chapter: '第一章',
  position: 1,
  source_url: 'https://example.com/course',
  kind: 'video',
  available: true,
  unavailable_reason: null,
  duration_seconds: 120,
};
const catalog: CatalogResult = {
  request_id: 'request',
  title: '课程',
  items: [item],
  completeness: 'complete',
  reasons: [],
};

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(api.resolve).mockResolvedValue(catalog);
  vi.mocked(api.createTasks).mockImplementation(async (items) => items.length);
});
afterEach(cleanup);

function setup() {
  const onCreated = vi.fn().mockResolvedValue(undefined);
  const onLogin = vi.fn().mockResolvedValue(undefined);
  const view = render(
    <ImportPanel defaultDirectory="/Downloads" connected onCreated={onCreated} onLogin={onLogin} />,
  );
  const setDefaultDirectory = (directory: string, connected = true) =>
    view.rerender(
      <ImportPanel
        defaultDirectory={directory}
        connected={connected}
        onCreated={onCreated}
        onLogin={onLogin}
      />,
    );
  return { user: userEvent.setup(), onCreated, onLogin, setDefaultDirectory };
}

async function parse(user: ReturnType<typeof userEvent.setup>) {
  await user.type(screen.getByRole('textbox', { name: '资源链接' }), 'https://example.com/course');
  await user.click(screen.getByRole('button', { name: '解析链接' }));
  await screen.findByRole('radio', { name: '视频' });
}

describe('导入模式与任务创建', () => {
  it('搜索明确提示隐藏的已选条目，创建任务保留完整选择', async () => {
    const items = Array.from({ length: 9 }, (_, index) => ({ ...item, resource_id: String(index), title: `课程 ${index}` }));
    vi.mocked(api.resolve).mockResolvedValue({ ...catalog, items });
    const { user } = setup();
    await parse(user);
    await user.type(screen.getByRole('searchbox', { name: '筛选课程' }), '课程 0');
    expect(screen.getByText('已选 9 项')).toBeVisible();
    expect(screen.getByText('含 8 项未显示')).toBeVisible();
    await user.click(screen.getByRole('button', { name: '加入下载队列' }));
    expect(api.createTasks).toHaveBeenCalledWith(items, expect.any(Object));
  });

  it('可以取消隐藏的勾选，已手动取消的可见项不会被重新选中', async () => {
    const items = Array.from({ length: 10 }, (_, index) => ({
      ...item, resource_id: String(index), title: `第 ${index} 讲`, chapter: index < 3 ? '第一章' : '第二章',
    }));
    vi.mocked(api.resolve).mockResolvedValue({ ...catalog, items });
    const { user } = setup();
    await parse(user);
    await user.type(screen.getByRole('searchbox'), '第一章');
    await user.click(screen.getByRole('checkbox', { name: '选择 第 0 讲' }));
    await user.click(screen.getByRole('button', { name: '取消隐藏项勾选' }));
    expect(screen.getByText('已选 2 项')).toBeVisible();
    await user.click(screen.getByRole('button', { name: '加入下载队列' }));
    expect(api.createTasks).toHaveBeenCalledWith(items.slice(1, 3), expect.any(Object));
  });

  it('筛选无结果时一次清除类型和关键字，保留原来的勾选', async () => {
    const items = Array.from({ length: 9 }, (_, index) => ({
      ...item, resource_id: String(index), title: `第 ${index} 讲`, kind: index ? 'video' : 'audio',
    }));
    vi.mocked(api.resolve).mockResolvedValue({ ...catalog, items });
    const { user } = setup();
    await parse(user);
    await user.selectOptions(screen.getByRole('combobox', { name: '筛选类型' }), 'audio');
    await user.type(screen.getByRole('searchbox'), '第 3 讲');
    expect(screen.getByRole('button', { name: '加入下载队列' })).toBeDisabled();
    await user.keyboard('{Meta>}{Enter}{/Meta}');
    expect(api.createTasks).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '显示全部资源' }));
    expect(screen.getByRole('button', { name: '加入下载队列' })).toBeEnabled();
    expect(screen.getByRole('searchbox')).toHaveValue('');
    expect(screen.getByRole('combobox', { name: '筛选类型' })).toHaveValue('');
    expect(screen.getAllByRole('checkbox')).toHaveLength(9);
    expect(screen.getByText('已选 9 项')).toBeVisible();
  });

  it('MP3语音选项显示预计体积并把码率传给后端', async () => {
    vi.mocked(api.resolve).mockResolvedValue({ ...catalog, items: [{ ...item, duration_seconds: 3600 }] });
    const { user } = setup();
    await parse(user);
    await user.click(screen.getByRole('radio', { name: '音频' }));
    expect(screen.getByRole('combobox', { name: '音频格式' })).toHaveValue('original');
    expect(screen.queryByRole('combobox', { name: '音频质量' })).not.toBeInTheDocument();
    await user.selectOptions(screen.getByRole('combobox', { name: '音频格式' }), 'mp3');
    await user.selectOptions(screen.getByRole('combobox', { name: '音频质量' }), '64');
    expect(screen.getByRole('option', { name: /语音 · 64 kbps.*29.1 MB/ })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '加入下载队列' }));
    expect(api.createTasks).toHaveBeenCalledWith(expect.any(Array), expect.objectContaining({ audio_format: 'mp3', audio_quality: '64' }));
  });

  it('切回原音轨清除压缩码率，避免大小预估与流复制矛盾', async () => {
    const { user } = setup();
    await parse(user);
    await user.click(screen.getByRole('radio', { name: '音频' }));
    await user.selectOptions(screen.getByRole('combobox', { name: '音频格式' }), 'mp3');
    await user.selectOptions(screen.getByRole('combobox', { name: '音频质量' }), '64');
    await user.selectOptions(screen.getByRole('combobox', { name: '音频格式' }), 'original');
    await user.click(screen.getByRole('button', { name: '加入下载队列' }));
    expect(api.createTasks).toHaveBeenCalledWith([item], expect.objectContaining({ audio_format: 'original', audio_quality: 'original' }));
  });
  it('解析后自动选择原始视频，不自动创建任务', async () => {
    const { user } = setup();
    await parse(user);
    expect(api.resolve).toHaveBeenCalledWith(
      expect.objectContaining({ url: 'https://example.com/course', session_ref: null }),
    );
    expect(screen.getByRole('radio', { name: '视频' })).toBeChecked();
    expect(screen.getByRole('radio', { name: '音频' })).not.toBeChecked();
    expect(screen.getByRole('button', { name: '加入下载队列' })).toBeEnabled();
    expect(api.createTasks).not.toHaveBeenCalled();
  });

  it('音频默认原声，下次导入重新匹配媒体类型', async () => {
    const { user, onCreated } = setup();
    await parse(user);
    await user.click(screen.getByRole('radio', { name: '音频' }));
    await user.click(screen.getByRole('button', { name: '加入下载队列' }));
    await waitFor(() => expect(onCreated).toHaveBeenCalled());
    expect(api.createTasks).toHaveBeenCalledWith([item], {
      mode: 'audio',
      directory: '/Downloads',
      quality: 'best',
      audio_format: 'original',
      audio_quality: 'original',
    });
    await parse(user);
    expect(screen.getByRole('radio', { name: '音频' })).not.toBeChecked();
    expect(screen.getByRole('radio', { name: '视频' })).toBeChecked();
    expect(screen.getByRole('button', { name: '加入下载队列' })).toBeEnabled();
  });

  it('编辑链接清除旧目录，重新解析恢复默认值', async () => {
    const { user } = setup();
    await parse(user);
    await user.click(screen.getByRole('radio', { name: '视频' }));
    await user.clear(screen.getByRole('textbox', { name: '资源链接' }));
    expect(screen.queryByRole('radio', { name: '视频' })).not.toBeInTheDocument();
    await parse(user);
    expect(screen.getByRole('radio', { name: '视频' })).toBeChecked();
  });

  it('单课保留所属课程入口，显式进入后重新匹配媒体类型', async () => {
    vi.mocked(api.resolve)
      .mockResolvedValueOnce({
        ...catalog,
        parent_url: 'https://example.com/collection',
        parent_title: '完整课程',
      })
      .mockResolvedValueOnce({
        ...catalog,
        title: '完整课程',
        items: [item, { ...item, resource_id: 'second', title: '第二课' }],
      });
    const { user } = setup();
    await parse(user);
    expect(api.resolve).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('checkbox', { name: '选择 第二课' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: '视频' }));
    await user.click(screen.getByRole('button', { name: '查看所属课程' }));
    await screen.findByRole('checkbox', { name: '选择 第二课' });
    expect(api.resolve).toHaveBeenLastCalledWith(
      expect.objectContaining({ url: 'https://example.com/collection' }),
    );
    expect(screen.getByRole('textbox', { name: '资源链接' })).toHaveValue(
      'https://example.com/course',
    );
    expect(screen.getByRole('radio', { name: '视频' })).toBeChecked();
    expect(screen.getByRole('radio', { name: '音频' })).not.toBeChecked();
    expect(screen.getByRole('button', { name: '加入下载队列' })).toBeEnabled();
    expect(api.createTasks).not.toHaveBeenCalled();
  });

  it('无权限条目不能选择，部分目录保留明确提示', async () => {
    vi.mocked(api.resolve).mockResolvedValue({
      ...catalog,
      completeness: 'partial',
      reasons: ['还有章节尚未展开'],
      items: [
        item,
        {
          ...item,
          resource_id: 'locked',
          title: '第二课',
          available: false,
          unavailable_reason: '需要课程权限',
        },
      ],
    });
    const { user } = setup();
    await parse(user);
    expect(screen.getByRole('checkbox', { name: '选择 第二课' })).toBeDisabled();
    expect(screen.getByText('还有章节尚未展开')).toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: '视频' }));
    await user.click(screen.getByRole('button', { name: '加入下载队列' }));
    expect(api.createTasks).toHaveBeenCalledWith(
      [item],
      expect.objectContaining({ mode: 'video' }),
    );
  });

  it('纯音频资源自动切到音频，隐藏不适用的视频模式', async () => {
    vi.mocked(api.resolve).mockResolvedValue({ ...catalog, items: [{ ...item, kind: 'audio' }] });
    const { user } = setup();
    await user.type(screen.getByRole('textbox', { name: '资源链接' }), 'https://example.com/audio{Enter}');
    expect(await screen.findByRole('combobox', { name: '音频格式' })).toHaveValue('original');
    expect(screen.queryByRole('radio', { name: '视频' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '加入下载队列' }));
    expect(api.createTasks).toHaveBeenCalledWith(expect.any(Array), expect.objectContaining({ mode: 'audio' }));
  });

  it('没有自定义目录时，设置中的新默认目录立即用于导入', async () => {
    const { user, setDefaultDirectory } = setup();
    await parse(user);
    setDefaultDirectory('/NewDownloads');
    expect(screen.getByText('/NewDownloads')).toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: '视频' }));
    await user.click(screen.getByRole('button', { name: '加入下载队列' }));
    expect(api.createTasks).toHaveBeenCalledWith(
      [item],
      expect.objectContaining({ directory: '/NewDownloads' }),
    );
  });

  it('当前会话保留自定义目录，新一轮导入采用最新默认目录', async () => {
    vi.mocked(api.chooseDirectory).mockResolvedValue('/CustomCourse');
    const { user, setDefaultDirectory, onCreated } = setup();
    await parse(user);
    await user.click(screen.getByRole('button', { name: '更改' }));
    setDefaultDirectory('/NewDownloads');
    expect(screen.getByText('/CustomCourse')).toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: '视频' }));
    await user.click(screen.getByRole('button', { name: '加入下载队列' }));
    await waitFor(() => expect(onCreated).toHaveBeenCalled());
    expect(api.createTasks).toHaveBeenLastCalledWith(
      [item],
      expect.objectContaining({ directory: '/CustomCourse' }),
    );
    await parse(user);
    expect(screen.getByText('/NewDownloads')).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: '视频' })).toBeChecked();
  });

  it('登录错误显示具体原因并使用当前链接打开专用窗口', async () => {
    vi.mocked(api.resolve).mockRejectedValue({
      code: 'LOGIN_REQUIRED',
      message: '请先登录店铺',
      retryable: false,
      retry_after_secs: null,
    });
    const { user, onLogin } = setup();
    await user.type(
      screen.getByRole('textbox', { name: '资源链接' }),
      'https://example.com/course',
    );
    await user.click(screen.getByRole('button', { name: '解析链接' }));
    await screen.findByText('请先登录店铺');
    await user.click(screen.getByRole('button', { name: /打开专用 Chrome 登录/ }));
    expect(onLogin).toHaveBeenCalledWith('https://example.com/course');
    vi.mocked(api.resolve).mockResolvedValueOnce(catalog);
    await user.click(screen.getByRole('button', { name: '已登录，重新解析' }));
    expect(api.resumeWaitingLogin).toHaveBeenCalledOnce();
    expect(await screen.findByRole('checkbox', { name: '选择 第一课' })).toBeChecked();
    expect(api.createTasks).not.toHaveBeenCalled();
  });

  it('通用平台登录限制不会错误引导到小鹅通专用登录', async () => {
    vi.mocked(api.resolve).mockRejectedValue({
      code: 'platform_login_required',
      message: '此通用平台要求登录，当前尚不支持',
      retryable: false,
      retry_after_secs: null,
    });
    const { user, onLogin } = setup();
    await user.type(
      screen.getByRole('textbox', { name: '资源链接' }),
      'https://example.com/course',
    );
    await user.click(screen.getByRole('button', { name: '解析链接' }));
    await screen.findByText('此通用平台要求登录，当前尚不支持');
    expect(screen.queryByRole('button', { name: /打开专用 Chrome 登录/ })).not.toBeInTheDocument();
    expect(onLogin).not.toHaveBeenCalled();
  });

  it('Shift 点击按可见顺序连选，范围取被点条目的新状态', async () => {
    const items = Array.from({ length: 5 }, (_, index) => ({ ...item, resource_id: String(index), title: `第 ${index} 课` }));
    vi.mocked(api.resolve).mockResolvedValue({ ...catalog, items });
    const { user } = setup();
    await parse(user);
    await user.click(screen.getByRole('button', { name: '取消全选' }));
    await user.click(screen.getByRole('checkbox', { name: '选择 第 1 课' }));
    await user.keyboard('{Shift>}');
    await user.click(screen.getByRole('checkbox', { name: '选择 第 3 课' }));
    await user.keyboard('{/Shift}');
    expect(screen.getByText('已选 3 项')).toBeVisible();
    expect(screen.getByRole('checkbox', { name: '选择 第 2 课' })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: '选择 第 4 课' })).not.toBeChecked();
  });

  it('筛选后全选只作用于可见结果，保留其他选择', async () => {
    const items = Array.from({ length: 10 }, (_, index) => ({
      ...item, resource_id: String(index), title: `课程 ${index}`, chapter: index < 3 ? '第一章' : '第二章',
    }));
    vi.mocked(api.resolve).mockResolvedValue({ ...catalog, items });
    const { user } = setup();
    await parse(user);
    await user.type(screen.getByRole('searchbox', { name: '筛选课程' }), '第一章');
    await user.click(screen.getByRole('button', { name: '取消选择结果' }));
    expect(screen.getByText('已选 7 项')).toBeVisible();
    await user.click(screen.getByRole('button', { name: '选择全部结果' }));
    expect(screen.getByText('已选 10 项')).toBeVisible();
  });

  it('解析中可取消，迟到结果被丢弃', async () => {
    let finish: (value: CatalogResult) => void = () => {};
    vi.mocked(api.resolve).mockReturnValue(new Promise((resolve) => { finish = resolve; }));
    const { user } = setup();
    await user.type(screen.getByRole('textbox', { name: '资源链接' }), 'https://example.com/course');
    await user.click(screen.getByRole('button', { name: '解析链接' }));
    await user.click(screen.getByRole('button', { name: '取消解析' }));
    expect(screen.getByRole('button', { name: '解析链接' })).toBeEnabled();
    expect(api.cancelResolve).toHaveBeenCalledWith(vi.mocked(api.resolve).mock.calls[0][0].request_id);
    finish(catalog);
    await Promise.resolve();
    expect(screen.queryByRole('radio', { name: '视频' })).not.toBeInTheDocument();
  });

  it('断连时回车不能清空子目录的返回路径', async () => {
    vi.mocked(api.resolve).mockResolvedValueOnce({ ...catalog, parent_url: 'https://example.com/series' })
      .mockResolvedValueOnce({ ...catalog, title: '完整课程' });
    const { user, setDefaultDirectory } = setup();
    await parse(user);
    await user.click(screen.getByRole('button', { name: '查看所属课程' }));
    await screen.findByRole('heading', { name: '完整课程' });
    setDefaultDirectory('/Downloads', false);
    await user.click(screen.getByRole('textbox', { name: '资源链接' }));
    await user.keyboard('{Enter}');
    expect(api.resolve).toHaveBeenCalledTimes(2);
    await user.click(screen.getByRole('button', { name: '返回上级目录' }));
    expect(screen.getByRole('button', { name: '查看所属课程' })).toBeDisabled();
  });

  it('焦点离开输入框后 Esc 取消下钻，恢复上一层画质和选择', async () => {
    vi.mocked(api.resolve).mockResolvedValueOnce({ ...catalog, parent_url: 'https://example.com/series' })
      .mockReturnValueOnce(new Promise<never>(() => {}));
    const { user } = setup();
    await parse(user);
    await user.selectOptions(screen.getByRole('combobox', { name: '视频画质' }), '720');
    await user.click(screen.getByRole('button', { name: '查看所属课程' }));
    screen.getByRole('button', { name: '取消解析' }).focus();
    await user.keyboard('{Escape}');
    expect(api.cancelResolve).toHaveBeenCalledOnce();
    expect(screen.getByRole('combobox', { name: '视频画质' })).toHaveValue('720');
    expect(screen.getByRole('checkbox')).toBeChecked();
  });

  it('⌘↩ 直接加入下载队列', async () => {
    const { user, onCreated } = setup();
    await parse(user);
    await user.keyboard('{Meta>}{Enter}{/Meta}');
    await waitFor(() => expect(onCreated).toHaveBeenCalled());
    expect(api.createTasks).toHaveBeenCalledTimes(1);
  });
});

describe('媒体与图文', () => {
  const photo = { ...item, resource_id: 'photo', platform: 'pixiv', title: '画作', kind: 'image' };
  const text = { ...photo, resource_id: 'text', title: '内容', kind: 'text' };
  const song = { ...item, resource_id: 'song', title: '配乐', kind: 'audio' };

  it('完整保留多行分享文案，正文默认不勾选，原件隐藏转换选项', async () => {
    const { user } = setup();
    vi.mocked(api.resolve).mockResolvedValue({ ...catalog, items: [photo, text] });
    const source = '复制分享 https://example.test/p/1\nhttps://example.test/p/2';
    await user.click(screen.getByRole('textbox', { name: '资源链接' }));
    await user.paste(source);
    await user.keyboard('{Enter}');
    expect(api.resolve).toHaveBeenCalledWith(expect.objectContaining({ url: source }));
    expect(await screen.findByRole('checkbox', { name: '选择 画作' })).toBeChecked();
    const body = screen.getByRole('checkbox', { name: '选择 内容' });
    expect(body).not.toBeChecked();
    expect(screen.queryByRole('radio')).not.toBeInTheDocument();
    expect(screen.queryByRole('combobox', { name: '音频格式' })).not.toBeInTheDocument();
    await user.click(body);
    await user.click(screen.getByRole('button', { name: '加入下载队列' }));
    expect(api.createTasks).toHaveBeenCalledWith([photo, text], expect.objectContaining({ mode: 'original' }));
  });

  it('混合资源按类型筛选，保留不可见选择，视频和纯音频可以一起创建', async () => {
    const { user } = setup();
    vi.mocked(api.resolve).mockResolvedValue({ ...catalog, items: [item, song, photo, text] });
    await parse(user);
    await user.selectOptions(screen.getByRole('combobox', { name: '筛选类型' }), 'image');
    expect(screen.getByText('含 2 项未显示')).toBeVisible();
    await user.click(screen.getByRole('button', { name: '取消选择结果' }));
    expect(screen.getByText('已选 2 项')).toBeVisible();
    await user.click(screen.getByRole('button', { name: '加入下载队列' }));
    expect(api.createTasks).toHaveBeenCalledWith([item, song], expect.objectContaining({ mode: 'video' }));
  });

  const posts = ['甲', '乙'].map((title, i) => ({ ...photo, kind: 'post', title, available: false,
    resource_id: 'post' + i, source_url: 'https://www.pixiv.net/artworks/' + (100 + i) }));

  it('多篇图文合并选页，返回时恢复勾选和滚动，始终保留分享原文', async () => {
    const { user } = setup();
    const source = '来自画师 https://www.pixiv.net/users/8';
    vi.mocked(api.resolve).mockResolvedValueOnce({ ...catalog, items: posts })
      .mockResolvedValueOnce({ ...catalog, items: [photo, { ...photo, title: '插画', resource_id: 'second' }, text] });
    const field = screen.getByRole('textbox', { name: '资源链接' });
    await user.type(field, source + '{Enter}');
    expect(screen.getByRole('button', { name: '解析所选图文' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: '全选' }));
    screen.getByLabelText('资源列表').scrollTop = 83;
    await user.click(screen.getByRole('button', { name: '解析所选图文' }));
    expect(api.resolve).toHaveBeenLastCalledWith(expect.objectContaining({ url: posts.map((p) => p.source_url).join('\n') }));
    expect(field).toHaveValue(source);
    expect(screen.getByLabelText('资源列表')).toHaveClass('thumbnail-grid');
    expect(screen.getByRole('checkbox', { name: '选择 内容' })).not.toBeChecked();
    await user.click(screen.getByRole('button', { name: '返回上级目录' }));
    expect(screen.getByRole('checkbox', { name: '选择 乙' })).toBeChecked();
    expect(screen.getByLabelText('资源列表').scrollTop).toBe(83);
    expect(api.resolve).toHaveBeenCalledTimes(2);
    expect(api.createTasks).not.toHaveBeenCalled();
  });

  it('保留已选媒体与画质，图文目录只展开一次，不作为任务入队', async () => {
    const { user, onCreated } = setup();
    vi.mocked(api.resolve).mockResolvedValueOnce({ ...catalog, items: [item, posts[0]] })
      .mockResolvedValueOnce({ ...catalog, items: [item, photo] });
    vi.mocked(api.createTasks).mockResolvedValueOnce(1);
    await parse(user);
    await user.selectOptions(screen.getByRole('combobox', { name: '视频画质' }), '720');
    await user.click(screen.getByRole('checkbox', { name: '选择 甲' }));
    await user.keyboard('{Meta>}{Enter}{/Meta}');
    expect(api.resolve).toHaveBeenLastCalledWith(expect.objectContaining({ url: posts[0].source_url }));
    await user.click(await screen.findByRole('button', { name: '加入下载队列' }));
    expect(api.createTasks).toHaveBeenCalledWith([item, { ...photo, position: 2 }], expect.objectContaining({ quality: '720' }));
    expect(onCreated).toHaveBeenCalledWith(1, 1, false);
  });

  it('打开分页失败时可返回，不泄露内部游标，也不重置搜索', async () => {
    const { user } = setup();
    const page = { ...posts[0], kind: 'collection', title: '下一页', source_url: 'https://example.com/#alldown_page=2' };
    vi.mocked(api.resolve).mockResolvedValueOnce({ ...catalog, items: [...Array(8).fill(item), page] })
      .mockRejectedValueOnce(new Error('网络中断'));
    await parse(user);
    await user.type(screen.getByRole('searchbox'), '下一页');
    await user.click(screen.getByRole('button', { name: /下一页/ }));
    expect(await screen.findByRole('alert')).toHaveTextContent('网络中断');
    expect(screen.getByRole('textbox', { name: '资源链接' })).toHaveValue('https://example.com/course');
    await user.click(screen.getByRole('button', { name: '返回上级目录' }));
    expect(screen.getByRole('searchbox')).toHaveValue('下一页');
  });

  it('公开消息直接粘贴，保留预览标识，重复导入不计入新增', async () => {
    const { user, onCreated } = setup();
    const video = { ...item, platform: 'telegram', resource_id: 'web-abc', title: '预告片' };
    vi.mocked(api.resolve).mockResolvedValueOnce({ ...catalog, items: [video] });
    vi.mocked(api.createTasks).mockResolvedValueOnce(0);
    await user.type(screen.getByRole('textbox', { name: '资源链接' }), 't.me/telegram/457{Enter}');
    expect(await screen.findByText(/按公开预览保存/)).toBeVisible();
    expect(screen.queryByRole('combobox')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '加入下载队列' }));
    expect(api.createTasks).toHaveBeenCalledWith([video], expect.objectContaining({ mode: 'original' }));
    expect(onCreated).toHaveBeenCalledWith(0, 1, true);
  });
});

describe('新建下载', () => {
  it('输入前选择目录和仅音频，解析后沿用，加入队列后复位', async () => {
    const { user, onCreated } = setup();
    vi.mocked(api.chooseDirectory).mockResolvedValueOnce('/Audio');
    await user.click(screen.getByRole('button', { name: '选择保存位置' }));
    await user.click(screen.getByRole('button', { name: '仅音频' }));
    await parse(user);
    expect(screen.getByRole('radio', { name: '音频' })).toBeChecked();
    await user.click(screen.getByRole('button', { name: '加入下载队列' }));
    await waitFor(() => expect(onCreated).toHaveBeenCalledWith(1, 0, true));
    expect(api.createTasks).toHaveBeenCalledWith([item], expect.objectContaining({ directory: '/Audio', mode: 'audio' }));
    expect(screen.getByRole('button', { name: '仅音频' })).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByText('/Downloads')).toBeVisible();
  });

  it('单视频仅列实际可用画质，会员档不阻塞普通下载', async () => {
    const { user, onLogin } = setup();
    const source = { ...item, platform: 'bilibili', source_url: 'https://www.bilibili.com/video/BV1GJ411x7h7',
      video_heights: { best: 1080, '1080': 1080, '720': 720 }, locked_formats: ['1080P 高码率'] };
    vi.mocked(api.resolve).mockResolvedValueOnce({ ...catalog, items: [source] });
    await parse(user);
    expect(screen.getAllByRole('option')).toHaveLength(3);
    expect(screen.getByRole('option', { name: '1080p · 最佳' })).toBeEnabled();
    expect(screen.getByRole('option', { name: /高码率/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: '加入下载队列' })).toBeEnabled();
    expect(onLogin).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '登录哔哩哔哩' }));
    expect(onLogin).toHaveBeenCalledWith(source.source_url);
  });
});
