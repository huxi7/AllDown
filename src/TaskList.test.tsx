/**
 * [INPUT]: 依赖 TaskList、TaskRow 与最小任务快照。
 * [OUTPUT]: 验证任务动作、来源登录、进度、筛选边界、成品搜索与排序。
 * [POS]: 队列展示回归测试，不启动下载进程。
 * [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
 */
import '@testing-library/jest-dom/vitest';
import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import TaskList, { TaskRow } from './TaskList';
import type { TaskRecord } from './contracts';

const task: TaskRecord = {
  id: 'task-1',
  item: {
    platform: 'generic',
    shop_id: null,
    resource_id: 'one',
    title: '样本',
    chapter: null,
    position: 1,
    source_url: 'https://example.com/video',
    kind: 'video',
    available: true,
    unavailable_reason: null,
    duration_seconds: null,
    estimated_size_bytes: null,
    audio_bitrate_kbps: null,
    video_sizes: {},
  },
  output: { mode: 'audio', directory: '/Downloads', quality: 'best', audio_format: 'm4a', audio_quality: 'original' },
  state: 'downloading',
  attempt_id: 'attempt-1',
  attempts: 1,
  event_sequence: 2,
  progress: null,
  speed_bytes_per_sec: null,
  eta_seconds: null,
  downloaded_bytes: 0,
  total_bytes: null,
  error: null,
  next_retry_at: null,
  temp_dir: '/Downloads/.alldown/task-1',
  final_path: null,
  resume_note: null,
  created_at: 1700000000000,
  updated_at: 1700000000000,
};
afterEach(cleanup);

function setup(overrides: Partial<TaskRecord> = {}) {
  const onAction = vi.fn();
  const onOpen = vi.fn();
  render(
    <TaskRow
      task={{ ...task, ...overrides }}
      pending={false} onLogin={vi.fn()} loginBusy={false}
      onAction={onAction}
      onOpen={onOpen}
    />,
  );
  return { user: userEvent.setup(), onAction, onOpen };
}

describe('任务状态与操作', () => {
  it('筛选空态可恢复到全部任务', async () => {
    render(<TaskList tasks={[task]} completed={false} loading={false}
      onAction={vi.fn()} onOpen={vi.fn()} onLogin={vi.fn()} onResumeLogin={vi.fn()} onClear={vi.fn()} />);
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: '待处理' }));
    expect(screen.getByText('暂无符合筛选的任务')).toBeVisible();
    await user.click(screen.getByRole('button', { name: '显示全部任务' }));
    expect(screen.getByRole('article')).toHaveAccessibleName('样本，正在下载');
    expect(screen.getByRole('button', { name: '全部' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('未知总大小没有伪造百分比和剩余时间', () => {
    setup();
    expect(screen.getByRole('progressbar')).not.toHaveAttribute('aria-valuenow');
    expect(screen.getByText('总大小未知')).toBeInTheDocument();
    expect(screen.queryByText(/剩余/)).not.toBeInTheDocument();
  });

  it('下载任务映射暂停命令，取消需二次确认后才移除', async () => {
    const { user, onAction } = setup();
    await user.click(screen.getByRole('button', { name: '暂停 样本' }));
    await user.click(screen.getByRole('button', { name: '取消 样本' }));
    expect(onAction.mock.calls).toEqual([['task-1', 'pause']]);
    await user.click(screen.getByRole('button', { name: '确认取消 样本' }));
    expect(onAction.mock.calls).toEqual([['task-1', 'pause'], ['task-1', 'remove']]);
  });

  it('确认态在 Esc 后退回，不执行移除', async () => {
    const { user, onAction } = setup({ state: 'paused' });
    await user.click(screen.getByRole('button', { name: '移除 样本' }));
    await user.keyboard('{Escape}');
    expect(screen.getByRole('button', { name: '移除 样本' })).toBeInTheDocument();
    expect(onAction).not.toHaveBeenCalled();
  });

  it('已取消任务没有续传进度，移除一步完成', async () => {
    const { user, onAction } = setup({ state: 'cancelled' });
    await user.click(screen.getByRole('button', { name: '移除 样本' }));
    expect(onAction).toHaveBeenCalledWith('task-1', 'remove');
  });

  it('恢复既有任务只发送恢复动作，保留任务的音频选择', async () => {
    const { user, onAction } = setup({ state: 'paused' });
    await user.click(screen.getByRole('button', { name: '继续 样本' }));
    expect(onAction).toHaveBeenCalledWith('task-1', 'resume');
    expect(screen.getByText('通用媒体 · M4A')).toBeInTheDocument();
  });

  it('失败任务显示重试入口', async () => {
    const { user, onAction } = setup({
      state: 'failed',
      error: { code: 'NETWORK', message: '网络中断', retryable: true, retry_after_secs: null },
    });
    await user.click(screen.getByRole('button', { name: '重试 样本' }));
    expect(onAction).toHaveBeenCalledWith('task-1', 'retry');
    expect(screen.getByText('网络中断')).toBeInTheDocument();
  });

  it('完成任务可打开成品、目录或移除记录', async () => {
    const { user, onOpen, onAction } = setup({
      state: 'completed',
      final_path: '/Downloads/样本.m4a',
      progress: 1,
    });
    await user.click(screen.getByRole('button', { name: '打开 样本' }));
    await user.click(screen.getByRole('button', { name: '显示 样本所在目录' }));
    expect(onOpen.mock.calls).toEqual([['task-1', false], ['task-1', true]]);
    await user.dblClick(screen.getByRole('article'));
    expect(onOpen).toHaveBeenLastCalledWith('task-1', false);
    await user.click(screen.getByRole('button', { name: '移除 样本' }));
    expect(onAction).toHaveBeenCalledWith('task-1', 'remove');
    expect(screen.queryByRole('button', { name: '取消 样本' })).not.toBeInTheDocument();
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
  });

  it('下载时同时显示百分比、速度、剩余时间', () => {
    setup({ progress: 0.5, downloaded_bytes: 5242880, total_bytes: 10485760,
      speed_bytes_per_sec: 1048576, eta_seconds: 5 });
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '50');
    expect(screen.getByText('50% · 剩余 5 秒')).toBeInTheDocument();
    expect(screen.getByText('5.2 MB / 10.5 MB · 1.0 MB/s')).toBeInTheDocument();
  });

  it('队列按状态清除停止项，已完成视图清空完成记录', async () => {
    const onClear = vi.fn().mockResolvedValue(undefined);
    const props = { tasks: [{ ...task, state: 'paused' as const }],
      loading: false, onAction: vi.fn(), onOpen: vi.fn(), onLogin: vi.fn(), onResumeLogin: vi.fn(), onClear };
    const { rerender } = render(<TaskList {...props} completed={false} />);
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: '清除已停止' }));
    expect(onClear).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '确认清除已停止' }));
    expect(onClear).toHaveBeenCalledWith('stopped');
    rerender(<TaskList {...props} tasks={[{ ...task, state: 'completed' }]} completed />);
    await user.click(screen.getByRole('button', { name: '清空记录' }));
    expect(onClear).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: '确认清空记录' }));
    expect(onClear).toHaveBeenCalledWith('completed');
  });

  it('队列清空后筛选复位，空态不误报筛选结果', async () => {
    const props = { completed: false, loading: false, onAction: vi.fn(), onOpen: vi.fn(),
      onLogin: vi.fn(), onResumeLogin: vi.fn(), onClear: vi.fn() };
    const { rerender } = render(<TaskList {...props} tasks={[task]} />);
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: '待处理' }));
    rerender(<TaskList {...props} tasks={[]} />);
    expect(screen.getByText('暂无下载任务')).toBeVisible();
    expect(screen.queryByRole('button', { name: '显示全部任务' })).not.toBeInTheDocument();
    rerender(<TaskList {...props} tasks={[{ ...task, id: 'incoming' }]} />);
    expect(screen.getByRole('article')).toHaveAccessibleName('样本，正在下载');
    expect(screen.getByRole('button', { name: '全部' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('已完成列表按完成时间倒序', () => {
    const done = (id: string, title: string, updated_at: number): TaskRecord =>
      ({ ...task, id, state: 'completed', updated_at, item: { ...task.item, title } });
    render(<TaskList tasks={[done('a', '较早', 1), done('b', '较新', 2)]} completed loading={false}
      onAction={vi.fn()} onOpen={vi.fn()} onLogin={vi.fn()} onResumeLogin={vi.fn()} onClear={vi.fn()} />);
    expect(screen.getAllByRole('article').map((row) => row.getAttribute('aria-label')))
      .toEqual(['较新，已完成', '较早，已完成']);
  });
});

it('公开图片任务准确标识预览来源', () => {
  setup({ item: { ...task.item, platform: 'telegram', resource_id: 'web-photo', kind: 'image' }, output: { ...task.output, mode: 'original' } });
  expect(screen.getByText('Telegram · 图片公开预览')).toBeVisible();
});

it('旧任务中的普通附件只允许 Finder 定位，不提供双击启动', async () => {
  const { user, onOpen } = setup({
    item: { ...task.item, platform: 'telegram', kind: 'file' },
    output: { ...task.output, mode: 'original' }, state: 'completed',
  });
  expect(screen.queryByRole('button', { name: '打开 样本' })).not.toBeInTheDocument();
  await user.dblClick(screen.getByRole('article'));
  expect(onOpen).not.toHaveBeenCalled();
  await user.click(screen.getByRole('button', { name: '显示 样本所在目录' }));
  expect(onOpen).toHaveBeenCalledWith('task-1', true);
});

it('自动重试留在进行中，待处理项不可从进行中清除或恢复', async () => {
  const user = userEvent.setup();
  const onLogin = vi.fn().mockResolvedValue(undefined);
  const onResumeLogin = vi.fn().mockResolvedValue(undefined);
  const tasks: TaskRecord[] = [
    { ...task, state: 'retry_wait', next_retry_at: 1700000000000 },
    { ...task, id: 'login', state: 'waiting_login', item: { ...task.item, source_url: 'https://www.pixiv.net/artworks/1' } },
    { ...task, id: 'stopped', state: 'cancelled' },
  ];
  render(<TaskList tasks={tasks} completed={false} loading={false} onAction={vi.fn()}
    onOpen={vi.fn()} onLogin={onLogin} onResumeLogin={onResumeLogin} onClear={vi.fn()} />);
  await user.click(screen.getByRole('button', { name: '进行中' }));
  expect(screen.getAllByRole('article')).toHaveLength(1);
  expect(screen.getByText(/\d+:\d+:\d+ 自动重试/)).toBeVisible();
  expect(screen.queryByRole('button', { name: '清除已停止' })).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: '已登录，继续' })).not.toBeInTheDocument();
  await user.click(screen.getByRole('button', { name: '待处理' }));
  expect(screen.getAllByRole('article')).toHaveLength(2);
  await user.click(screen.getByRole('button', { name: '登录 样本' }));
  expect(onLogin).toHaveBeenCalledWith(tasks[1].item.source_url);
  expect(onResumeLogin).not.toHaveBeenCalled();
  await user.click(screen.getByRole('button', { name: '已登录，继续' }));
  expect(onResumeLogin).toHaveBeenCalledOnce();
});

it('搜索成品文件名和平台时隐藏清空入口，Esc 或空结果操作恢复列表', async () => {
  const user = userEvent.setup();
  const done = { ...task, state: 'completed' as const };
  render(<TaskList completed loading={false} tasks={[
    { ...done, final_path: '/Downloads/Voice-01.m4a' },
    { ...done, id: 'another', item: { ...task.item, platform: 'bilibili', title: '采访' } },
  ]} onAction={vi.fn()} onOpen={vi.fn()} onLogin={vi.fn()} onResumeLogin={vi.fn()} onClear={vi.fn()} />);
  const field = screen.getByRole('searchbox', { name: '搜索下载记录' });
  expect(field).toHaveAttribute('autocorrect', 'off');
  await user.type(field, 'voice');
  expect(screen.getByRole('article')).toHaveAccessibleName('样本，已完成');
  expect(screen.queryByRole('button', { name: '清空记录' })).not.toBeInTheDocument();
  await user.keyboard('{Escape}哔哩');
  expect(screen.getByRole('article')).toHaveAccessibleName('采访，已完成');
  await user.type(field, '没有结果');
  await user.click(screen.getByRole('button', { name: '显示全部记录' }));
  expect(screen.getAllByRole('article')).toHaveLength(2);
  expect(screen.getByRole('button', { name: '清空记录' })).toBeVisible();
});

it('直链图片使用可读的来源名称', () => {
  setup({ item: { ...task.item, platform: 'image', kind: 'image' }, output: { ...task.output, mode: 'original' } });
  expect(screen.getByText('图片直链 · 图片原件')).toBeVisible();
});
